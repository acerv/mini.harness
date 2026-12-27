// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

#![allow(dead_code)] // No test binary uses all of it.

use std::ffi::OsStr;
use std::path::Path;
use std::time::{Duration, Instant};

use genai::chat::ToolCall;

pub fn p(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

pub fn call(id: &str, name: &str, args: serde_json::Value) -> ToolCall {
    ToolCall {
        call_id: id.into(),
        fn_name: name.into(),
        fn_arguments: args,
        thought_signatures: None,
    }
}

/// Set `$HOME` to `home`, or unset it.
///
/// Call it from one test per binary only: the other tests read the
/// environment through std alone, which locks it.
pub fn set_home(home: Option<&OsStr>) {
    // SAFETY: no other thread changes the environment, nor reads it but
    // through std (see above).
    unsafe {
        match home {
            Some(home) => std::env::set_var("HOME", home),
            None => std::env::remove_var("HOME"),
        }
    }
}

/// Wait up to 5 seconds for `done`.
pub async fn eventually(mut done: impl FnMut() -> bool) -> bool {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > Duration::from_secs(5) {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    true
}

pub fn group_alive(pid: u32) -> bool {
    std::process::Command::new("kill")
        .args(["-0", "--", &format!("-{pid}")])
        .stderr(std::process::Stdio::null())
        .status()
        .unwrap()
        .success()
}
