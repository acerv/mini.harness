// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

mod common;

use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use common::web::WebServer;
use genai::adapter::AdapterKind;
use genai::resolver::AuthData;
use mh_core::oauth::anthropic::Anthropic;
use mh_core::oauth::flow::{self, BodyFormat, FlowConfig, Login, Rejected, Token};
use mh_core::oauth::{OAuthProvider, OAuthStore};
use mh_core::{Agent, AuthConfig, CredentialSource, RetryPolicy};
use reqwest::Url;
use serde_json::{Value, json};

fn token_reply() -> (u16, Value) {
    (
        200,
        json!({
            "access_token": "at-1",
            "refresh_token": "rt-1",
            "token_type": "Bearer",
            "expires_in": 3600,
            "account": {"uuid": "ignored"}
        }),
    )
}

fn config(server: &WebServer) -> FlowConfig {
    FlowConfig {
        client_id: "cid".into(),
        auth_url: "https://auth.example/authorize".into(),
        redirect_uri: "https://auth.example/callback".into(),
        token_url: server.url("/token"),
        scopes: vec!["a".into(), "b".into()],
        auth_params: vec![("code".into(), "true".into())],
        verifier_as_state: false,
        body: BodyFormat::Json,
    }
}

fn query(url: &str, name: &str) -> Option<String> {
    Url::parse(url)
        .unwrap()
        .query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}

fn state(login: &Login) -> String {
    query(login.url(), "state").unwrap()
}

#[tokio::test]
async fn login_builds_pkce_url_and_exchanges_code() {
    let server = WebServer::start(vec![token_reply()]).await;
    let login = flow::start(&config(&server)).unwrap();
    let url = login.url().to_owned();
    assert!(url.starts_with("https://auth.example/authorize?"), "{url}");
    assert_eq!(query(&url, "client_id").as_deref(), Some("cid"));
    assert_eq!(query(&url, "response_type").as_deref(), Some("code"));
    assert_eq!(
        query(&url, "redirect_uri").as_deref(),
        Some("https://auth.example/callback")
    );
    assert_eq!(query(&url, "scope").as_deref(), Some("a b"));
    assert_eq!(query(&url, "code").as_deref(), Some("true"));
    assert_eq!(
        query(&url, "code_challenge_method").as_deref(),
        Some("S256")
    );
    let challenge = query(&url, "code_challenge").unwrap();
    let state = state(&login);

    let token = login.finish(&format!(" the-code#{state}\n")).await.unwrap();
    assert_eq!(token.access_token, "at-1");
    assert_eq!(token.refresh_token.as_deref(), Some("rt-1"));
    assert_eq!(token.expires_in, Some(Duration::from_secs(3600)));
    let shown = format!("{token:?}");
    assert!(
        !shown.contains("at-1") && !shown.contains("rt-1"),
        "{shown}"
    );

    let body = server.requests()[0].json();
    assert_eq!(body["grant_type"], "authorization_code");
    assert_eq!(body["code"], "the-code");
    assert_eq!(body["state"], state.as_str());
    assert_eq!(body["client_id"], "cid");
    assert_eq!(body["redirect_uri"], "https://auth.example/callback");
    let verifier = body["code_verifier"].as_str().unwrap();
    assert_eq!(verifier.len(), 43, "{verifier}");
    assert_ne!(verifier, state);
    assert_ne!(verifier, challenge);
}

#[tokio::test]
async fn challenge_is_the_sha256_of_the_verifier() {
    // The S256 method of RFC 7636: the server checks the verifier sent
    // with the code against the challenge sent with the login page.
    let server = WebServer::start(vec![token_reply()]).await;
    let mut cfg = config(&server);
    cfg.verifier_as_state = true;
    let login = flow::start(&cfg).unwrap();
    let challenge = query(login.url(), "code_challenge").unwrap();
    let verifier = state(&login);
    login.finish("code").await.unwrap();
    assert_eq!(server.requests()[0].json()["code_verifier"], verifier);

    let expected = URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()));
    assert_eq!(challenge, expected);
}

