// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! `mh`, a small coding agent for the terminal: it runs one prompt, with
//! standard input appended, then exits.
//!
//! ```sh
//! mh "fix the typo in README.md"
//! git diff | mh "review this"
//! mh --login anthropic             # use a Claude Pro/Max subscription
//! ```
//!
//! genai picks the provider from the model name and reads the matching API
//! key, e.g. `DEEPSEEK_API_KEY`. Settings may also come from a config file
//! (see `config.rs`). The tools run in this process, as the user; their
//! commands get none of its API keys.

mod config;

use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use clap::Parser;
use genai::chat::ChatMessage;
use mh_cli::{
    PromptSaver, PromptStats, Session, Signals, TRUNCATED_NOTICE, command_env, out, outln,
    printable, protect_self, pruned_notice, retry_notice, summary,
};
use mh_core::oauth::flow::Login;
use mh_core::oauth::{OAuthProvider, OAuthStore};
use mh_core::tools::{Engine, OutputFiles, Searcher, ToolContext, WebClient};
use mh_core::{
    Agent, AuthConfig, Command, Error, Event, Installed, OutputSchema, Permission, Permissions,
    SessionData, SessionStore, Skill, Skills, Thinking, TokenUsage,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::runtime::Runtime;

/// Largest standard input added to the prompt.
const MAX_STDIN_BYTES: u64 = 4 << 20;

/// Largest file `--output-schema` reads.
const MAX_SCHEMA_BYTES: u64 = 256 << 10;

/// A small coding agent for the terminal: runs one prompt, with standard
/// input appended, then exits.
#[derive(Parser)]
#[command(version)]
pub struct Args {
    /// Model to use; its name picks the provider [default: deepseek-chat]
    #[arg(long, env = "MH_MODEL")]
    model: Option<String>,

    /// Thinking effort: default, off, low, medium, high, xhigh, max
    #[arg(long, env = "MH_THINKING", value_name = "LEVEL")]
    thinking: Option<Thinking>,

    /// Compact at this many prompt tokens, 0 disables [default: 100000]
    #[arg(long, env = "MH_AUTO_COMPACT_TOKENS", value_name = "TOKENS")]
    auto_compact_tokens: Option<u64>,

    /// Continue the latest session in this folder
    #[arg(
        short = 'c',
        long = "continue",
        group = "previous",
        conflicts_with = "no_session"
    )]
    continue_session: bool,

    /// Resume the session ID
    #[arg(
        short = 'r',
        long = "resume",
        value_name = "ID",
        group = "previous",
        conflicts_with_all = ["continue_session", "no_session"]
    )]
    resume_session: Option<String>,

    /// With --continue or --resume, go on in a copy of the session
    #[arg(long, requires = "previous")]
    fork: bool,

    /// Do not read or write session files
    #[arg(long)]
    no_session: bool,

    /// Let web_fetch reach only HOST (repeatable)
    #[arg(long, value_name = "HOST")]
    web_host: Vec<String>,

    /// Search with this SearXNG instance instead of DuckDuckGo
    #[arg(long, value_name = "URL")]
    searxng_url: Option<String>,

    /// Pass environment variable NAME to commands (repeatable)
    #[arg(long, value_name = "NAME")]
    pass_env: Vec<String>,

    /// Config file [default: ~/.mh/config.toml]
    #[arg(long, env = config::ENV, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Log in to a subscription (anthropic), then exit
    #[arg(long, value_name = "PROVIDER", conflicts_with_all = ["logout", "prompt"])]
    login: Option<OAuthProvider>,

    /// Log out of a subscription, then exit
    #[arg(long, value_name = "PROVIDER", conflicts_with = "prompt")]
    logout: Option<OAuthProvider>,

    /// Install or update the bundled skills, then exit
    #[arg(long, conflicts_with_all = ["login", "logout", "prompt"])]
    install_skills: bool,

    /// Run TOOL without asking (repeatable)
    #[arg(long, value_name = "TOOL")]
    allow_tool: Vec<String>,

    /// Ask before each call of TOOL (repeatable)
    #[arg(long, value_name = "TOOL")]
    ask_tool: Vec<String>,

    /// Do not offer TOOL to the model (repeatable)
    #[arg(long, value_name = "TOOL")]
    deny_tool: Vec<String>,

    /// The permissions of the config file, which the options above replace
    /// tool by tool.
    #[arg(skip)]
    config_permissions: config::PermissionsConfig,

    /// Answer with JSON matching this JSON Schema
    #[arg(long, value_name = "FILE")]
    output_schema: Option<PathBuf>,

    /// Prompt to run; standard input is appended
    prompt: Vec<String>,
}

