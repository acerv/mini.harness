// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of what tool calls and their results show.

use mh_core::ToolDetails;
use mh_core::tools::{Diff, DiffHunk, DiffLine};
use mh_tui::model::{Output, Status};
use mh_tui::tool_view::{detail, result};
use serde_json::json;

fn text(lines: &[&str]) -> Vec<Output> {
    lines
        .iter()
        .map(|l| Output::Text((*l).to_owned()))
        .collect()
}

#[test]
fn details_name_what_a_call_works_on() {
    assert_eq!(
        detail("read", &json!({ "path": "a.rs", "offset": 40 })),
        "a.rs:40"
    );
    assert_eq!(
        detail("grep", &json!({ "pattern": "fn", "path": "src" })),
        "fn src"
    );
    assert_eq!(detail("ls", &json!({})), ".");
    assert_eq!(
        detail("bash", &json!({ "command": "make\nmake install" })),
        "make\nmake install"
    );
    assert_eq!(detail("todo", &json!({})), "");
    assert_eq!(detail("todo", &json!({ "todos": [{}, {}] })), "2 items");
    assert_eq!(detail("other", &json!({ "x": 1 })), r#"{"x":1}"#);
}

#[test]
fn a_command_that_fails_tells_how() {
    let content = json!({ "output": "boom", "exit_code": 2, "output_file": "/tmp/o" });
    let (status, lines) = result(&content.to_string(), None);
    assert_eq!(status, Status::Failed);
    assert_eq!(lines, text(&["boom", "exit 2", "full output: /tmp/o"]));
}

#[test]
fn a_command_in_the_background_tells_its_process() {
    let content = json!({ "pid": 42, "output_file": "/tmp/job.log" });
    let (status, lines) = result(&content.to_string(), None);
    assert_eq!(status, Status::Done);
    let shown = [
        "running in the background, process group 42",
        "full output: /tmp/job.log",
    ];
    assert_eq!(lines, text(&shown));
}

#[test]
fn lists_show_one_entry_a_line() {
    let content = json!({ "entries": ["a/", "b.rs"] });
    let (status, lines) = result(&content.to_string(), None);
    assert_eq!(status, Status::Done);
    assert_eq!(lines, text(&["a/", "b.rs"]));
}

#[test]
fn text_that_is_not_json_shows_as_it_is() {
    let (status, lines) = result("plain\tanswer", None);
    assert_eq!(status, Status::Done);
    assert_eq!(lines, text(&["plain   answer"]));
}

#[test]
fn an_edit_shows_its_diff_numbered() {
    let diff = Diff {
        hunks: vec![DiffHunk {
            old_start: 10,
            old_lines: 2,
            new_start: 10,
            new_lines: 2,
            lines: vec![
                DiffLine::Context("keep".to_owned()),
                DiffLine::Removed("old".to_owned()),
                DiffLine::Added("new".to_owned()),
            ],
        }],
        first_changed_line: Some(11),
        truncated: true,
    };
    let (_, lines) = result(r#"{"replaced":1}"#, Some(&ToolDetails::Edit(diff)));
    assert_eq!(
        lines,
        [
            Output::Diff(10, ' ', "keep".to_owned()),
            Output::Diff(11, '-', "old".to_owned()),
            Output::Diff(11, '+', "new".to_owned()),
            Output::Text("… diff truncated".to_owned()),
        ]
    );
}
