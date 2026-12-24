// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The terminal UI of `mh`.

use std::process::ExitCode;

use mh_cli::{Setup, Signals};
use mh_core::Error;

/// Talk with the agent of `setup` until the user leaves or a signal
/// comes.
pub async fn run(_setup: Setup, _signals: Signals) -> Result<ExitCode, Error> {
    Err("no prompt: give one as arguments or on standard input".into())
}