fn main() -> ExitCode {
    match launch(Args::parse()) {
        Ok(code) => code,
        Err(err) => {
            eprintln!("error: {}", printable(&err.to_string()));
            ExitCode::FAILURE
        }
    }
}

fn launch(mut args: Args) -> Result<ExitCode, Error> {
    // Before any key or token is read.
    protect_self()?;
    if args.install_skills {
        return install_skills();
    }
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    if let Some(provider) = args.login {
        runtime.block_on(login(provider))?;
    } else if let Some(provider) = args.logout {
        runtime.block_on(logout(provider))?;
    } else {
        let defaults = apply_config(&mut args)?;
        return run_until_signal(runtime, args, defaults);
    }
    Ok(ExitCode::SUCCESS)
}

/// Install the bundled skills and tell what was done with each one.
fn install_skills() -> Result<ExitCode, Error> {
    let dir = config::skills_path().ok_or("cannot install skills: HOME is not set")?;
    let mut code = ExitCode::SUCCESS;
    for (name, res) in mh_core::install_skills(&dir)? {
        match res {
            Ok(Installed::Added) => println!("Added {name}."),
            Ok(Installed::Updated) => println!("Updated {name}."),
            Ok(Installed::Current) => println!("{name} is up to date."),
            Ok(Installed::Kept) => eprintln!(
                "warning: kept {name}, which you changed; the new version is in {}",
                dir.join(name)
                    .join(format!("{}.new", mh_core::SKILL_FILE))
                    .display()
            ),
            Err(err) => {
                eprintln!("error: {name}: {}", printable(&err.to_string()));
                code = ExitCode::FAILURE;
            }
        }
    }
    Ok(code)
}

fn oauth_store() -> Result<OAuthStore, Error> {
    let path = config::oauth_path().ok_or("cannot store logins: HOME is not set")?;
    OAuthStore::load(path)
}

/// Log in to `provider` and save the login.
async fn login(provider: OAuthProvider) -> Result<(), Error> {
    let store = oauth_store()?;
    let token = match store.start_login(provider).await? {
        Login::Paste(login) => {
            println!(
                "Open this page to log in to {provider}:\n\n{}\n",
                login.url()
            );
            print!("Paste the authorization code: ");
            io::stdout().flush()?;
            let mut input = String::new();
            BufReader::new(tokio::io::stdin())
                .read_line(&mut input)
                .await?;
            if input.trim().is_empty() {
                return Err("login cancelled".into());
            }
            login.finish(&input).await?
        }
        Login::Callback(login) => {
            println!(
                "Open this page to log in to {provider}:\n\n{}\n",
                login.url()
            );
            println!("Waiting for the browser...");
            login.finish().await?
        }
        Login::Device(login) => {
            println!(
                "Open {} and enter the code {} to log in to {provider}.",
                login.url(),
                login.user_code()
            );
            println!("Waiting for approval...");
            login.finish().await?
        }
    };
    store.finish_login(provider, &token).await?;
    println!("Logged in to {provider}.");
    if let Some(var) = provider
        .adapter()
        .default_key_env_name()
        .filter(|v| std::env::var_os(v).is_some_and(|v| !v.is_empty()))
    {
        eprintln!("warning: {var} is set and is used instead of the login");
    }
    Ok(())
}

async fn logout(provider: OAuthProvider) -> Result<(), Error> {
    if oauth_store()?.logout(provider).await? {
        println!("Logged out of {provider}.");
    } else {
        println!("Not logged in to {provider}.");
    }
    Ok(())
}

/// What the config file picks when neither the command line nor a resumed
/// session does.
#[derive(Default)]
struct Defaults {
    model: Option<String>,
    thinking: Option<Thinking>,
}

/// Add the settings of the config file to `args`, and return the config's
/// defaults so resumed sessions keep their own model and thinking effort
/// unless `--model` or `--thinking` was explicitly set.
fn apply_config(args: &mut Args) -> Result<Defaults, Error> {
    let (path, required) = match args.config.take() {
        Some(path) => (path, true),
        None => match config::default_path() {
            Some(path) => (path, false),
            None => return Ok(Defaults::default()),
        },
    };
    let config = config::load(&path, required)?;
    let generic = config.generic;
    args.auto_compact_tokens = args.auto_compact_tokens.or(generic.auto_compact_tokens);
    args.searxng_url = args.searxng_url.take().or(generic.searxng_url);
    args.web_host.extend(generic.web_hosts);
    args.pass_env.extend(generic.pass_env);
    args.config_permissions = config.permissions;
    Ok(Defaults {
        model: generic.model,
        thinking: generic.thinking,
    })
}

