// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Config file, `~/.mh/config.toml` by default:
//!
//! ```toml
//! [generic]
//! # Default model when `--model` / `MH_MODEL` is not set.
//! model = "deepseek-chat"
//! # Default thinking effort: "default", "off", "low", "medium", "high",
//! # "xhigh", or "max".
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
//!
//! [permissions]
//! # Tools that run without asking: all of them, unless listed below.
//! allow = ["read", "ls", "find", "grep"]
//! # Tools whose calls wait for you to approve them; not offered when
//! # there is no terminal UI to ask in.
//! ask = ["bash", "write", "edit"]
//! # Tools the model does not get.
//! deny = ["web_search"]
//! ```
//!
//! Lists add up with the matching command-line options.

use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};

use mh_core::{Error, Thinking};
use serde::{Deserialize, Serialize};

/// Environment variable naming the config file, like `--config`.
pub const ENV: &str = "MH_CONFIG";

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
        }
    }
}

/// The `[generic]` section.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct GenericConfig {
    /// Default model when `--model` / `MH_MODEL` is not set.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Default thinking effort (`default`, `off`, `low` ... `max`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thinking: Option<Thinking>,
    /// Prompt-token threshold that triggers auto-compaction (`0` disables it).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub auto_compact_tokens: Option<u64>,
    /// SearXNG instance for web searches, like `--searxng-url`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub searxng_url: Option<String>,
    /// Only hosts `web_fetch` reaches, like `--web-host`.
    pub web_hosts: Vec<String>,
    /// Also passed to commands, like `--pass-env`.
    pub pass_env: Vec<String>,
}

/// The `[permissions]` section: tools by name. A tool in several lists
/// gets the strictest, and the matching command-line options replace what
/// is here tool by tool.
#[derive(Debug, Default, Deserialize, Serialize)]
#[serde(default, deny_unknown_fields)]
pub struct PermissionsConfig {
    /// Run without asking, like `--allow-tool`.
    pub allow: Vec<String>,
    /// Wait for an approval, like `--ask-tool`.
    pub ask: Vec<String>,
    /// Not offered, like `--deny-tool`.
    pub deny: Vec<String>,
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

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
}
