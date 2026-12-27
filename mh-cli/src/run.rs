// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! What `mh` does from its command line: it runs one prompt, with standard
//! input appended, then exits; with neither, in a terminal, it hands the
//! agent to the terminal UI.
//!
//! ```sh
//! mh "fix the typo in README.md"
//! git diff | mh "review this"
//! mh --sandbox                     # the tools change only this project
//! mh --login anthropic             # use a Claude Pro/Max subscription
//! ```
//!
//! genai picks the provider from the model name and reads the matching API
//! key, e.g. `DEEPSEEK_API_KEY`. Settings may also come from a config file
//! (see `config.rs`). The tools run in this process, as the user, or in a
//! sandbox (see `worker.rs`); their commands get none of its API keys.

use crate::config::{self, Config, GenericConfig};
use crate::worker::{ToolWorker, executor, sandbox_notice};

use std::collections::HashMap;
use std::io::{self, IsTerminal, Read, Write};
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::Arc;

use crate::{
    PromptSaver, PromptStats, Session, Signals, TRUNCATED_NOTICE, out, outln, printable,
    protect_self, pruned_notice, retry_notice, summary,
};
use clap::Parser;
use genai::adapter::AdapterKind;
use genai::chat::ChatMessage;
use mh_core::oauth::{OAuthProvider, OAuthStore};
use mh_core::tools::{Diff, Engine, Searcher, WebClient};
use mh_core::{
    Agent, AuthConfig, Command, CredentialSource, Error, Event, Installed, OutputSchema,
    SessionData, SessionStore, Skill, Skills, Thinking, TokenUsage,
};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::runtime::Runtime;

/// Largest standard input added to the prompt.
const MAX_STDIN_BYTES: u64 = 4 << 20;

/// Largest file `--output-schema` reads.
const MAX_SCHEMA_BYTES: u64 = 256 << 10;

/// A small coding agent for the terminal: chats in a terminal UI, or runs
/// one prompt, with standard input appended, then exits.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Model to use; its name picks the provider [default: deepseek-chat]
    #[arg(long)]
    model: Option<String>,

    /// Thinking effort: default, off, low, medium, high, xhigh, max
    #[arg(long, value_name = "LEVEL")]
    thinking: Option<Thinking>,

    /// Continue the latest session in this folder
    #[arg(
        short = 'c',
        long = "continue",
        group = "previous",
        conflicts_with = "no_session"
    )]
    continue_session: bool,

    /// Resume the session ID, or pick one in the terminal UI
    #[arg(
        short = 'r',
        long = "resume",
        value_name = "ID",
        num_args = 0..=1,
        default_missing_value = "",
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

    /// Config file [default: ~/.mh/config.toml]
    #[arg(long, env = config::ENV, value_name = "PATH")]
    config: Option<PathBuf>,

    /// Run the tools in a sandbox: they change only the project, offline
    #[arg(long)]
    sandbox: bool,

    /// Log in to a subscription (anthropic), then exit
    #[arg(long, value_name = "PROVIDER", conflicts_with_all = ["logout", "prompt"])]
    login: Option<OAuthProvider>,

    /// Log out of a subscription, then exit
    #[arg(long, value_name = "PROVIDER", conflicts_with = "prompt")]
    logout: Option<OAuthProvider>,

    /// Install or update the bundled skills, then exit
    #[arg(long, conflicts_with_all = ["login", "logout", "prompt"])]
    install_skills: bool,

    /// Answer with JSON matching this JSON Schema
    #[arg(long, value_name = "FILE")]
    output_schema: Option<PathBuf>,

    /// Run the tools of the `mh` that started this one
    #[arg(long, hide = true)]
    tool_worker: Option<ToolWorker>,

    /// Prompt to run; standard input is appended
    prompt: Vec<String>,
}

/// What the terminal UI does with a run: it gets the agent on its
/// session, and the signals that stop it.
pub trait Interactive: AsyncFnOnce(Setup, Signals) -> Result<ExitCode, Error> {}

impl<F: AsyncFnOnce(Setup, Signals) -> Result<ExitCode, Error>> Interactive for F {}

/// Run `mh` from its command line, handing the agent to `tui` when there
/// is no prompt to run alone.
pub fn main(tui: impl Interactive) -> ExitCode {
    let args = Args::parse();
    if let Some(worker) = &args.tool_worker {
        return worker.main();
    }
    match launch(args, tui) {
        Ok(code) => code,
        Err(err) => {
            report(&err);
            ExitCode::FAILURE
        }
    }
}

/// Tell what stopped `mh`, unless the terminal is gone: `eprintln!` would
/// panic.
fn report(err: &Error) {
    let _ = writeln!(io::stderr(), "error: {}", printable(&err.to_string()));
}

