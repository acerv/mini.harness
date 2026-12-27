// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tools of the mini.harness coding agent.
//!
//! Each tool is a type holding the input of one call. Its `definition()`
//! describes the tool to the model (a `genai` tool). [`execute`] runs a
//! call in the current process, as [`ToolContext`] says; calls may run at
//! the same time.
//!
//! Only Linux is supported.

#[cfg(not(target_os = "linux"))]
compile_error!("mh-tools only supports Linux");

mod bash;
mod client;
mod diff;
mod dispatch;
mod edit;
mod error;
mod executor;
mod find;
mod grep;
mod ls;
mod path;
mod protocol;
mod read;
mod seen;
mod todo;
mod walk;
mod worker;
mod write;

use std::sync::{Mutex, MutexGuard, PoisonError};

pub use bash::{
    BASH_TOOL, BashContext, BashOutput, BashTool, DEFAULT_BASH_TIMEOUT, JobOutput, Jobs,
    MAX_BASH_LINES, MAX_BASH_LOG_BYTES, MAX_BASH_OUTPUT, OutputFiles, PreExec,
};
pub use client::{WorkerClient, WorkerConfig};
pub use diff::{
    DIFF_CONTEXT_LINES, Diff, DiffHunk, DiffLine, MAX_DIFF_BYTES, count_lines, diff_lines,
};
pub use dispatch::{
    ToolContext, ToolDetails, definitions, dispatch_raw, execute, execute_streaming, is_read_only,
    run, run_with,
};
pub use edit::{EDIT_TOOL, Edit, EditOutput, EditTool, MAX_EDIT_BYTES};
pub use error::{ToolError, error_json};
pub use executor::Executor;
pub use find::{DEFAULT_FIND_LIMIT, FIND_TOOL, FindOutput, FindTool, MAX_FIND_BYTES};
pub use grep::{
    DEFAULT_GREP_LIMIT, GREP_TOOL, GrepOutput, GrepTool, MAX_GREP_BYTES, MAX_GREP_LINE_CHARS,
};
pub use ls::{DEFAULT_LS_LIMIT, LS_TOOL, LsOutput, LsTool, MAX_LS_BYTES};
pub use protocol::{MAX_FRAME_BYTES, Request, Response};
pub use read::{
    DEFAULT_READ_LIMIT, Image, MAX_IMAGE_BYTES, MAX_READ_BYTES, READ_TOOL, ReadOutput, ReadTool,
};
pub use seen::{MAX_SEEN_FILES, SeenFiles};
pub use todo::{
    MAX_TODO_ITEM_BYTES, MAX_TODO_ITEMS, TODO_TOOL, Todo, TodoOutput, TodoStatus, TodoTool,
};
pub use worker::run_worker;
pub use write::{WRITE_TOOL, WriteOutput, WriteTool};

/// Lock `mutex` even after a thread panicked holding it: what the mutexes
/// here guard, lists and maps, stays usable.
pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}
