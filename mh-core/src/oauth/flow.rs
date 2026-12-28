// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! OAuth login: an authorization code with PKCE (RFC 6749, RFC 7636),
//! which the provider page shows for the user to paste back.
//!
//! [`start`] begins a login and returns a [`Login`] telling the user what
//! page to open; finishing it yields a [`Token`]. [`refresh`] renews a
//! token later.

use std::fmt;
use std::time::Duration;

use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use reqwest::Url;
use reqwest::header::{ACCEPT, CONTENT_TYPE};
use serde_json::{Map, Value};

use crate::Error;
use crate::error::chain;

/// Longest wait for a connection to the server.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Longest wait for a whole request: a refresh holds the lock of
/// `oauth.toml` meanwhile, which other `mh` processes wait for.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

/// Random bytes in a PKCE verifier: 43 characters once encoded, the
/// shortest RFC 7636 allows.
const VERIFIER_BYTES: usize = 32;

/// Random bytes in a `state`.
const STATE_BYTES: usize = 16;

/// How token requests encode their parameters.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum BodyFormat {
    /// `application/x-www-form-urlencoded`, as RFC 6749 requires.
    #[default]
    Form,
    /// A JSON object of strings, for servers that only accept JSON.
    Json,
}

/// Provider settings for a login.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlowConfig {
    pub client_id: String,
    /// The page where the user grants access.
    pub auth_url: String,
    /// The provider page showing the code to paste back.
    pub redirect_uri: String,
    pub token_url: String,
    pub scopes: Vec<String>,
    /// Extra parameters added to the authorization URL.
    pub auth_params: Vec<(String, String)>,
    /// Send the PKCE verifier as `state` instead of a random value, for
    /// providers that expect it.
    pub verifier_as_state: bool,
    pub body: BodyFormat,
}

/// Tokens returned by a successful login or refresh.
#[derive(Clone, PartialEq, Eq)]
pub struct Token {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<Duration>,
}

impl fmt::Debug for Token {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Token")
            .field("access_token", &"REDACTED")
            .field(
                "refresh_token",
                &self.refresh_token.as_ref().map(|_| "REDACTED"),
            )
            .field("expires_in", &self.expires_in)
            .finish()
    }
}

impl Token {
    /// The token in a successful token response `value`. Errors name the
    /// field that does not fit, never its value, which may be a secret.
    fn parse(value: &Value) -> Result<Self, Error> {
        let invalid = |what: &str| format!("invalid token response: {what}");
        let unexpected = |name: &str| invalid(&format!("unexpected `{name}`"));
        let field = |name: &str| value.get(name).filter(|v| !v.is_null());
        let string = |name: &str| match field(name) {
            None => Ok(None),
            Some(Value::String(s)) if s.is_empty() => Ok(None),
            Some(Value::String(s)) => Ok(Some(s.clone())),
            Some(_) => Err(unexpected(name)),
        };
        let expires_in = match field("expires_in") {
            None => None,
            Some(v) => Some(v.as_u64().ok_or_else(|| unexpected("expires_in"))?),
        };
        Ok(Self {
            access_token: string("access_token")?
                .ok_or_else(|| invalid("missing `access_token`"))?,
            refresh_token: string("refresh_token")?,
            expires_in: expires_in.map(Duration::from_secs),
        })
    }
}

/// The server refused a token request with an OAuth error (RFC 6749,
/// section 5.2), such as `invalid_grant`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejected {
    pub error: String,
    pub description: Option<String>,
}

impl fmt::Display for Rejected {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "login rejected: {}", self.error)?;
        match &self.description {
            Some(description) => write!(f, ": {description}"),
            None => Ok(()),
        }
    }
}

impl std::error::Error for Rejected {}

/// A login waiting for the code the user pastes.
pub struct Login {
    config: FlowConfig,
    url: Url,
    state: String,
    verifier: String,
}

impl fmt::Debug for Login {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Login").field("url", &self.url).finish()
    }
}

/// Begin a login with `config`.
pub fn start(config: &FlowConfig) -> Result<Login, Error> {
    let verifier = random(VERIFIER_BYTES)?;
    let challenge = URL_SAFE_NO_PAD.encode(digest(&SHA256, verifier.as_bytes()));
    let state = if config.verifier_as_state {
        verifier.clone()
    } else {
        random(STATE_BYTES)?
    };
    let mut url = Url::parse(&config.auth_url)?;
    {
        let mut query = url.query_pairs_mut();
        query
            .append_pair("response_type", "code")
            .append_pair("client_id", &config.client_id)
            .append_pair("redirect_uri", &config.redirect_uri)
            .append_pair("state", &state)
            .append_pair("code_challenge", &challenge)
            .append_pair("code_challenge_method", "S256");
        if !config.scopes.is_empty() {
            query.append_pair("scope", &config.scopes.join(" "));
        }
        query.extend_pairs(&config.auth_params);
    }
    Ok(Login {
        config: config.clone(),
        url,
        state,
        verifier,
    })
}