#[tokio::test]
async fn login_accepts_redirect_url_and_verifier_state() {
    let server = WebServer::start(vec![token_reply(), token_reply()]).await;
    let mut cfg = config(&server);
    cfg.verifier_as_state = true;

    let login = flow::start(&cfg).unwrap();
    let input = format!(
        "https://auth.example/callback?code=c-url&state={}",
        state(&login)
    );
    login.finish(&input).await.unwrap();

    let login = flow::start(&cfg).unwrap();
    let input = format!("code=c-query&state={}", state(&login));
    login.finish(&input).await.unwrap();

    let reqs = server.requests();
    let (first, second) = (reqs[0].json(), reqs[1].json());
    assert_eq!(first["code"], "c-url");
    assert_eq!(first["state"], first["code_verifier"]);
    assert_eq!(second["code"], "c-query");
    assert_eq!(second["state"], second["code_verifier"]);
}

#[tokio::test]
async fn login_rejects_state_mismatch_and_empty_code() {
    let server = WebServer::start(vec![token_reply()]).await;
    let login = flow::start(&config(&server)).unwrap();
    let err = login.finish("code#forged").await.unwrap_err().to_string();
    assert!(err.contains("state mismatch"), "{err}");

    let login = flow::start(&config(&server)).unwrap();
    let err = login.finish("code=&x=1").await.unwrap_err().to_string();
    assert!(err.contains("empty authorization code"), "{err}");
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn logins_do_not_share_their_secrets() {
    let server = WebServer::start(vec![]).await;
    let (a, b) = (
        flow::start(&config(&server)).unwrap(),
        flow::start(&config(&server)).unwrap(),
    );
    assert_ne!(state(&a), state(&b));
    assert_ne!(
        query(a.url(), "code_challenge"),
        query(b.url(), "code_challenge")
    );
}

#[tokio::test]
async fn refresh_sends_refresh_token_and_reports_errors() {
    let server = WebServer::start(vec![
        token_reply(),
        (
            400,
            json!({"error": "invalid_grant", "error_description": "revoked"}),
        ),
        (503, json!({})),
    ])
    .await;
    let cfg = config(&server);
    let token = flow::refresh(&cfg, "rt-0").await.unwrap();
    assert_eq!(token.access_token, "at-1");
    let req = &server.requests()[0];
    assert_eq!(req.header("content-type"), Some("application/json"));
    let body = req.json();
    assert_eq!(body["grant_type"], "refresh_token");
    assert_eq!(body["refresh_token"], "rt-0");
    assert_eq!(body["client_id"], "cid");

    let err = flow::refresh(&cfg, "rt-0").await.unwrap_err();
    let rejected = err.downcast_ref::<Rejected>().unwrap();
    assert_eq!(rejected.error, "invalid_grant");
    assert_eq!(err.to_string(), "login rejected: invalid_grant: revoked");

    let err = flow::refresh(&cfg, "rt-0").await.unwrap_err();
    assert!(err.downcast_ref::<Rejected>().is_none());
    assert!(err.to_string().contains("HTTP 503"), "{err}");
}

#[tokio::test]
async fn form_body_is_url_encoded() {
    let server = WebServer::start(vec![token_reply()]).await;
    let mut cfg = config(&server);
    cfg.body = BodyFormat::Form;
    flow::refresh(&cfg, "rt 0&x").await.unwrap();

    let req = &server.requests()[0];
    assert_eq!(req.method, "POST");
    assert_eq!(req.path, "/token");
    assert_eq!(
        req.header("content-type"),
        Some("application/x-www-form-urlencoded")
    );
    assert_eq!(
        req.body,
        "grant_type=refresh_token&refresh_token=rt+0%26x&client_id=cid"
    );
}

#[tokio::test]
async fn token_response_that_does_not_parse_is_not_shown() {
    let cases = [
        ("expires_in", json!("at-2"), "unexpected `expires_in`"),
        ("refresh_token", json!(42), "unexpected `refresh_token`"),
        ("access_token", Value::Null, "missing `access_token`"),
        ("access_token", json!(""), "missing `access_token`"),
    ];
    for (field, value, what) in cases {
        let (status, mut reply) = token_reply();
        reply[field] = value;
        let server = WebServer::start(vec![(status, reply)]).await;
        let err = flow::refresh(&config(&server), "rt-0")
            .await
            .unwrap_err()
            .to_string();
        assert_eq!(err, format!("invalid token response: {what}"));
    }
}

#[tokio::test]
async fn empty_refresh_token_keeps_previous_one() {
    let (status, mut reply) = token_reply();
    reply["refresh_token"] = json!("");
    let server = WebServer::start(vec![(status, reply)]).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oauth.toml");
    write_private(&path, &tokens("at-0", "rt-0", 1));
    let store = OAuthStore::load(&path)
        .unwrap()
        .with_anthropic(anthropic(&server));

    assert_eq!(
        store.access_token(OAuthProvider::Anthropic).await.unwrap(),
        "at-1"
    );
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("refresh_token = \"rt-0\""), "{saved}");
}