/// [`run`] on `runtime`, leaving with `128 + signal` when a signal stopped it.
fn run_until_signal(runtime: Runtime, args: Args, defaults: Defaults) -> Result<ExitCode, Error> {
    let signals = {
        let _runtime = runtime.enter();
        Signals::listen()?
    };
    let res = runtime.block_on(run(args, defaults, signals.clone()));
    let Some(signal) = signals.received() else {
        return res;
    };
    if let Err(err) = res {
        eprintln!("error: {}", printable(&err.to_string()));
    }
    // A read of standard input left waiting would never end.
    runtime.shutdown_background();
    Ok(ExitCode::from(128 + signal as u8))
}

async fn run(args: Args, defaults: Defaults, mut signals: Signals) -> Result<ExitCode, Error> {
    let cwd = std::env::current_dir()?;
    let schema = args.output_schema.as_deref().map(read_schema).transpose()?;
    // Standard input may never end: a signal stops the wait.
    let prompt = tokio::select! {
        prompt = read_prompt(&args) => prompt?,
        signal = signals.recv() => return Err(format!("stopped by signal {signal}").into()),
    };
    let mut auth = match config::auth_path() {
        Some(path) => AuthConfig::load(&path)?,
        None => AuthConfig::default(),
    };
    if let Some(path) = config::oauth_path() {
        auth = auth.with_oauth(Arc::new(OAuthStore::load(path)?));
    }
    let client = auth.client()?;
    let oauth = auth.oauth_logins();
    drop(auth);
    let agents = mh_core::find_agents_files(&cwd, config::agents_path().as_deref());
    let mut skills = find_skills();
    let commands = config::commands_dir()
        .map(|dir| mh_core::find_commands(&dir))
        .unwrap_or_default();
    skills
        .warnings
        .extend(clash_warnings(&commands.commands, &skills.skills));
    let system = mh_core::system_prompt(&cwd, &agents, &skills.skills);
    let Opened {
        model,
        thinking,
        history,
        mut session,
    } = open_session(&args, &cwd, &defaults)?;

    let agent = Agent::with_client(client, &model)
        .with_oauth(oauth)
        .with_thinking(thinking)
        .with_system(system)
        .with_history(history)
        .with_tool_context(tool_context(&args))
        .with_skills(skills.skills);
    let mut agent = with_options(agent, &args)?;

    for warning in skills.warnings.iter().chain(&commands.warnings) {
        eprintln!("warning: {}", printable(warning));
    }
    let text = mh_core::expand_command(&commands.commands, &prompt).unwrap_or(prompt);
    let mut prompts = Prompts {
        session: session.as_mut(),
        signals,
        // The answer to a schema is printed alone, once it matches.
        output: if schema.is_some() {
            |_| {}
        } else {
            print_event
        },
    };
    match &schema {
        Some(schema) => {
            let value = structured_answer(&mut agent, &mut prompts, &text, schema).await?;
            outln!("{value}");
        }
        None => {
            prompts.run(&mut agent, &text).await?;
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// The prompt: the arguments, then what standard input holds unless it is
/// a terminal.
async fn read_prompt(args: &Args) -> Result<String, Error> {
    let mut text = args.prompt.join(" ");
    if !io::stdin().is_terminal() {
        // Bounded: more could not fit in a request anyway.
        let mut input = String::new();
        tokio::io::stdin()
            .take(MAX_STDIN_BYTES + 1)
            .read_to_string(&mut input)
            .await?;
        if input.len() as u64 > MAX_STDIN_BYTES {
            return Err(format!(
                "standard input is larger than {} MiB",
                MAX_STDIN_BYTES >> 20
            )
            .into());
        }
        if !text.is_empty() && !input.is_empty() {
            text.push_str("\n\n");
        }
        text.push_str(&input);
    }
    if text.trim().is_empty() {
        return Err("no prompt: give one as arguments or on standard input".into());
    }
    Ok(text)
}

/// The schema `--output-schema` names.
fn read_schema(path: &Path) -> Result<OutputSchema, Error> {
    let error = |err: &dyn std::fmt::Display| format!("{}: {err}", path.display());
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_SCHEMA_BYTES + 1).read_to_string(&mut text))
        .map_err(|err| error(&err))?;
    if text.len() as u64 > MAX_SCHEMA_BYTES {
        return Err(error(&format_args!("larger than {} KiB", MAX_SCHEMA_BYTES >> 10)).into());
    }
    let schema = serde_json::from_str(&text).map_err(|err| error(&err))?;
    Ok(OutputSchema::new(schema).map_err(|err| error(&err))?)
}

/// The skills of the user, with a warning when newer bundled ones came.
fn find_skills() -> Skills {
    let Some(dir) = config::skills_dir() else {
        return Skills::default();
    };
    let mut skills = mh_core::find_skills(&dir);
    let outdated = mh_core::outdated_skills(&dir);
    if !outdated.is_empty() {
        skills.warnings.push(format!(
            "newer versions of the skills {} come with mh: run mh --install-skills",
            outdated.join(", ")
        ));
    }
    skills
}

/// Warnings about the skills a custom command of the same name hides.
fn clash_warnings(commands: &[Command], skills: &[Skill]) -> Vec<String> {
    skills
        .iter()
        .filter(|skill| commands.iter().any(|command| command.name == skill.name))
        .map(|Skill { name, .. }| {
            format!("/{name} runs the custom command {name}, not the skill {name}")
        })
        .collect()
}

/// The session a run starts with.
struct Opened {
    model: String,
    thinking: Thinking,
    history: Vec<ChatMessage>,
    session: Option<Session>,
}

/// Open the session `args` ask for in `cwd`: the last one, the one named,
/// or a new one using `defaults` for what `args` do not name.
fn open_session(args: &Args, cwd: &Path, defaults: &Defaults) -> Result<Opened, Error> {
    let store = (!args.no_session)
        .then(config::sessions_dir)
        .flatten()
        .map(|root| SessionStore::new(root, cwd));
    if args.continue_session {
        let store = store.ok_or("cannot continue session: HOME is not set")?;
        let Some(data) = store.latest()? else {
            return Err(format!("no session to continue for {}", cwd.display()).into());
        };
        return open_loaded_session(store, data, args, defaults);
    }
    if let Some(query) = &args.resume_session {
        let store = store.ok_or("cannot resume session: HOME is not set")?;
        let data = store.load(query)?;
        return open_loaded_session(store, data, args, defaults);
    }
    let model = (args.model.as_deref())
        .or(defaults.model.as_deref())
        .unwrap_or(config::DEFAULT_MODEL)
        .to_owned();
    let thinking = args.thinking.or(defaults.thinking).unwrap_or_default();
    Ok(Opened {
        session: store.map(|store| {
            let writer = store.create(&model).with_thinking(thinking);
            Session::new(store, writer, TokenUsage::default(), 0)
        }),
        model,
        thinking,
        history: Vec::new(),
    })
}

fn open_loaded_session(
    store: SessionStore,
    data: SessionData,
    args: &Args,
    defaults: &Defaults,
) -> Result<Opened, Error> {
    let model = args.model.as_deref().unwrap_or(&data.meta.model);
    // Sessions saved before it was recorded use the default.
    let thinking = (args.thinking)
        .or(data.meta.thinking)
        .or(defaults.thinking)
        .unwrap_or_default();
    let writer = store.open(&data);
    let mut session = Session::new(store, writer, data.usage, data.context);
    session.resume(&data, model, thinking, args.fork)?;
    Ok(Opened {
        model: model.to_owned(),
        thinking,
        session: Some(session),
        history: data.messages,
    })
}

/// How the tools run: commands get only the environment variables
/// [`command_env`] keeps, and the files holding their whole output go
/// with this process.
fn tool_context(args: &Args) -> ToolContext {
    let mut tools = ToolContext::default();
    tools.bash.env = Some(command_env(std::env::vars_os(), &args.pass_env));
    tools.bash.output_files = Some(OutputFiles::default());
    tools
}

/// The permission of each tool: what the config file says, then what the
/// options say. In each, `deny` wins over `ask`, which wins over `allow`.
fn permissions(args: &Args) -> Result<Permissions, Error> {
    let config = &args.config_permissions;
    let rules = [
        (&config.allow, Permission::Allow),
        (&config.ask, Permission::Ask),
        (&config.deny, Permission::Deny),
        (&args.allow_tool, Permission::Allow),
        (&args.ask_tool, Permission::Ask),
        (&args.deny_tool, Permission::Deny),
    ];
    let mut permissions = Permissions::default();
    for (tools, permission) in rules {
        for tool in tools {
            permissions.set(tool, permission)?;
        }
    }
    Ok(permissions)
}

/// `agent` with what `args` turn on: the size to compact at, the web
/// tools, and the permissions of the tools.
fn with_options(mut agent: Agent, args: &Args) -> Result<Agent, Error> {
    agent = agent.with_permissions(permissions(args)?);
    if let Some(tokens) = args.auto_compact_tokens {
        agent = agent.with_auto_compact(Some(tokens));
    }
    let searcher = match &args.searxng_url {
        Some(url) => Searcher::new(Engine::Searxng, url)?,
        None => Searcher::duckduckgo()?,
    };
    Ok(agent
        .with_web_fetch(WebClient::new(&args.web_host)?)
        .with_web_search(searcher))
}

/// What the prompts of a run share.
struct Prompts<'a> {
    session: Option<&'a mut Session>,
    signals: Signals,
    output: fn(Event<'_>),
}

impl Prompts<'_> {
    /// Run a prompt, passing its events to the output, and save it; a
    /// signal stops it, which is an error. Returns the last text of the
    /// model.
    async fn run(&mut self, agent: &mut Agent, text: &str) -> Result<String, Error> {
        let output = self.output;
        let mut saver = PromptSaver::new(self.session.as_deref_mut(), agent.history());
        let mut stats = PromptStats::default();
        let prompt = agent.prompt(text, |event| {
            saver.on_event(&event);
            // The summary of a compaction is not an answer to print.
            let summary =
                stats.compacting() && matches!(event, Event::TextDelta(_) | Event::Text(_));
            stats.on_event(&event);
            if !summary {
                output(event);
            }
        });
        let res = tokio::select! {
            res = prompt => res,
            signal = self.signals.recv() => Err(format!("stopped by signal {signal}").into()),
        };
        if let Err(err) = saver.finish(agent.history(), stats.usage, stats.context) {
            eprintln!("warning: could not save session: {err}");
        }
        res.map(|_| stats.text)
    }
}

