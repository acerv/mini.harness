// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Config file, `~/.mh/config.toml` by default:
//!
//! ```toml
//! [generic]
//! # Model of a new session when neither `--model` nor `MH_MODEL` is set.
//! model = "deepseek-chat"
//! # Thinking effort when `--thinking` is not set: "default", "off",
//! # "low", "medium", "high", "xhigh", or "max".
//! thinking = "medium"
//! # Auto-compact context at this many prompt tokens (`0` disables it).
//! auto_compact_tokens = 100000
//! # Search the web with this SearXNG instance instead of DuckDuckGo.
//! searxng_url = "https://searx.example.org"
//! # Let web_fetch reach only these hosts and their subdomains, private
//! # addresses included; any public host when empty. Commands are not
//! # limited by it.
//! web_hosts = ["docs.rs", "github.com"]
//! # Also pass these environment variables to commands, which otherwise
//! # get only PATH, HOME, USER, LOGNAME, SHELL, LANG, TERM and LC_*.
//! pass_env = ["CC", "CFLAGS"]
//! # Ring the terminal bell when a prompt that ran for 10 seconds or more
//! # ends or asks a question.
//! notify = false
//! # Colors of the terminal UI: "dark" or "light".
//! theme = "dark"
//!
//! [permissions]
//! # Tools that run without asking, even when listed below; all of them
//! # run unless listed below. `*` names every tool.
//! allow = ["read", "ls", "find", "grep"]
//! # Tools whose calls wait for you to approve them; not offered when
//! # there is no terminal UI to ask in.
//! ask = ["bash", "write", "edit"]
//! # Tools the model does not get.
//! deny = ["web_search"]
//!
//! [sandbox]
//! # Always run the tools in the sandbox, as with `--sandbox`.
//! enabled = true
//! # In the sandbox, also let the tools read and run these paths, or
//! # change them. Without, they get the project and the system alone.
//! read = ["~/.gitconfig", "~/.rustup"]
//! write = ["~/.cache/ccache"]
//! # In the sandbox, let commands use the network.
//! network = false
//! ```
//!
//! Only the model, the thinking effort and the sandbox also have options,
//! as they change from one run to the next; for the rest, `--config`
//! picks another file.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use mh_core::{Error, Permissions, Thinking};
use serde::{Deserialize, Serialize};

/// Environment variable naming the config file, like `--config`.
pub const ENV: &str = "MH_CONFIG";

/// Environment variable naming the model of a new session, like `--model`.
pub const MODEL_ENV: &str = "MH_MODEL";

/// Model used when neither `--model`, `MH_MODEL` nor the config file
/// names one.
pub const DEFAULT_MODEL: &str = "deepseek-chat";

/// Settings read from the config file.
#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    #[serde(default)]
    pub generic: GenericConfig,
    #[serde(default)]
    pub permissions: PermissionsConfig,
    #[serde(default)]
    pub sandbox: SandboxConfig,
}

impl Default for Config {
    /// Settings written to a new config file.
    fn default() -> Self {
        Self {
            generic: GenericConfig {
                model: Some(DEFAULT_MODEL.to_owned()),
                ..GenericConfig::default()
            },
            permissions: PermissionsConfig::default(),
            sandbox: SandboxConfig::default(),
        }
    }
}

/// The `[generic]` section.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct GenericConfig {
    /// Model of a new session when neither `--model` nor `MH_MODEL` is set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Thinking effort when `--thinking` is not set (`default`, `off`,
    /// `low` ... `max`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<Thinking>,
    /// Prompt-token threshold that triggers auto-compaction (`0` disables it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_compact_tokens: Option<u64>,
    /// SearXNG instance for web searches, instead of DuckDuckGo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub searxng_url: Option<String>,
    /// Only hosts `web_fetch` reaches; any public host when empty.
    pub web_hosts: Vec<String>,
    /// Environment variables also passed to commands.
    pub pass_env: Vec<String>,
    /// Ring the bell when a long prompt ends or asks a question.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub notify: bool,
    /// Colors of the terminal UI.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub theme: Option<Theme>,
}

/// The colors of the terminal UI, for a dark or a light terminal.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Dark,
    Light,
}

/// The `[permissions]` section: tools by name, `*` for all of them. See
/// [`Permissions::from_lists`].
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PermissionsConfig {
    /// Run without asking.
    pub allow: Vec<String>,
    /// Wait for an approval.
    pub ask: Vec<String>,
    /// Not offered.
    pub deny: Vec<String>,
}