fn anthropic(server: &WebServer) -> Anthropic {
    anthropic_at(server.url("/token"))
}

fn anthropic_at(token_url: String) -> Anthropic {
    Anthropic::new(FlowConfig {
        client_id: "cid".into(),
        auth_url: "https://auth.example/authorize".into(),
        redirect_uri: "https://auth.example/callback".into(),
        token_url,
        scopes: vec!["a".into()],
        auth_params: vec![],
        verifier_as_state: true,
        body: BodyFormat::Json,
    })
}

fn write_private(path: &Path, contents: &str) {
    std::fs::write(path, contents).unwrap();
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600)).unwrap();
}

fn tokens(access: &str, refresh: &str, expires_at: u64) -> String {
    format!(
        "[anthropic]\naccess_token = \"{access}\"\nrefresh_token = \"{refresh}\"\nexpires_at = {expires_at}\n"
    )
}

fn far_future() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
        + 86_400
}

#[test]
fn provider_names_round_trip() {
    assert_eq!(
        "Anthropic".parse::<OAuthProvider>(),
        Ok(OAuthProvider::Anthropic)
    );
    assert_eq!(OAuthProvider::Anthropic.to_string(), "anthropic");
    assert_eq!(
        OAuthProvider::from_adapter(AdapterKind::Anthropic),
        Some(OAuthProvider::Anthropic)
    );
    assert_eq!(OAuthProvider::from_adapter(AdapterKind::OpenAI), None);
    let err = "openai".parse::<OAuthProvider>().unwrap_err();
    assert!(err.contains("expected anthropic"), "{err}");
}

#[test]
fn store_load_validates_file() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oauth.toml");
    let store = OAuthStore::load(&path).unwrap();
    assert!(store.providers().is_empty());

    write_private(&path, "[openai]\naccess_token = \"x\"\n");
    let err = OAuthStore::load(&path).unwrap_err().to_string();
    assert!(err.contains("unknown field"), "{err}");

    write_private(&path, "[anthropic]\naccess_token = \"x\"\nfoo = 1\n");
    let err = OAuthStore::load(&path).unwrap_err().to_string();
    assert!(err.contains("unknown field"), "{err}");

    // Without the token on the line.
    write_private(&path, "[anthropic]\naccess_token = tok-SECRET\n");
    let err = OAuthStore::load(&path).unwrap_err().to_string();
    assert!(err.contains("line 2, column 16"), "{err}");
    assert!(!err.contains("SECRET"), "{err}");

    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    let err = OAuthStore::load(&path).unwrap_err().to_string();
    assert!(err.contains("chmod 600"), "{err}");
}

#[tokio::test]
async fn store_saves_login_and_logout_removes_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mh/oauth.toml");
    let store = OAuthStore::load(&path).unwrap();

    let token = Token {
        access_token: "at-1".into(),
        refresh_token: Some("rt-1".into()),
        expires_in: Some(Duration::from_secs(3600)),
    };
    store
        .finish_login(OAuthProvider::Anthropic, &token)
        .await
        .unwrap();
    assert!(store.is_logged_in(OAuthProvider::Anthropic));

    let mode = std::fs::metadata(&path).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let reloaded = OAuthStore::load(&path).unwrap();
    assert_eq!(reloaded.providers(), vec![OAuthProvider::Anthropic]);
    assert_eq!(
        reloaded
            .access_token(OAuthProvider::Anthropic)
            .await
            .unwrap(),
        "at-1"
    );
    assert!(!format!("{reloaded:?}").contains("at-1"));

    assert!(store.logout(OAuthProvider::Anthropic).await.unwrap());
    assert!(!path.exists());
    assert!(!store.logout(OAuthProvider::Anthropic).await.unwrap());
    let err = store
        .access_token(OAuthProvider::Anthropic)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("not logged in to anthropic"), "{err}");
}