/// Run the prompt `text` for an answer matching `schema`, asking once
/// more when it does not; return the value it holds.
async fn structured_answer(
    agent: &mut Agent,
    prompts: &mut Prompts<'_>,
    text: &str,
    schema: &OutputSchema,
) -> Result<serde_json::Value, Error> {
    let text = format!("{text}\n\n{}", schema.instruction());
    let answer = prompts.run(agent, &text).await?;
    let error = match schema.parse(&answer) {
        Ok(value) => return Ok(value),
        Err(error) => error,
    };
    let answer = prompts
        .run(agent, &OutputSchema::retry_instruction(&error))
        .await?;
    Ok(schema.parse(&answer)?)
}

fn print_event(event: Event<'_>) {
    match event {
        Event::TextDelta(text) => {
            out!("{}", printable(text));
            // Show the text as it comes, not line by line.
            let _ = io::stdout().flush();
        }
        // Already printed piece by piece: end its line.
        Event::Text(_) => outln!(),
        Event::Messages(_)
        | Event::Steered(_)
        | Event::TurnStart
        | Event::ReasoningDelta(_)
        | Event::ToolOutput(_)
        | Event::TurnEnd(_)
        | Event::TaskUsage(_) => {}
        Event::Truncated => eprintln!("{TRUNCATED_NOTICE}"),
        Event::ToolCall(call) => outln!(
            "→ {} {}",
            printable(&call.fn_name),
            printable(&summary(&call.fn_arguments.to_string()))
        ),
        Event::ToolResult(resp, _) => outln!("← {}", printable(&summary(&resp.content))),
        Event::Retry {
            attempt,
            delay,
            reason,
        } => {
            // End any line the failed attempt left half printed.
            outln!();
            eprintln!("{}", printable(&retry_notice(attempt, delay, reason)));
        }
        Event::Compacting { context_tokens } => {
            eprintln!("[auto-compacting ({context_tokens} tokens)…]");
        }
        Event::Compacted { before, .. } => {
            eprintln!("[compacted {before} messages]");
        }
        Event::CompactFailed(err) => {
            eprintln!("[auto-compact failed: {}]", printable(err));
        }
        Event::Pruned(count) => eprintln!("{}", pruned_notice(count)),
    }
}
