// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the conversation built from what the agent reports.

use std::collections::HashMap;
use std::time::Duration;

use genai::chat::{ChatMessage, ToolCall, ToolResponse};
use mh_core::tools::{Diff, DiffHunk, DiffLine};
use mh_tui::model::{Conversation, Output, Status, Step};
use mh_tui::update::Update;
use serde_json::{Value, json};

fn call(id: &str, name: &str, args: Value) -> Update {
    Update::ToolCall {
        id: id.to_owned(),
        name: name.to_owned(),
        args,
    }
}

fn result(id: &str, content: Value) -> Update {
    Update::ToolResult {
        id: id.to_owned(),
        content: content.to_string(),
        details: None,
    }
}

fn steps(c: &Conversation) -> &[Step] {
    &c.turns.last().unwrap().steps
}

fn started() -> Conversation {
    let mut c = Conversation::default();
    c.start("do it");
    c
}

#[test]
fn text_pieces_join_and_the_whole_text_wins() {
    let mut c = started();
    c.apply(Update::TextDelta("Hel".to_owned()));
    c.apply(Update::TextDelta("lo".to_owned()));
    assert!(matches!(&steps(&c)[0], Step::Text(t) if t == "Hello"));
    c.apply(Update::Text("Hello!".to_owned()));
    assert!(matches!(steps(&c), [Step::Text(t)] if t == "Hello!"));
    c.apply(Update::TextDelta("Next".to_owned()));
    assert_eq!(steps(&c).len(), 2);
}

#[test]
fn a_thought_ends_when_the_text_starts() {
    let mut c = started();
    c.apply(Update::ReasoningDelta("hmm".to_owned()));
    c.apply(Update::ReasoningDelta(" yes".to_owned()));
    assert!(matches!(&steps(&c)[0], Step::Thought { text, elapsed: None } if text == "hmm yes"));
    c.apply(Update::TextDelta("Hi".to_owned()));
    assert!(matches!(
        &steps(&c)[0],
        Step::Thought {
            elapsed: Some(_),
            ..
        }
    ));
}

#[test]
fn results_find_their_call_by_id() {
    let mut c = started();
    c.apply(call("a", "bash", json!({ "command": "true" })));
    c.apply(call("b", "bash", json!({ "command": "false" })));
    c.apply(result("b", json!({ "output": "", "exit_code": 1 })));
    let [Step::Tool(a), Step::Tool(b)] = steps(&c) else {
        panic!("two calls");
    };
    assert_eq!(a.status, Status::Running);
    assert_eq!(b.status, Status::Failed);
    assert_eq!(b.output, [Output::Text("exit 1".to_owned())]);
    assert_eq!(b.detail, "false");
}

#[test]
fn calls_that_look_around_make_a_group() {
    let mut c = started();
    c.apply(call("a", "read", json!({ "path": "a.rs" })));
    c.apply(call("b", "grep", json!({ "pattern": "fn", "path": "src" })));
    c.apply(call("c", "bash", json!({ "command": "ls" })));
    let [Step::Group(tools), Step::Tool(_)] = steps(&c) else {
        panic!("a group, then a call");
    };
    assert_eq!(tools.len(), 2);
    let label = steps(&c)[0].label();
    assert_eq!(
        label,
        ("read".to_owned(), "1 file, searched 1 pattern".to_owned())
    );
}

#[test]
fn a_failed_call_stays_alone() {
    let mut c = started();
    c.apply(call("a", "read", json!({ "path": "gone" })));
    c.apply(result("a", json!({ "error": "no such file" })));
    c.apply(call("b", "read", json!({ "path": "here" })));
    assert!(matches!(steps(&c), [Step::Tool(_), Step::Tool(_)]));
}

