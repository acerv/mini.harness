// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Keeping API keys away from the commands the model runs.

use std::ffi::OsString;
use std::io;

use rustix::process::{DumpableBehavior, set_dumpable_behavior};

/// Passed to commands: what programs need to find themselves, the user, the
/// language and the terminal.
const COMMAND_ENV: &[&str] = &["PATH", "HOME", "USER", "LOGNAME", "SHELL", "LANG", "TERM"];

/// Variables of `vars` that commands may see: the [`COMMAND_ENV`] ones,
/// `LC_*` and the names in `pass`. Anything else, such as API keys, is
/// dropped.
pub fn command_env<I>(vars: I, pass: &[String]) -> Vec<(OsString, OsString)>
where
    I: IntoIterator<Item = (OsString, OsString)>,
{
    vars.into_iter()
        .filter(|(name, _)| {
            name.to_str().is_some_and(|name| {
                COMMAND_ENV.contains(&name)
                    || name.starts_with("LC_")
                    || pass.iter().any(|p| p == name)
            })
        })
        .collect()
}

/// Keep other processes of the same user, such as the commands the model
/// runs, from reading the memory and environment of the calling process,
/// where API keys live, or from tracing it.
///
/// Children inherit this until `exec`.
pub fn protect_self() -> io::Result<()> {
    set_dumpable_behavior(DumpableBehavior::NotDumpable).map_err(io::Error::from)
}