#[tokio::test]
async fn store_refreshes_expired_token_once() {
    let server = WebServer::start(vec![token_reply()]).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oauth.toml");
    write_private(&path, &tokens("at-0", "rt-0", 1));
    let store = OAuthStore::load(&path)
        .unwrap()
        .with_anthropic(anthropic(&server));

    let (a, b) = tokio::join!(
        store.access_token(OAuthProvider::Anthropic),
        store.access_token(OAuthProvider::Anthropic)
    );
    assert_eq!(a.unwrap(), "at-1");
    assert_eq!(b.unwrap(), "at-1");

    let reqs = server.requests();
    assert_eq!(reqs.len(), 1);
    assert_eq!(reqs[0].json()["refresh_token"], "rt-0");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("refresh_token = \"rt-1\""), "{saved}");
    assert!(!saved.contains("expires_at = 1\n"), "{saved}");
}

#[tokio::test]
async fn store_keeps_a_token_that_still_works_when_refreshing_fails() {
    let server = WebServer::start(vec![(503, json!({})), (503, json!({}))]).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oauth.toml");
    // About to expire, not expired.
    write_private(&path, &tokens("at-0", "rt-0", far_future() - 86_400 + 120));
    let store = OAuthStore::load(&path)
        .unwrap()
        .with_anthropic(anthropic(&server));
    let token = store.access_token(OAuthProvider::Anthropic).await;
    assert_eq!(token.unwrap(), "at-0");

    // Expired, the failure shows.
    write_private(&path, &tokens("at-0", "rt-0", 1));
    let store = OAuthStore::load(&path)
        .unwrap()
        .with_anthropic(anthropic(&server));
    let err = store.access_token(OAuthProvider::Anthropic).await;
    assert!(err.is_err());
    assert_eq!(server.requests().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn store_keeps_a_token_that_still_works_when_the_server_hangs() {
    // Takes connections, never answers.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let anthropic = anthropic_at(format!("http://127.0.0.1:{port}/token"));
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oauth.toml");
    write_private(&path, &tokens("at-0", "rt-0", far_future() - 86_400 + 120));
    let store = OAuthStore::load(&path).unwrap().with_anthropic(anthropic);

    let token = store.access_token(OAuthProvider::Anthropic).await;
    assert_eq!(token.unwrap(), "at-0");
}

#[tokio::test]
async fn store_uses_token_refreshed_by_another_process() {
    let server = WebServer::start(vec![]).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oauth.toml");
    write_private(&path, &tokens("at-0", "rt-0", 1));
    let store = OAuthStore::load(&path)
        .unwrap()
        .with_anthropic(anthropic(&server));

    write_private(&path, &tokens("at-disk", "rt-disk", far_future()));
    let token = store.access_token(OAuthProvider::Anthropic).await.unwrap();
    assert_eq!(token, "at-disk");
    assert!(server.requests().is_empty());
}

#[tokio::test]
async fn store_reports_expired_login() {
    let server = WebServer::start(vec![(400, json!({"error": "invalid_grant"}))]).await;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oauth.toml");
    write_private(&path, &tokens("at-0", "rt-0", 1));
    let store = OAuthStore::load(&path)
        .unwrap()
        .with_anthropic(anthropic(&server));

    let err = store
        .access_token(OAuthProvider::Anthropic)
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("anthropic login expired"), "{err}");
    assert!(store.is_logged_in(OAuthProvider::Anthropic));
}

/// A store logged in to Anthropic with `access_token`, valid for a day.
fn logged_in(dir: &Path, access_token: &str) -> Arc<OAuthStore> {
    let path = dir.join("oauth.toml");
    write_private(&path, &tokens(access_token, "rt", far_future()));
    Arc::new(OAuthStore::load(&path).unwrap())
}

fn anthropic_env_set() -> bool {
    std::env::var_os("ANTHROPIC_API_KEY").is_some_and(|v| !v.is_empty())
}

#[tokio::test]
async fn oauth_login_overrides_anthropic_api_key() {
    if anthropic_env_set() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig::parse(
        "[anthropic]\napi_key = \"sk-ignored\"\nendpoint = \"http://127.0.0.1:9/v1\"\n",
    )
    .unwrap()
    .with_oauth(logged_in(dir.path(), "at-1"));
    let source = auth.credential_source(AdapterKind::Anthropic);
    assert_eq!(source, CredentialSource::Login(OAuthProvider::Anthropic));
    assert_eq!(source.to_string(), "Claude Pro/Max login");
    let client = auth.client().unwrap();

    let target = client
        .resolve_service_target("claude-sonnet-4-5")
        .await
        .unwrap();
    let AuthData::RequestOverride { url, headers } = target.auth else {
        panic!("expected a request override, got {:?}", target.auth);
    };
    assert_eq!(url, "http://127.0.0.1:9/v1/messages");
    let header = |name: &str| {
        headers
            .iter()
            .find(|(k, _)| *k == name)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(header("authorization").as_deref(), Some("Bearer at-1"));
    assert!(
        header("anthropic-beta")
            .unwrap()
            .contains("oauth-2025-04-20")
    );
    assert!(header("user-agent").unwrap().starts_with("claude-cli/"));
    assert_eq!(header("x-app").as_deref(), Some("cli"));
    assert!(header("anthropic-version").is_some());
    assert!(header("x-api-key").is_none());
}

#[tokio::test]
async fn oauth_login_leaves_other_adapters_alone() {
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig::parse("[mistral]\napi_key = \"sk-mistral\"\n")
        .unwrap()
        .with_oauth(logged_in(dir.path(), "at-1"));
    let client = auth.client().unwrap();

    let target = client
        .resolve_service_target("mistral::mistral-small")
        .await
        .unwrap();
    assert_eq!(target.auth.single_key_value().unwrap(), "sk-mistral");
}

#[tokio::test]
async fn oauth_login_adds_adapter_and_reports_expiry() {
    if anthropic_env_set() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig::default();
    assert!(!auth.configured_adapters().contains(&AdapterKind::Anthropic));

    let server = WebServer::start(vec![(400, json!({"error": "invalid_grant"}))]).await;
    let path = dir.path().join("oauth.toml");
    write_private(&path, &tokens("at-0", "rt-0", 1));
    let store = OAuthStore::load(&path)
        .unwrap()
        .with_anthropic(anthropic(&server));
    let auth = auth.with_oauth(Arc::new(store));
    assert!(!auth.is_empty());
    assert!(auth.configured_adapters().contains(&AdapterKind::Anthropic));

    let err = auth
        .client()
        .unwrap()
        .resolve_service_target("claude-sonnet-4-5")
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("anthropic login expired"), "{err}");
}

#[tokio::test]
async fn oauth_login_lists_models() {
    if anthropic_env_set() {
        return;
    }
    let server = WebServer::start(vec![(
        200,
        json!({"data": [{"id": "claude-sonnet-4-5"}, {"id": "claude-opus-4-1"}]}),
    )])
    .await;
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig::parse(&format!(
        "[anthropic]\nendpoint = \"{}\"\n",
        server.url("/v1")
    ))
    .unwrap()
    .with_oauth(logged_in(dir.path(), "at-1"));
    let agent = Agent::with_client(auth.client().unwrap(), "claude-sonnet-4-5")
        .with_oauth(auth.oauth_logins());

    let list = agent.list_models(&[AdapterKind::Anthropic]).await;
    assert!(list.errors.is_empty(), "{:?}", list.errors);
    let ids: Vec<_> = list.models.iter().map(|m| m.id.as_str()).collect();
    assert_eq!(ids, ["claude-opus-4-1", "claude-sonnet-4-5"]);
    assert!(list.models.iter().all(|m| m.provider == "anthropic"));

    let req = &server.requests()[0];
    assert_eq!(req.method, "GET");
    assert_eq!(req.path, "/v1/models?limit=1000");
    assert_eq!(req.header("authorization"), Some("Bearer at-1"));
    assert!(
        req.header("anthropic-beta")
            .unwrap()
            .contains("oauth-2025-04-20")
    );
    assert_eq!(req.header("x-api-key"), None);
}

/// Send one prompt with `system` through `auth` to `server` and return the
/// request body; the fake server does not stream, so the prompt fails.
async fn sent_system(auth: AuthConfig, server: &WebServer) -> Value {
    // Only the first request matters: the server cannot answer it as a
    // stream, and retrying would wait half a minute for nothing.
    let no_retry = RetryPolicy {
        max_retries: 0,
        ..RetryPolicy::default()
    };
    let mut agent = Agent::with_client(auth.client().unwrap(), "claude-sonnet-4-5")
        .with_oauth(auth.oauth_logins())
        .with_retry(no_retry)
        .with_system("own prompt");
    let _ = agent.prompt("hi", |_| {}).await;
    server.requests()[0].json()["system"].clone()
}

#[tokio::test]
async fn oauth_login_prefixes_system_prompt() {
    if anthropic_env_set() {
        return;
    }
    let server = WebServer::start(vec![(200, json!({}))]).await;
    let dir = tempfile::tempdir().unwrap();
    let auth = AuthConfig::parse(&format!(
        "[anthropic]\nendpoint = \"{}\"\n",
        server.url("/v1")
    ))
    .unwrap()
    .with_oauth(logged_in(dir.path(), "at-1"));

    let system = sent_system(auth, &server).await;
    assert_eq!(
        system[0]["text"],
        "You are Claude Code, Anthropic's official CLI for Claude."
    );
    assert!(system[0].get("cache_control").is_none());
    assert_eq!(system[1]["text"], "own prompt");
    assert_eq!(system[1]["cache_control"], json!({"type": "ephemeral"}));
    assert_eq!(system.as_array().unwrap().len(), 2);
}

#[tokio::test]
async fn api_key_keeps_system_prompt() {
    if anthropic_env_set() {
        return;
    }
    let server = WebServer::start(vec![(200, json!({}))]).await;
    let auth = AuthConfig::parse(&format!(
        "[anthropic]\napi_key = \"sk-ant\"\nendpoint = \"{}\"\n",
        server.url("/v1")
    ))
    .unwrap();

    let system = sent_system(auth, &server).await;
    assert_eq!(system.as_array().unwrap().len(), 1);
    assert_eq!(system[0]["text"], "own prompt");
    assert_eq!(system[0]["cache_control"], json!({"type": "ephemeral"}));
}

#[tokio::test]
async fn cancelled_refresh_still_saves_rotated_token() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;
    use tokio::sync::Notify;

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let received = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let server = tokio::spawn({
        let received = Arc::clone(&received);
        let release = Arc::clone(&release);
        async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = stream.read(&mut buf).await.unwrap();
            received.notify_one();
            release.notified().await;
            let body = json!({
                "access_token": "at-rotated",
                "refresh_token": "rt-rotated",
                "expires_in": 3600
            })
            .to_string();
            let resp = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(resp.as_bytes()).await.unwrap();
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("oauth.toml");
    write_private(&path, &tokens("at-0", "rt-0", 1));
    let store = OAuthStore::load(&path)
        .unwrap()
        .with_anthropic(anthropic_at(format!("http://{addr}/token")));

    // Cancel the caller once the server has received the refresh request.
    tokio::select! {
        res = store.access_token(OAuthProvider::Anthropic) => {
            panic!("refresh finished before cancellation: {res:?}");
        }
        _ = received.notified() => {}
    }

    release.notify_one();
    server.await.unwrap();

    // The detached refresh saved the rotated token without calling the server again.
    let token = store.access_token(OAuthProvider::Anthropic).await.unwrap();
    assert_eq!(token, "at-rotated");
    let saved = std::fs::read_to_string(&path).unwrap();
    assert!(saved.contains("refresh_token = \"rt-rotated\""), "{saved}");
}