#[test]
fn live_output_keeps_lines_and_redraws_progress() {
    let mut c = started();
    c.apply(call("a", "bash", json!({ "command": "make" })));
    c.apply(Update::ToolOutput("one\ntw".to_owned()));
    c.apply(Update::ToolOutput("o\n10%\r50%".to_owned()));
    let Step::Tool(tool) = &steps(&c)[0] else {
        panic!("a call");
    };
    let lines = [
        Output::Text("one".to_owned()),
        Output::Text("two".to_owned()),
    ];
    assert_eq!(tool.output, lines);
    assert_eq!(tool.live(), Some("50%"));
}

#[test]
fn a_retry_drops_the_text_of_the_failed_attempt() {
    let mut c = started();
    c.apply(Update::TextDelta("half an ans".to_owned()));
    c.apply(Update::Retry {
        attempt: 1,
        delay: Duration::from_secs(2),
        reason: "rate limited".to_owned(),
    });
    assert!(matches!(steps(&c), [Step::Notice(_)]));
}

#[test]
fn the_summary_of_a_compaction_does_not_show() {
    let mut c = started();
    c.apply(Update::Compacting(90_000));
    c.apply(Update::TextDelta("summary".to_owned()));
    c.apply(Update::Compacted(12));
    c.apply(Update::TextDelta("answer".to_owned()));
    let texts: Vec<_> = steps(&c)
        .iter()
        .filter_map(|s| match s {
            Step::Text(t) => Some(t.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(texts, ["answer"]);
}

#[test]
fn a_queued_message_starts_a_turn() {
    let mut c = started();
    c.apply(Update::Steered("also this".to_owned()));
    assert_eq!(c.turns.len(), 2);
    assert_eq!(c.turns[1].prompt, "also this");
}

#[test]
fn a_stop_interrupts_what_runs() {
    let mut c = started();
    c.apply(call("a", "bash", json!({ "command": "sleep 9" })));
    c.interrupt();
    assert_eq!(steps(&c)[0].status(), Status::Interrupted);
}

#[test]
fn text_from_the_model_cannot_drive_the_terminal() {
    let mut c = started();
    c.apply(Update::Text("bad\x1b]52;c;AAAA\x07 text".to_owned()));
    assert!(matches!(&steps(&c)[0], Step::Text(t) if !t.contains('\x1b')));
}

#[test]
fn notices_before_a_turn_go_first() {
    let mut c = Conversation::default();
    c.notice("warning: x");
    assert_eq!(c.intro, ["warning: x"]);
    assert!(c.turns.is_empty());
}

#[test]
fn a_saved_conversation_shows_again() {
    let call = ToolCall {
        call_id: "e".to_owned(),
        fn_name: "edit".to_owned(),
        fn_arguments: json!({ "path": "a.rs" }),
        thought_signatures: None,
    };
    let lost = ToolCall {
        call_id: "x".to_owned(),
        fn_name: "bash".to_owned(),
        fn_arguments: json!({ "command": "sleep 9" }),
        thought_signatures: None,
    };
    let messages = vec![
        ChatMessage::user("fix a.rs"),
        ChatMessage::assistant("Looking."),
        ChatMessage::from(vec![call, lost]),
        ChatMessage::from(ToolResponse::new("e", r#"{"replaced":1}"#)),
    ];
    let diff = Diff {
        hunks: vec![DiffHunk {
            old_start: 3,
            old_lines: 1,
            new_start: 3,
            new_lines: 1,
            lines: vec![
                DiffLine::Removed("old".to_owned()),
                DiffLine::Added("new".to_owned()),
            ],
        }],
        first_changed_line: Some(3),
        truncated: false,
    };
    let mut c = Conversation::default();
    c.restore(&messages, &HashMap::from([("e".to_owned(), diff)]));
    assert_eq!(c.turns.len(), 1);
    assert_eq!(c.turns[0].prompt, "fix a.rs");
    let [Step::Text(_), Step::Tool(edit), Step::Tool(lost)] = steps(&c) else {
        panic!("text and two calls: {:?}", steps(&c));
    };
    assert_eq!(
        edit.output,
        [
            Output::Diff(3, '-', "old".to_owned()),
            Output::Diff(3, '+', "new".to_owned())
        ]
    );
    assert_eq!(lost.status, Status::Interrupted);
}
