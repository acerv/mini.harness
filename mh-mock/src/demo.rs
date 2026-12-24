// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Made-up sessions and answers.

use std::time::Duration;

use crate::session::{Output, Status, Step, Tool, Turn};

const FLOW_RS: &str = r#"// SPDX-License-Identifier: GPL-3.0-or-later

//! The OAuth flows: a login pasted back by the user, and a refresh.

use std::fmt;
use std::io;
use std::time::Duration;

use aws_lc_rs::digest::{SHA256, digest};
use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

/// How a token endpoint wants its body.
#[derive(Debug, Clone, Copy)]
pub enum BodyFormat {
    Form,
    Json,
}

/// What a provider needs for a login.
#[derive(Debug, Clone)]
pub struct FlowConfig {
    pub client_id: &'static str,
    pub auth_url: &'static str,
    pub redirect_uri: &'static str,
    pub token_url: &'static str,
    pub scopes: &'static [&'static str],
    pub body: BodyFormat,
}

/// A token, with its secrets kept out of `Debug`.
pub struct Token {
    pub access_token: String,
    pub refresh_token: Option<String>,
    pub expires_in: Option<Duration>,
}"#;

const MOD_RS: &str = r#"//! Logins with OAuth, and the tokens they give.

mod anthropic;
mod flow;
mod store;

pub use flow::{FlowConfig, Login, Rejected, Token};
pub use store::Store;

/// The tokens of a provider, refreshed when they expire.
pub struct Tokens {
    token: Token,
    config: &'static FlowConfig,
}"#;

const CLIPPY: &str = r#"    Checking mh-core v0.1.0 (/home/acer/Projects/mini.harness/mh-core)
warning: unused import: `std::io`
 --> mh-core/src/oauth/flow.rs:6:5
  |
6 | use std::io;
  |     ^^^^^^^
  |
  = note: `-D unused-imports` implied by `-D warnings`
  = help: to override `-D warnings` add `#[allow(unused_imports)]`

warning: function `http_client` is never used
  --> mh-core/src/oauth/flow.rs:88:15
   |
