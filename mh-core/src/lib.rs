// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Agent core of the mini.harness coding agent.
//!
//! An agent talks to a model and runs the tool calls it makes, with the
//! tools of [`mh_tools`].

pub use mh_tools as tools;
