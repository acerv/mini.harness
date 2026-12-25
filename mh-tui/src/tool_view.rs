// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! What a tool call works on, and what its result shows, from their JSON.

use mh_cli::printable;
use mh_core::ToolDetails;
use mh_core::tools::{
    ASK_TOOL, BASH_TOOL, Diff, DiffLine, EDIT_TOOL, FETCH_TOOL, FIND_TOOL, GREP_TOOL, LS_TOOL,
    READ_TOOL, SEARCH_TOOL, SKILL_TOOL, TASK_TOOL, TODO_TOOL, WRITE_TOOL,
};
use serde_json::Value;

use crate::model::{Output, Status};
use crate::text::expand_tabs;

/// What a call of `name` with the arguments `args` works on.
pub fn detail(name: &str, args: &Value) -> String {
    let text = |key| args[key].as_str().filter(|s| !s.is_empty());
    let offset = args["offset"].as_u64();
    let detail = match name {
        READ_TOOL => text("path").map(|path| match offset {
            Some(offset) => format!("{path}:{offset}"),
            None => path.to_owned(),
        }),
        GREP_TOOL | FIND_TOOL => text("pattern").map(|pattern| match text("path") {
            Some(path) => format!("{pattern} {path}"),
            None => pattern.to_owned(),
        }),
        LS_TOOL => Some(text("path").unwrap_or(".").to_owned()),
        FETCH_TOOL => text("url").map(|url| match offset {
            Some(offset) => format!("{url} @{offset}"),
            None => url.to_owned(),
        }),
        WRITE_TOOL | EDIT_TOOL => text("path").map(str::to_owned),
        BASH_TOOL => text("command").map(str::to_owned),
        ASK_TOOL => text("question").map(str::to_owned),
        SEARCH_TOOL => text("query").map(str::to_owned),
        SKILL_TOOL => text("name").map(str::to_owned),
        TASK_TOOL => text("prompt").map(str::to_owned),
        TODO_TOOL => args["todos"].as_array().map(|todos| match todos.len() {
            1 => "1 item".to_owned(),
            n => format!("{n} items"),
        }),
        _ => None,
    };
    let detail = detail.unwrap_or_else(|| match args {
        Value::Object(map) if map.is_empty() => String::new(),
        _ => args.to_string(),
    });
    // One line: the rest shows once the call is expanded.
    printable(detail.lines().next().unwrap_or_default()).into_owned()
}

/// How a call ended and what it shows, from the `content` its tool
/// returned and the `details` for the UI.
pub fn result(content: &str, details: Option<&ToolDetails>) -> (Status, Vec<Output>) {
    let parsed: Option<Value> = serde_json::from_str(content).ok();
    let status = match &parsed {
        Some(v) if failed(v) => Status::Failed,
        _ => Status::Done,
    };
    if let Some(ToolDetails::Edit(diff)) = details {
        return (status, diff_lines(diff));
    }
    let text = parsed
        .as_ref()
        .and_then(output_text)
        .unwrap_or_else(|| content.to_owned());
    let mut lines = text_lines(&text);
    if let Some(v) = &parsed {
        lines.extend(notes(v).into_iter().map(Output::Text));
    }
    (status, lines)
}

/// `text` a line each, safe to print.
pub fn text_lines(text: &str) -> Vec<Output> {
    printable(text)
        .lines()
        .map(|line| Output::Text(expand_tabs(line).into_owned()))
        .collect()
}

/// Whether the result `v` of a tool says it failed.
fn failed(v: &Value) -> bool {
    v["error"].is_string()
        || v["exit_code"].as_i64().is_some_and(|code| code != 0)
        || v["timed_out"].as_bool() == Some(true)
}

/// The text a tool result carries: its error, output or content, its
/// entries or paths one per line, the process of a command started in the
/// background, or else the whole result as indented JSON.
fn output_text(v: &Value) -> Option<String> {
    if let Some(pid) = v["pid"].as_u64() {
        return Some(format!("running in the background, process group {pid}"));
    }
    if let Some(text) = ["error", "output", "content", "answer"]
        .iter()
        .find_map(|k| v[k].as_str())
    {
        return Some(text.to_owned());
    }
    if let Some(items) = ["entries", "paths"].iter().find_map(|k| v[k].as_array()) {
        let items: Vec<&str> = items.iter().filter_map(Value::as_str).collect();
        return Some(items.join("\n"));
    }
    serde_json::to_string_pretty(v).ok()
}

/// How a `bash` call ended, when not plainly.
fn notes(v: &Value) -> Vec<String> {
    let mut notes = Vec::new();
    if let Some(code) = v["exit_code"].as_i64().filter(|&c| c != 0) {
        notes.push(format!("exit {code}"));
    }
    if v["timed_out"].as_bool() == Some(true) {
        notes.push("timed out".to_owned());
    }
    if let Some(path) = v["output_file"].as_str() {
        notes.push(format!("full output: {path}"));
    }
    notes
}

/// The lines of `diff`, each with its number: the old one for removed
/// lines, the new one otherwise.
pub fn diff_lines(diff: &Diff) -> Vec<Output> {
    let mut out = Vec::new();
    for hunk in &diff.hunks {
        let (mut old, mut new) = (hunk.old_start, hunk.new_start);
        for line in &hunk.lines {
            let (number, sign, text) = match line {
                DiffLine::Context(text) => {
                    old += 1;
                    new += 1;
                    (new - 1, ' ', text)
                }
                DiffLine::Removed(text) => {
                    old += 1;
                    (old - 1, '-', text)
                }
                DiffLine::Added(text) => {
                    new += 1;
                    (new - 1, '+', text)
                }
            };
            let text = expand_tabs(&printable(text)).into_owned();
            out.push(Output::Diff(number, sign, text));
        }
    }
    if diff.truncated {
        out.push(Output::Text("… diff truncated".to_owned()));
    }
    out
}
