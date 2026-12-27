// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Where the tools run: in this process or, for the sandbox, in a
//! second `mh` that confines itself to the project before it runs any.
//!
//! The first one stays out of the sandbox, as it needs the network for the
//! model, the API keys and `~/.mh`.

use crate::config::{self, Config, SandboxConfig};
use crate::{command_env, protect_self};

use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;
use std::str::FromStr;

use mh_core::Error;
use mh_core::tools::{Executor, OutputFiles, ToolContext, WorkerConfig, run_worker};
use mh_sandbox::Sandbox;
use serde::{Deserialize, Serialize};
use tokio::runtime::Runtime;

/// The running `mh`, even when its file was replaced since.
const THIS_PROGRAM: &str = "/proc/self/exe";

/// What runs the tools: this process or, when `sandbox`, a worker in the
/// sandbox, never this process instead when that fails. Commands get only
/// the environment variables [`command_env`] keeps, plus `pass_env`, and go
/// on in the background when `background`.
pub fn executor(config: &Config, sandbox: bool, background: bool) -> Result<Executor, Error> {
    let env = command_env(std::env::vars_os(), &config.generic.pass_env);
    if !sandbox {
        return Ok(Executor::Local(tool_context(Some(env), background)));
    }
    let worker = serde_json::to_string(&ToolWorker {
        background,
        sandbox: config.sandbox.clone(),
    })?;
    let command = vec![THIS_PROGRAM.into(), "--tool-worker".into(), worker.into()];
    Executor::worker(WorkerConfig { command, env }).map_err(|err| format!("sandbox: {err}").into())
}

/// What the model should know of the sandbox, for its system prompt.
pub fn sandbox_notice(config: &SandboxConfig) -> String {
    let network = if config.network {
        ""
    } else {
        " Commands have no network."
    };
    format!(
        "\n\n## Sandbox\n\n\
         The file tools and `bash` run in a sandbox. They can change the project, but \
         not `.git/hooks` nor `.git/config`. The home and `/tmp` are temporary, and \
         hold only what the user allowed.{network} When the sandbox prevents a task, \
         do not work around it: tell the user what is missing."
    )
}

/// How the tools run in this process: commands get `env`, or its own
/// environment, go on in the background when `background`, and the files
/// holding their whole output go with this process.
fn tool_context(env: Option<Vec<(OsString, OsString)>>, background: bool) -> ToolContext {
    let mut tools = ToolContext::default();
    tools.bash.background = background;
    tools.bash.env = env;
    tools.bash.output_files = Some(OutputFiles::default());
    tools
}

/// The process running the tools in the sandbox, for the `mh` that started
/// it in [`executor`]. Its option holds this as JSON.
#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ToolWorker {
    /// Whether commands may go on in the background.
    background: bool,
    sandbox: SandboxConfig,
}

impl FromStr for ToolWorker {
    type Err = serde_json::Error;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        serde_json::from_str(text)
    }
}

impl ToolWorker {
    /// Run the tools until standard input ends. An error is printed as it
    /// is, for the other `mh` to report.
    pub fn main(&self) -> ExitCode {
        match self.run() {
            Ok(()) => ExitCode::SUCCESS,
            Err(err) => {
                eprintln!("{err}");
                ExitCode::FAILURE
            }
        }
    }

    fn run(&self) -> Result<(), Error> {
        // First: it takes a process that is dumpable and has one thread.
        self.enter_sandbox()?;
        // Commands must not answer in its place.
        protect_self()?;
        // They get its whole environment, as the other `mh` chose it.
        let context = tool_context(None, self.background);
        let worker = run_worker(tokio::io::stdin(), tokio::io::stdout(), context);
        Ok(Runtime::new()?.block_on(worker)?)
    }

    fn enter_sandbox(&self) -> Result<(), Error> {
        let SandboxConfig {
            enabled: _,
            read,
            write,
            network,
        } = &self.sandbox;
        let mut sandbox = Sandbox::new(".")?.network(*network);
        for folder in [sandbox.project()]
            .into_iter()
            .chain(read.iter().chain(write).map(AsRef::as_ref))
        {
            refuse_keys(folder)?;
        }
        // Skills refer to files of their own.
        for path in config::skills_dir().iter().chain(read) {
            sandbox = sandbox.read(path);
        }
        for path in write {
            sandbox = sandbox.write(path);
        }
        Ok(sandbox.enter()?)
    }
}

/// Fail when `path` is or holds what the sandbox is to keep from the tools:
/// the logins and API keys of `mh`.
fn refuse_keys(path: &Path) -> Result<(), Error> {
    // A missing path is for the sandbox to skip or refuse.
    let Ok(resolved) = path.canonicalize() else {
        return Ok(());
    };
    let holds_keys = [config::mh_dir(), config::auth_path(), config::oauth_path()]
        .into_iter()
        .flatten()
        .filter_map(|keys| keys.canonicalize().ok())
        .any(|keys| keys.starts_with(&resolved));
    if holds_keys {
        return Err(format!("{} holds the API keys of mh", path.display()).into());
    }
    Ok(())
}
