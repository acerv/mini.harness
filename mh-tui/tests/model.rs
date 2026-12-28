// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the conversation built from what the agent reports.

use std::collections::HashMap;
use std::time::Duration;

use genai::chat::{ChatMessage, ContentPart, MessageContent, ToolCall, ToolResponse};
use mh_core::ToolDetails;
use mh_core::tools::{Diff, DiffHunk, DiffLine, Todo};
use mh_tui::model::{Conversation, Output, Status, Step, Tool};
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

fn thought(text: &str) -> Update {
    Update::Reasoning(text.to_owned())
}

/// The thoughts of the last turn, with the items before them.
fn thoughts(c: &Conversation) -> Vec<(usize, &str)> {
    let turn = c.turns.last().unwrap();
    turn.thoughts
        .iter()
        .map(|t| (t.at, t.text.as_str()))
        .collect()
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
fn the_model_thinks_until_something_else_comes() {
    let mut c = started();
    for end in [
        Update::TextDelta("Hi".to_owned()),
        call("a", "bash", json!({})),
        Update::TurnEnd(None),
    ] {
        c.apply(thought("hm"));
        assert!(c.thinking);
        c.apply(end);
        assert!(!c.thinking);
    }
    c.apply(thought("hm"));
    c.interrupt();
    assert!(!c.thinking);
}

#[test]
fn a_thought_does_not_split_the_text() {
    let mut c = started();
    c.apply(Update::TextDelta("Hel".to_owned()));
    c.apply(thought("hm"));
    c.apply(Update::TextDelta("lo".to_owned()));
    c.apply(Update::Text("Hello".to_owned()));
    assert!(matches!(steps(&c), [Step::Text(t)] if t == "Hello"));
}

#[test]
fn reads_group_when_thoughts_were_between_them() {
    let mut c = started();
    for id in ["a", "b"] {
        c.apply(thought("hm"));
        c.apply(Update::TurnEnd(None));
        c.apply(call(id, "read", json!({})));
        c.apply(result(id, json!({})));
    }
    assert!(matches!(steps(&c), [Step::Group(reads)] if reads.len() == 2));
    // They stay before the call they led to.
    assert_eq!(thoughts(&c), [(0, "hm"), (1, "hm")]);
}

#[test]
fn thoughts_join_until_something_else_comes() {
    let mut c = started();
    c.apply(thought("Let me "));
    c.apply(thought("see\x1b[2J"));
    c.apply(Update::Text("Hi".to_owned()));
    c.apply(thought("Done?"));
    assert_eq!(thoughts(&c), [(0, "Let me see[2J"), (1, "Done?")]);
}

#[test]
fn thoughts_of_a_failed_attempt_go() {
    let mut c = started();
    c.apply(thought("kept"));
    c.apply(call("a", "bash", json!({})));
    c.apply(result("a", json!({})));
    c.apply(thought("lost"));
    c.apply(Update::TextDelta("Hel".to_owned()));
    c.apply(thought("lost too"));
    c.apply(Update::Retry {
        attempt: 1,
        delay: Duration::from_secs(1),
        reason: "overloaded".to_owned(),
    });
    assert_eq!(thoughts(&c), [(0, "kept")]);
}

#[test]
fn thoughts_on_a_summary_do_not_show() {
    let mut c = started();
    c.apply(Update::Compacting(1000));
    c.apply(thought("what matters"));
    assert!(!c.thinking);
    assert_eq!(thoughts(&c), []);
}

#[test]
fn saved_thoughts_show_again() {
    let reasoning = |text: &str| ContentPart::ReasoningContent(text.to_owned());
    let parts = vec![
        reasoning("one"),
        reasoning("two"),
        ContentPart::Text("Hi".to_owned()),
    ];
    let mut c = Conversation::default();
    let messages = [
        ChatMessage::user("hello"),
        ChatMessage::assistant(MessageContent::from_parts(parts)),
    ];
    c.restore(&messages, &HashMap::new(), None);
    assert_eq!(thoughts(&c), [(0, "one"), (0, "two")]);
    assert!(!c.thinking);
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
fn live_output_caps_tab_expansion() {
    let mut c = started();
    c.apply(call("a", "bash", json!({ "command": "make" })));
    c.apply(Update::ToolOutput("\t".repeat(10_000)));
    let Step::Tool(tool) = &steps(&c)[0] else {
        panic!("a call");
    };
    let live = tool.live().expect("live output");
    assert_eq!(live.len(), 1024);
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
    c.restore(&messages, &HashMap::from([("e".to_owned(), diff)]), None);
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

fn task_call(task: &str, id: &str, name: &str) -> Update {
    Update::TaskCall {
        task: task.to_owned(),
        id: id.to_owned(),
        name: name.to_owned(),
        args: json!({ "path": "a.rs" }),
    }
}

fn task_result(task: &str, id: &str, content: Value) -> Update {
    Update::TaskResult {
        task: task.to_owned(),
        id: id.to_owned(),
        content: content.to_string(),
    }
}

#[test]
fn the_calls_of_a_subagent_go_under_its_task() {
    let mut c = started();
    c.apply(call("t1", "task", json!({ "prompt": "look" })));
    c.apply(call("t2", "task", json!({ "prompt": "look more" })));
    c.apply(task_call("t2", "r1", "read"));
    c.apply(task_call("t1", "r1", "read"));
    c.apply(task_result("t1", "r1", json!({ "content": "x" })));
    // A subagent may use an id again, once its call ended.
    c.apply(task_call("t1", "r1", "ls"));
    c.apply(task_result("t1", "r1", json!({ "error": "no" })));
    let [Step::Tool(t1), Step::Tool(t2)] = steps(&c) else {
        panic!("two tasks: {:?}", steps(&c));
    };
    let calls = |t: &Tool| -> Vec<(String, Status)> {
        t.calls.iter().map(|c| (c.name.clone(), c.status)).collect()
    };
    let owned = |name: &str| name.to_owned();
    assert_eq!(
        calls(t1),
        [(owned("read"), Status::Done), (owned("ls"), Status::Failed)]
    );
    assert_eq!(calls(t2), [(owned("read"), Status::Running)]);
    assert_eq!(t1.status, Status::Running);

    // A stop interrupts the calls of the subagents too.
    c.interrupt();
    let Step::Tool(t2) = &steps(&c)[1] else {
        panic!("a task");
    };
    assert_eq!(t2.status, Status::Interrupted);
    assert_eq!(t2.calls[0].status, Status::Interrupted);
}

#[test]
fn the_plan_is_the_one_of_the_last_todo_that_went_through() {
    let todo = |items: Value| json!({ "todos": items });
    let item = |text: &str, status: &str| json!({ "content": text, "status": status });
    let mut c = started();
    c.apply(call("p1", "todo", todo(json!([item("a", "in_progress")]))));
    let plan: Vec<Todo> = serde_json::from_value(json!([item("a", "in_progress")])).unwrap();
    c.apply(Update::ToolResult {
        id: "p1".to_owned(),
        content: r#"{"count":1}"#.to_owned(),
        details: Some(ToolDetails::Todo(plan.clone())),
    });
    assert_eq!(c.plan, plan);
    // One refused leaves it.
    c.apply(call("p2", "todo", todo(json!([]))));
    c.apply(result("p2", json!({ "error": "bad" })));
    assert_eq!(c.plan, plan);

    // Shown again, the plan comes from the arguments of the call.
    let todo_call = |id: &str, items| ToolCall {
        call_id: id.to_owned(),
        fn_name: "todo".to_owned(),
        fn_arguments: todo(items),
        thought_signatures: None,
    };
    let messages = vec![
        ChatMessage::user("plan it"),
        ChatMessage::from(vec![todo_call("p1", json!([item("a", "pending")]))]),
        ChatMessage::from(ToolResponse::new("p1", r#"{"count":1}"#)),
        ChatMessage::from(vec![todo_call("p2", json!([item("b", "pending")]))]),
        ChatMessage::from(ToolResponse::new("p2", r#"{"error":"bad"}"#)),
    ];
    let mut c = Conversation::default();
    c.restore(&messages, &HashMap::new(), None);
    assert_eq!(c.plan.len(), 1);
    assert_eq!(c.plan[0].content, "a");
}

#[test]
fn a_fork_starts_at_the_first_turn_after_the_copy() {
    let messages = vec![
        ChatMessage::user("first"),
        ChatMessage::assistant("one"),
        ChatMessage::user("second"),
        ChatMessage::assistant("two"),
    ];
    let restored = |at| {
        let mut c = Conversation::default();
        c.restore(&messages, &HashMap::new(), Some(("old-id", at)));
        c.fork.map(|f| (f.turn, f.from))
    };
    assert_eq!(restored(2), Some((1, "old-id".to_owned())));
    assert_eq!(restored(4), Some((2, "old-id".to_owned())));

    let mut c = started();
    c.fork("old-id");
    assert_eq!(c.fork.map(|f| f.turn), Some(1));
}
