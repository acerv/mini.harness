// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tools of the mini.harness coding agent.
//!
//! Each tool is a type holding the input of one call, run in the current
//! process. Only Linux is supported.

#[cfg(not(target_os = "linux"))]
compile_error!("mh-tools only supports Linux");
