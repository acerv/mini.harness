// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! What the `mh` front end is made of: saving sessions, adding up what a
//! prompt did, stopping on a signal, and keeping API keys away from
//! commands.
//!
//! Only Linux is supported.

#[cfg(not(target_os = "linux"))]
compile_error!("mh-cli only supports Linux");

mod protect;
mod session;
mod signals;
mod stats;
mod text;

pub use protect::{command_env, protect_self};
pub use session::{PromptSaver, Session};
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
