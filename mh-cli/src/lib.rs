// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! What the `mh` front end is made of: its command line and config file,
//! running one prompt, saving sessions, adding up what a prompt did,
//! stopping on a signal, and keeping API keys away from commands. The
//! `mh` binary and the terminal UI are in `mh-tui`.
//!
//! Only Linux is supported.

#[cfg(not(target_os = "linux"))]
compile_error!("mh-cli only supports Linux");

pub mod config;
mod protect;
mod run;
mod session;
mod signals;
mod stats;
mod text;
mod worker;

pub use protect::{command_env, protect_self};
pub use run::{Interactive, Setup, main};
pub use session::{PromptSaver, Session, short_id};
pub use signals::Signals;
pub use stats::PromptStats;
pub use text::{TRUNCATED_NOTICE, printable, pruned_notice, retry_notice, summary};

/// `print!` that goes on when nobody reads the standard output any more,
/// as in `mh ... | head`: the panic of `print!` would skip what ends a
/// prompt, saving its session included.
#[macro_export]
macro_rules! out {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = write!(std::io::stdout(), $($arg)*);
    }};
}

/// `println!` that goes on like [`out!`].
#[macro_export]
macro_rules! outln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stdout(), $($arg)*);
    }};
}

/// `eprintln!` that goes on like [`out!`].
#[macro_export]
macro_rules! errln {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let _ = writeln!(std::io::stderr(), $($arg)*);
    }};
}