88 | pub(crate) fn http_client() -> reqwest::Client {
   |               ^^^^^^^^^^^
   |
   = note: `-D dead-code` implied by `-D warnings`

error: could not compile `mh-core` (lib) due to 2 previous errors"#;

const TESTS: [&str; 22] = [
    "authorize_url_has_the_scopes",
    "authorize_url_has_the_challenge",
    "verifier_is_the_state",
    "finish_takes_a_code_and_state",
    "finish_takes_a_bare_code",
    "finish_rejects_another_state",
    "finish_rejects_an_empty_code",
    "token_debug_hides_secrets",
    "token_reads_expires_in",
    "token_without_refresh",
    "refresh_keeps_the_old_refresh_token",
    "refresh_takes_a_new_refresh_token",
    "rejected_invalid_grant",
    "rejected_shows_the_description",
    "form_body",
    "json_body",
    "store_saves_tokens",
    "store_loads_tokens",
    "store_forgets_tokens",
    "store_file_is_private",
    "tokens_refresh_when_expired",
    "tokens_keep_when_fresh",
];

fn text(lines: &str) -> Vec<Output> {
    lines.lines().map(|l| Output::Text(l.to_owned())).collect()
}

fn tool(name: &str, detail: &str, secs: u64, output: Vec<Output>) -> Tool {
    Tool {
        name: name.to_owned(),
        detail: detail.to_owned(),
        status: Status::Done,
        elapsed: Duration::from_secs(secs),
        output,
    }
}

fn failed(tool: Tool) -> Tool {
    Tool {
        status: Status::Failed,
        ..tool
    }
}

/// A diff from its first line number and lines with their sign, each
/// numbered as harness does: the old number for a removed line, the new
/// one otherwise.
fn diff(first: usize, lines: &[(char, &str)]) -> Vec<Output> {
    let (mut old, mut new) = (first, first);
    lines
        .iter()
        .map(|&(sign, text)| {
            let number = match sign {
                '-' => post_increment(&mut old),
                '+' => post_increment(&mut new),
                _ => {
                    old += 1;
                    post_increment(&mut new)
                }
            };
            Output::Diff(number, sign, text.to_owned())
        })
        .collect()
}

/// Return `n`, then add one to it.
fn post_increment(n: &mut usize) -> usize {
    *n += 1;
    *n - 1
}

/// The output of `cargo test` running `tests`, the last one failing when
/// `fail` is set.
fn cargo_test(tests: &[&str], fail: bool) -> Vec<Output> {
    let mut out = format!("running {} tests\n", tests.len());
    for (i, name) in tests.iter().enumerate() {
        let failed = fail && i + 1 == tests.len();
        let result = if failed { "FAILED" } else { "ok" };
        out.push_str(&format!("test oauth::{name} ... {result}\n"));
    }
    if fail {
        out.push_str(concat!(
            "\nfailures:\n\n",
            "---- oauth::refresh_after_expiry stdout ----\n",
            "thread 'refresh_after_expiry' panicked at mh-core/tests/oauth.rs:214:5:\n",
            "assertion `left == right` failed\n",
            "  left: Some(\"old\")\n",
            " right: Some(\"new\")\n\n",
            "test result: FAILED. 22 passed; 1 failed; 0 ignored; finished in 0.43s",
        ));
    } else {
        let n = tests.len();
        out.push_str(&format!(
            "\ntest result: ok. {n} passed; 0 failed; 0 ignored; finished in 0.41s"
        ));
    }
    text(&out)
}

/// A session of three turns.
pub fn session() -> Vec<Turn> {
    let mut more_tests = TESTS.to_vec();
    more_tests.push("refresh_after_expiry");
    vec![
        Turn {
            prompt: "fix the clippy warnings in mh-core".to_owned(),
            steps: vec![
                Step::Thought(Duration::from_secs(3)),
                Step::Text("Let me check what clippy reports.".to_owned()),
                Step::Tool(failed(tool(
                    "bash",
                    "cargo clippy -p mh-core --all-targets -- -D warnings",
                    4,
                    text(CLIPPY),
                ))),
                Step::Group(vec![
                    tool("read", "mh-core/src/oauth/flow.rs", 0, text(FLOW_RS)),
                    tool("read", "mh-core/src/oauth/mod.rs", 0, text(MOD_RS)),
                ]),
                Step::Text(
                    "Two warnings: `std::io` is imported but never used, and \
                     `http_client` lost its last caller when the transport \
                     moved into `request_token`. Both can go."
                        .to_owned(),
                ),
                Step::Tool(tool(
                    "edit",
                    "mh-core/src/oauth/flow.rs",
                    0,
                    diff(
                        5,
                        &[
                            (' ', "use std::fmt;"),
                            ('-', "use std::io;"),
                            (' ', "use std::time::Duration;"),
                        ],
                    ),
                )),
                Step::Tool(tool(
                    "edit",
                    "mh-core/src/oauth/flow.rs",
                    0,
                    diff(
                        84,
                        &[
                            (' ', "}"),
                            (' ', ""),
                            ('-', "/// The client every request of a flow goes through."),
                            ('-', "pub(crate) fn http_client() -> reqwest::Client {"),
                            ('-', "    reqwest::Client::builder()"),
                            ('-', "        .redirect(reqwest::redirect::Policy::none())"),
                            ('-', "        .build()"),
                            ('-', "        .expect(\"a client with no TLS options\")"),
                            ('-', "}"),
                            ('-', ""),
                            (' ', "/// Ask `config.token_url` for a token with `params`."),
                            (' ', "async fn request_token("),
                        ],
                    ),
                )),
                Step::Tool(tool(
                    "bash",
                    "cargo test -p mh-core",
                    6,
                    cargo_test(&TESTS, false),
                )),
                Step::Text(
                    "Removed the unused import and the dead `http_client` \
                     helper. Clippy is clean and the 22 tests pass."
                        .to_owned(),
                ),
            ],
        },
        Turn {
            prompt: "add a test: a refresh after expiry takes the new refresh token".to_owned(),
            steps: vec![
                Step::Thought(Duration::from_secs(2)),
                Step::Tool(tool(
                    "edit",
                    "mh-core/tests/oauth.rs",
                    0,
                    diff(
                        201,
                        &[
                            (' ', "}"),
                            ('+', ""),
                            ('+', "#[tokio::test]"),
                            ('+', "async fn refresh_after_expiry() {"),
                            ('+', "    let server = TokenServer::start(json!({"),
                            ('+', "        \"access_token\": \"a2\","),
                            ('+', "        \"refresh_token\": \"new\","),
                            ('+', "        \"expires_in\": 3600,"),
                            ('+', "    }));"),
                            ('+', "    let mut tokens = expired_tokens(&server, \"old\");"),
                            ('+', "    tokens.refresh().await.unwrap();"),
                            ('+', "    assert_eq!(tokens.refresh_token(), Some(\"new\"));"),
                            ('+', "}"),
                        ],
                    ),
                )),
                Step::Tool(failed(tool(
                    "bash",
                    "cargo test -p mh-core --test oauth",
                    5,
                    cargo_test(&more_tests, true),
                ))),
                Step::Text(
                    "The test fails: `refresh` keeps the old refresh token even when the \
                     server sends a new one. That is the bug the test is for."
                        .to_owned(),
                ),
                Step::Tool(tool(
                    "edit",
                    "mh-core/src/oauth/mod.rs",
                    0,
                    diff(
                        41,
                        &[
                            (' ', "let token = flow::refresh(self.config, refresh).await?;"),
                            ('-', "self.token.access_token = token.access_token;"),
                            ('+', "self.token = Token {"),
                            ('+', "    refresh_token: token.refresh_token.or(self.token.refresh_token.take()),"),
                            ('+', "    ..token"),
                            ('+', "};"),
                        ],
                    ),
                )),
                Step::Tool(tool(
                    "bash",
                    "cargo test -p mh-core --test oauth",
                    5,
                    cargo_test(&more_tests, false),
                )),
                Step::Text("Fixed `Tokens::refresh` to keep the new refresh token, and added `refresh_after_expiry`.".to_owned()),
            ],
        },
        Turn {
            prompt: "why does MH_MODEL win over the model of a resumed session?".to_owned(),
            steps: vec![
                Step::Group(vec![
                    tool("grep", "MH_MODEL mh-cli/src", 0, text("mh-cli/src/main.rs:41:    #[arg(long, env = \"MH_MODEL\")]")),
                    tool("grep", "fn open_session mh-cli/src", 0, text("mh-cli/src/main.rs:212:fn open_session(")),
                ]),
                Step::Tool(tool("read", "mh-cli/src/main.rs:205", 0, text(concat!(
                    "    let model = args.model.clone().or(config.model.clone());\n",
                    "    let session = open_session(&args, &cwd, &generic)?;\n",
                    "    let agent = with_settings(session.agent(model), &config);",
                )))),
                Step::Text(
                    "clap reads `MH_MODEL` into `args.model`, so to the code it looks the same \
                     as `--model`: an explicit choice, which is meant to win over the model saved \
                     in the session. If the variable should only set a default, it has to move \
                     next to `config.model`, which a resumed session does override.\n\n\
                     I can change that: read `MH_MODEL` in `load_config` instead of through clap."
                        .to_owned(),
                ),
            ],
        },
    ]
}

/// The steps of a made-up answer to any prompt.
pub fn reply() -> Vec<Step> {
    vec![
        Step::Thought(Duration::from_secs(1)),
        Step::Text("Let me look at the code first.".to_owned()),
        Step::Group(vec![
            tool(
                "grep",
                "load_config mh-cli/src",
                0,
                text("mh-cli/src/main.rs:88:fn load_config(args: &Args) -> io::Result<Config> {"),
            ),
            tool(
                "grep",
                "fn load mh-cli/src/config.rs",
                0,
                text("mh-cli/src/config.rs:64:pub fn load(path: &Path) -> io::Result<Config> {"),
            ),
        ]),
        Step::Tool(tool(
            "read",
            "mh-cli/src/main.rs:88",
            0,
            text(
                "fn load_config(args: &Args) -> io::Result<Config> {\n    let path = args.config.clone().unwrap_or_else(config::default_path);\n    config::load(&path)\n}",
            ),
        )),
        Step::Tool(tool(
            "bash",
            "cargo check --workspace",
            2,
            text(
                "    Checking mh-cli v0.1.0 (/home/acer/Projects/mini.harness/mh-cli)\n    Finished `dev` profile [unoptimized + debuginfo] target(s) in 1.84s",
            ),
        )),
        Step::Text("It builds, and nothing needs to change.".to_owned()),
    ]
}