impl Login {
    /// Page the user must open.
    pub fn url(&self) -> &str {
        self.url.as_str()
    }

    /// Finish with the pasted `input`: the code, `code#state`, a
    /// `code=…&state=…` query, or the whole redirect URL.
    ///
    /// `state` is also sent to the token endpoint: some providers require
    /// it, and RFC 6749 servers ignore unknown parameters.
    pub async fn finish(self, input: &str) -> Result<Token, Error> {
        let (code, state) = parse_code(input)?;
        if state.is_some_and(|s| s != self.state) {
            return Err("login failed: state mismatch".into());
        }
        if code.is_empty() {
            return Err("login failed: empty authorization code".into());
        }
        let params = [
            ("grant_type", "authorization_code"),
            ("code", &code),
            ("redirect_uri", &self.config.redirect_uri),
            ("client_id", &self.config.client_id),
            ("code_verifier", &self.verifier),
            ("state", &self.state),
        ];
        request_token(&self.config, &params).await
    }
}

/// Renew an access token with `refresh_token`. A refusal of the server is
/// a [`Rejected`] error.
pub async fn refresh(config: &FlowConfig, refresh_token: &str) -> Result<Token, Error> {
    let params = [
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("client_id", &config.client_id),
    ];
    request_token(config, &params).await
}

/// A client for the servers of a login, which never follows redirects.
pub(crate) fn http_client() -> Result<reqwest::Client, Error> {
    Ok(reqwest::Client::builder()
        .redirect(reqwest::redirect::Policy::none())
        .connect_timeout(CONNECT_TIMEOUT)
        .timeout(REQUEST_TIMEOUT)
        .build()?)
}

/// `bytes` random bytes, encoded as URL-safe base64.
fn random(bytes: usize) -> Result<String, Error> {
    let mut buf = vec![0; bytes];
    aws_lc_rs::rand::fill(&mut buf).map_err(|_| "no random bytes for the login")?;
    Ok(URL_SAFE_NO_PAD.encode(buf))
}

/// Split pasted login `input` into its code and optional state.
fn parse_code(input: &str) -> Result<(String, Option<String>), Error> {
    let input = input.trim();
    let query = if input.starts_with("http://") || input.starts_with("https://") {
        Url::parse(input)?.query().unwrap_or_default().to_owned()
    } else if let Some((code, state)) = input.split_once('#') {
        return Ok((code.to_owned(), Some(state.to_owned())));
    } else if input.contains("code=") {
        input.to_owned()
    } else {
        return Ok((input.to_owned(), None));
    };
    let param = |name: &str| {
        form_urlencoded::parse(query.as_bytes())
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.into_owned())
    };
    Ok((param("code").unwrap_or_default(), param("state")))
}

/// Ask the token endpoint of `config` for a token with `params`.
async fn request_token(config: &FlowConfig, params: &[(&str, &str)]) -> Result<Token, Error> {
    let (content_type, body) = match config.body {
        BodyFormat::Form => (
            "application/x-www-form-urlencoded",
            form_urlencoded::Serializer::new(String::new())
                .extend_pairs(params)
                .finish()
                .into_bytes(),
        ),
        BodyFormat::Json => {
            let fields: Map<String, Value> = params
                .iter()
                .map(|&(k, v)| (k.to_owned(), Value::from(v)))
                .collect();
            ("application/json", serde_json::to_vec(&fields)?)
        }
    };
    let failed = |err: reqwest::Error| format!("request failed: {}", chain(&err));
    let response = http_client()?
        .post(&config.token_url)
        .header(ACCEPT, "application/json")
        .header(CONTENT_TYPE, content_type)
        .body(body)
        .send()
        .await
        .map_err(failed)?;
    let status = response.status();
    let body = response.bytes().await.map_err(failed)?;
    let value: Option<Value> = serde_json::from_slice(&body).ok();
    if status.is_success() {
        return Token::parse(&value.ok_or("invalid token response: not JSON")?);
    }
    let text = |name: &str| {
        let field = value.as_ref()?.get(name)?.as_str()?;
        Some(field.to_owned())
    };
    match text("error") {
        Some(error) => Err(Rejected {
            error,
            description: text("error_description"),
        }
        .into()),
        None => Err(format!("request failed: HTTP {status}").into()),
    }
}