fn launch(args: Args, tui: impl Interactive) -> Result<ExitCode, Error> {
    // Before any key or token is read.
    protect_self()?;
    if args.install_skills {
        return install_skills();
    }
    let runtime = Runtime::new()?;
    if let Some(provider) = args.login {
        runtime.block_on(login(provider))?;
    } else if let Some(provider) = args.logout {
        runtime.block_on(logout(provider))?;
    } else {
        let config = load_config(&args)?;
        return run_until_signal(runtime, args, config, tui);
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
    let login = store.start_login(provider)?;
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
    let token = login.finish(&input).await?;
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

/// The config file `--config` names, else the default one when `HOME` is
/// set.
fn load_config(args: &Args) -> Result<Config, Error> {
    match (&args.config, config::default_path()) {
        (Some(path), _) => config::load(path, true),
        (None, Some(path)) => config::load(&path, false),
        (None, None) => Ok(Config::default()),
    }
}

/// [`run`] on `runtime`, leaving with `128 + signal` when a signal stopped it.
fn run_until_signal(
    runtime: Runtime,
    args: Args,
    config: Config,
    tui: impl Interactive,
) -> Result<ExitCode, Error> {
    let signals = {
        let _runtime = runtime.enter();
        Signals::listen()?
    };
    let res = runtime.block_on(run(args, config, signals.clone(), tui));
    let Some(signal) = signals.received() else {
        return res;
    };
    if let Err(err) = res {
        report(&err);
    }
    // A read of standard input left waiting would never end.
    runtime.shutdown_background();
    Ok(ExitCode::from(128 + signal as u8))
}

/// What a run starts with.
pub struct Setup {
    /// The agent, on the history of the session.
    pub agent: Agent,
    /// Where the prompts are saved, unless `--no-session`.
    pub session: Option<Session>,
    /// The changes the `edit` calls of the history made, by call id.
    pub diffs: HashMap<String, Diff>,
    /// The custom commands of the user.
    pub commands: Vec<Command>,
    /// What the user should know before the first prompt.
    pub warnings: Vec<String>,
    /// The providers whose models the user may pick.
    pub adapters: Vec<AdapterKind>,
    /// Whether the user picks the session to resume.
    pub pick_session: bool,
    /// The provider of the model and where its credentials come from,
    /// when the model names a provider.
    pub credential: Option<(AdapterKind, CredentialSource)>,
    /// The `AGENTS.md` files in the system prompt.
    pub agents: Vec<PathBuf>,
    /// Whether to ring the bell when a long prompt ends or asks.
    pub notify: bool,
    /// The colors of the terminal UI.
    pub theme: config::Theme,
    /// Whether the tools run in the sandbox.
    pub sandbox: bool,
}

async fn run(
    args: Args,
    config: Config,
    mut signals: Signals,
    tui: impl Interactive,
) -> Result<ExitCode, Error> {
    let cwd = std::env::current_dir()?;
    // `--resume` without an ID picks the session in the terminal UI.
    let pick = args.resume_session.as_deref() == Some("");
    if pick && args.fork {
        return Err("--fork needs the ID of the session to copy".into());
    }
    if interactive(&args) {
        return tui(setup(&args, &config, &cwd, true)?, signals).await;
    }
    if pick {
        return Err("--resume needs the ID of the session with a prompt".into());
    }
    let schema = args.output_schema.as_deref().map(read_schema).transpose()?;
    // Standard input may never end: a signal stops the wait.
    let prompt = tokio::select! {
        prompt = read_prompt(&args) => prompt?,
        signal = signals.recv() => return Err(format!("stopped by signal {signal}").into()),
    };
    let Setup {
        mut agent,
        mut session,
        commands,
        warnings,
        ..
    } = setup(&args, &config, &cwd, false)?;
    for warning in &warnings {
        eprintln!("warning: {}", printable(warning));
    }
    let text = mh_core::expand_command(&commands, &prompt).unwrap_or(prompt);
    let mut prompts = Prompts {
        session: session.as_mut(),
        signals,
        // The answer to a schema is printed alone, once it matches.
        output: if schema.is_some() {
            print_notices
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

/// Whether the run is for the terminal UI: no prompt, and a terminal on
/// both ends.
fn interactive(args: &Args) -> bool {
    args.prompt.is_empty() && io::stdin().is_terminal() && io::stdout().is_terminal()
}

/// The agent `args` and `config` ask for in `cwd`, on its session. When
/// `interactive`, `mh` outlives a prompt, so its commands may go on in the
/// background.
fn setup(args: &Args, config: &Config, cwd: &Path, interactive: bool) -> Result<Setup, Error> {
    let mut auth = match config::auth_path() {
        Some(path) => AuthConfig::load(&path)?,
        None => AuthConfig::default(),
    };
    if let Some(path) = config::oauth_path() {
        auth = auth.with_oauth(Arc::new(OAuthStore::load(path)?));
    }
    let client = auth.client()?;
    let oauth = auth.oauth_logins();
    let adapters = auth.configured_adapters();
    let agents = mh_core::find_agents_files(cwd, config::agents_path().as_deref());
    let mut skills = find_skills();
    let commands = config::commands_dir()
        .map(|dir| mh_core::find_commands(&dir))
        .unwrap_or_default();
    skills
        .warnings
        .extend(clash_warnings(&commands.commands, &skills.skills));
    let mut system = mh_core::system_prompt(cwd, &agents, &skills.skills);
    let sandbox = args.sandbox || config.sandbox.enabled;
    if sandbox {
        system.push_str(&sandbox_notice(&config.sandbox));
    }
    let Opened {
        model,
        thinking,
        history,
        diffs,
        session,
    } = open_session(args, cwd, &config.generic)?;
    let credential = AdapterKind::from_model(&model)
        .ok()
        .map(|kind| (kind, auth.credential_source(kind)));
    drop(auth);

    let mut agent = Agent::with_client(client, &model)
        .with_oauth(oauth)
        .with_thinking(thinking)
        .with_system(system)
        .with_history(history)
        .with_executor(executor(config, sandbox, interactive)?)
        .with_skills(skills.skills);
    if interactive {
        agent = agent.with_background_commands();
    }
    let mut warnings = skills.warnings;
    warnings.extend(commands.warnings);
    Ok(Setup {
        agent: with_settings(agent, config)?,
        session,
        diffs,
        commands: commands.commands,
        warnings,
        adapters,
        pick_session: args.resume_session.as_deref() == Some(""),
        credential,
        agents,
        notify: config.generic.notify,
        theme: config.generic.theme.unwrap_or_default(),
        sandbox,
    })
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
    diffs: HashMap<String, Diff>,
    session: Option<Session>,
}

/// Open the session `args` ask for in `cwd`: the last one, the one named,
/// or a new one using `MH_MODEL` and `defaults` for what `args` do not
/// name. A resumed session keeps its own model and thinking effort unless
/// `args` name others.
fn open_session(args: &Args, cwd: &Path, defaults: &GenericConfig) -> Result<Opened, Error> {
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
    if let Some(query) = args
        .resume_session
        .as_deref()
        .filter(|query| !query.is_empty())
    {
        let store = store.ok_or("cannot resume session: HOME is not set")?;
        let data = store.load(query)?;
        return open_loaded_session(store, data, args, defaults);
    }
    let env_model = std::env::var(config::MODEL_ENV).ok();
    let model = (args.model.clone())
        .or(env_model.filter(|model| !model.is_empty()))
        .or_else(|| defaults.model.clone())
        .unwrap_or_else(|| config::DEFAULT_MODEL.to_owned());
    let thinking = args.thinking.or(defaults.thinking).unwrap_or_default();
    Ok(Opened {
        session: store.map(|store| {
            let writer = store.create(&model).with_thinking(thinking);
            Session::new(store, writer, TokenUsage::default(), 0)
        }),
        model,
        thinking,
        history: Vec::new(),
        diffs: HashMap::new(),
    })
}

fn open_loaded_session(
    store: SessionStore,
    data: SessionData,
    args: &Args,
    defaults: &GenericConfig,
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
        diffs: data.diffs,
    })
}

/// `agent` with what `config` sets: the permissions of the tools, the
/// size to compact at, and the web tools.
fn with_settings(mut agent: Agent, config: &Config) -> Result<Agent, Error> {
    let generic = &config.generic;
    agent = agent.with_permissions(config.permissions.permissions()?);
    if let Some(tokens) = generic.auto_compact_tokens {
        agent = agent.with_auto_compact(Some(tokens));
    }
    let searcher = match &generic.searxng_url {
        Some(url) => Searcher::new(Engine::Searxng, url)?,
        None => Searcher::duckduckgo()?,
    };
    Ok(agent
        .with_web_fetch(WebClient::new(&generic.web_hosts)?)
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

/// Prints the answer and the tool calls on stdout as they come, and the
/// notices on stderr.
fn print_event(event: Event<'_>) {
    match event {
        Event::TextDelta(text) => {
            out!("{}", printable(text));
            // Show the text as it comes, not line by line.
            let _ = io::stdout().flush();
        }
        // Already printed piece by piece: end its line.
        Event::Text(_) => outln!(),
        Event::ToolCall(call) => outln!(
            "→ {} {}",
            printable(&call.fn_name),
            printable(&summary(&call.fn_arguments.to_string()))
        ),
        Event::ToolResult(resp, _) => outln!("← {}", printable(&summary(&resp.content))),
        Event::Retry { .. } => {
            // End any line the failed attempt left half printed.
            outln!();
            print_notices(event);
        }
        event => print_notices(event),
    }
}

/// Prints the notices on stderr, and nothing else.
fn print_notices(event: Event<'_>) {
    match event {
        Event::Truncated => eprintln!("{TRUNCATED_NOTICE}"),
        Event::Retry {
            attempt,
            delay,
            reason,
        } => eprintln!("{}", printable(&retry_notice(attempt, delay, reason))),
        Event::Compacting { context_tokens } => {
            eprintln!("[auto-compacting ({context_tokens} tokens)…]");
        }
        Event::Compacted { before, .. } => eprintln!("[compacted {before} messages]"),
        Event::CompactFailed(err) => eprintln!("[auto-compact failed: {}]", printable(err)),
        Event::Pruned(count) => eprintln!("{}", pruned_notice(count)),
        _ => {}
    }
}
