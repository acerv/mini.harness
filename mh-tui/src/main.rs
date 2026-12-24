// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! `mh`, a small coding agent for the terminal.

use std::process::ExitCode;

fn main() -> ExitCode {
    mh_cli::main(mh_tui::run)
}
