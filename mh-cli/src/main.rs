// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! `mh`: runs one prompt, with standard input appended, and exits.

use std::process::ExitCode;

use clap::Parser;

/// A small coding agent for the terminal.
#[derive(Parser)]
#[command(version)]
struct Args {
    /// Prompt to run
    prompt: Vec<String>,
}

fn main() -> ExitCode {
    let _args = Args::parse();
    eprintln!("mh: the agent is not there yet");
    ExitCode::FAILURE
}