impl PermissionsConfig {
    /// The permission of each tool; an unknown tool is an error.
    pub fn permissions(&self) -> Result<Permissions, Error> {
        Ok(Permissions::from_lists(&self.allow, &self.ask, &self.deny)?)
    }
}

/// The `[sandbox]` section: whether the tools run in the sandbox, and what
/// it opens beside the project.
#[derive(Debug, Default, Clone, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct SandboxConfig {
    /// Always use the sandbox, as with `--sandbox`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub enabled: bool,
    /// Paths the tools read and run; the missing ones are skipped.
    pub read: Vec<PathBuf>,
    /// Paths the tools change too, which must exist.
    pub write: Vec<PathBuf>,
    /// Let commands use the network.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub network: bool,
}

/// State directory (`~/.mh`).
pub fn mh_dir() -> Option<PathBuf> {
    Some(home()?.join(".mh"))
}

/// Where the config file is looked for when not given:
/// `~/.mh/config.toml`.
pub fn default_path() -> Option<PathBuf> {
    Some(mh_dir()?.join("config.toml"))
}

/// Where provider credentials are looked for: `~/.mh/auth.toml`.
pub fn auth_path() -> Option<PathBuf> {
    Some(mh_dir()?.join("auth.toml"))
}

/// Where OAuth logins are saved: `~/.mh/oauth.toml`.
pub fn oauth_path() -> Option<PathBuf> {
    Some(mh_dir()?.join("oauth.toml"))
}

/// Where global agent instructions are looked for: `~/.mh/AGENTS.md`.
pub fn agents_path() -> Option<PathBuf> {
    Some(mh_dir()?.join(mh_core::AGENTS_FILE))
}

/// Where skills are looked for: `~/.mh/skills`.
pub fn skills_path() -> Option<PathBuf> {
    Some(mh_dir()?.join("skills"))
}

/// The folder of the skills, [`skills_path`], when it is one and not a
/// symlink, which could lead elsewhere.
pub fn skills_dir() -> Option<PathBuf> {
    let dir = skills_path()?;
    std::fs::symlink_metadata(&dir)
        .is_ok_and(|meta| meta.is_dir())
        .then_some(dir)
}

/// Where custom commands are looked for: `~/.mh/commands`.
pub fn commands_dir() -> Option<PathBuf> {
    Some(mh_dir()?.join("commands"))
}

/// Where the prompts sent are kept: `~/.mh/history`.
pub fn history_path() -> Option<PathBuf> {
    Some(mh_dir()?.join("history"))
}

/// Where conversation sessions are stored: `~/.mh/sessions`.
pub fn sessions_dir() -> Option<PathBuf> {
    Some(mh_dir()?.join("sessions"))
}

/// Read the config file at `path`, creating it with the default template
/// first if `!required` and it does not exist yet.
pub fn load(path: &Path, required: bool) -> Result<Config, Error> {
    let error = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound && !required => {
            init_default(path).map_err(|e| error(&e))?;
            std::fs::read_to_string(path).map_err(|e| error(&e))?
        }
        Err(e) => return Err(error(&e).into()),
    };
    let mut config: Config = toml::from_str(&text).map_err(|e| error(&e))?;
    if let Some(model) = &mut config.generic.model {
        let trimmed = model.trim();
        if trimmed.is_empty() {
            return Err(error(&"model: must not be empty").into());
        }
        if trimmed.len() != model.len() {
            *model = trimmed.to_owned();
        }
    }
    let SandboxConfig { read, write, .. } = &mut config.sandbox;
    for path in read.iter_mut().chain(write) {
        *path = absolute(path).map_err(|e| error(&e))?;
    }
    // Now, so that the error names the file.
    config.permissions.permissions().map_err(|e| error(&e))?;
    Ok(config)
}

/// Create `path` and its parent folders with [`Config::default`] if it does
/// not exist yet.
fn init_default(path: &Path) -> Result<(), Error> {
    if let Some(parent) = path.parent() {
        mh_core::private_file::create_dir(parent)?;
    }
    let text = toml::to_string(&Config::default())?;
    match std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)
    {
        Ok(mut file) => file.write_all(text.as_bytes())?,
        Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
        Err(e) => return Err(e.into()),
    }
    Ok(())
}

/// `path` with its leading `~` replaced by the home; a relative one would
/// change with the working folder.
fn absolute(path: &Path) -> Result<PathBuf, String> {
    let path = match path.strip_prefix("~") {
        Ok(rest) => home().ok_or("HOME is not set")?.join(rest),
        Err(_) => path.to_owned(),
    };
    if !path.is_absolute() {
        return Err(format!("{}: must start with / or ~/", path.display()));
    }
    Ok(path)
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}
