// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the rows of the transcript and of the tree.

use std::collections::HashSet;

use mh_core::tools::Todo;
use mh_tui::app::scrollbar;
use mh_tui::markdown::Cache;
use mh_tui::model::{Block, Conversation, Node};
use mh_tui::transcript::{self, CROP_LINES, Row};
use mh_tui::tree;
use mh_tui::update::Update;
use serde_json::json;
use unicode_width::UnicodeWidthStr;

const WIDTH: u16 = 60;

/// A conversation whose first turn holds `steps`, each a call of `name`
/// with the result `content`.
fn with_calls(calls: &[(&str, serde_json::Value)]) -> Conversation {
    let mut c = Conversation::default();
    c.start("do it");
    for (i, (name, content)) in calls.iter().enumerate() {
        let id = i.to_string();
        c.apply(Update::ToolCall {
            id: id.clone(),
            name: (*name).to_owned(),
            args: json!({ "path": "src/lib.rs", "command": "make" }),
        });
        c.apply(Update::ToolResult {
            id,
            content: content.to_string(),
            details: None,
        });
    }
    c
}

/// The result of a command printing `n` lines.
fn lines(n: usize) -> serde_json::Value {
    let output: Vec<String> = (0..n).map(|i| format!("line {i}")).collect();
    json!({ "output": output.join("\n"), "exit_code": 0 })
}

fn block(step: usize, sub: Option<usize>) -> Block {
    Block { turn: 0, step, sub }
}

fn rows_of(rows: &[Row], block: Block) -> Vec<String> {
    rows.iter()
        .filter(|r| r.block == Some(block))
        .map(Row::text)
        .collect()
}

fn rows(c: &Conversation, expanded: &HashSet<Block>) -> Vec<Row> {
    transcript::rows(c, expanded, false, &mut Cache::default(), WIDTH, "*")
}

#[test]
fn long_results_are_cropped() {
    let c = with_calls(&[("bash", lines(CROP_LINES + 5))]);
    let shown = rows_of(&rows(&c, &HashSet::new()), block(0, None));
    assert_eq!(shown.len(), 1 + CROP_LINES + 1);
    assert_eq!(shown[0], "✓ bash make");
    assert_eq!(shown[1], "  ⎿ line 0");
    assert_eq!(shown.last().unwrap(), "    … +5 lines");
}

#[test]
fn expanded_results_are_whole() {
    let c = with_calls(&[("bash", lines(CROP_LINES + 5))]);
    let expanded = HashSet::from([block(0, None)]);
    let shown = rows_of(&rows(&c, &expanded), block(0, None));
    assert_eq!(shown.len(), 1 + CROP_LINES + 5);
    assert!(!shown.iter().any(|row| row.contains('…')));
}

#[test]
fn short_results_are_whole_and_do_not_expand() {
    let c = with_calls(&[("bash", lines(CROP_LINES))]);
    let rows = rows(&c, &HashSet::new());
    let output = rows.iter().filter(|r| r.text().contains("line "));
    assert_eq!(output.count(), CROP_LINES);
    assert!(rows.iter().all(|r| r.block.is_none()));
}

#[test]
fn wrapped_output_stays_in_its_block() {
    let mut output = vec!["word ".repeat(30)];
    output.extend((0..CROP_LINES).map(|i| format!("line {i}")));
    let c = with_calls(&[("bash", json!({ "output": output.join("\n") }))]);
    let rows = rows(&c, &HashSet::new());
    let shown = rows_of(&rows, block(0, None));
    assert_eq!(shown.len(), 1 + 3 + (CROP_LINES - 1) + 1);
    assert!(shown[2].starts_with("    word"));
    assert!(rows.iter().all(|r| r.text().width() <= usize::from(WIDTH)));
}

#[test]
fn text_is_markdown_wrapped_under_its_list_marker() {
    let mut c = Conversation::default();
    c.start("explain");
    let item = "word ".repeat(20);
    c.apply(Update::Text(format!("**Done**:\n\n- {item}")));
    let rows: Vec<String> = rows(&c, &HashSet::new()).iter().map(Row::text).collect();
    assert!(rows.contains(&"Done:".to_owned()));
    let at = rows.iter().position(|r| r.starts_with("- word")).unwrap();
    assert!(rows[at + 1].starts_with("  word"));
    assert!(rows.iter().all(|r| r.width() <= usize::from(WIDTH)));
}

#[test]
fn groups_expand_into_their_calls() {
    let long: Vec<String> = (0..=CROP_LINES).map(|i| i.to_string()).collect();
    let c = with_calls(&[
        ("read", json!({ "content": "a\nb\nc" })),
        ("read", json!({ "content": long.join("\n") })),
    ]);
    let collapsed = rows(&c, &HashSet::new());
    assert_eq!(rows_of(&collapsed, block(0, None)), ["✓ read 2 files"]);

    let expanded = HashSet::from([block(0, None)]);
    let rows = rows(&c, &expanded);
    // A call that cannot expand belongs to its group.
    let group = rows_of(&rows, block(0, None));
    assert_eq!(group.len(), 1 + 1 + 3);
    assert_eq!(group[1], "  ✓ read src/lib.rs");
    assert_eq!(rows_of(&rows, block(0, Some(1))).len(), 1 + CROP_LINES + 1);
}

#[test]
fn thoughts_show_where_they_happened() {
    let mut c = Conversation::default();
    c.start("do it");
    for (id, thought) in [("a", "First a."), ("b", "Then\nb.")] {
        c.apply(Update::Reasoning(thought.to_owned()));
        c.apply(Update::ToolCall {
            id: id.to_owned(),
            name: "read".to_owned(),
            args: json!({ "path": id }),
        });
        c.apply(Update::ToolResult {
            id: id.to_owned(),
            content: json!({ "content": "x" }).to_string(),
            details: None,
        });
    }
    c.apply(Update::Reasoning("  \n".to_owned()));
    c.apply(Update::TurnEnd(None));
    c.apply(Update::Reasoning("All read.".to_owned()));

    let shown = |expanded, thoughts| -> Vec<String> {
        let cache = &mut Cache::default();
        let rows = transcript::rows(&c, &expanded, thoughts, cache, WIDTH, "*");
        let text = rows.iter().map(Row::text);
        text.filter(|t| !t.is_empty()).collect()
    };
    let group = "✓ read 2 files";
    assert_eq!(shown(HashSet::new(), false), [" do it", group]);
    assert_eq!(
        shown(HashSet::new(), true),
        [" do it", "First a.", "Then", "b.", group, "All read."]
    );
    assert_eq!(
        shown(HashSet::from([block(0, None)]), true),
        [
            " do it",
            "First a.",
            group,
            "  ✓ read a",
            "    ⎿ x",
            "  Then",
            "  b.",
            "  ✓ read b",
            "    ⎿ x",
            "All read.",
        ]
    );
}

#[test]
fn running_calls_show_their_last_lines() {
    let mut c = Conversation::default();
    c.start("do it");
    c.apply(Update::ToolCall {
        id: "a".to_owned(),
        name: "bash".to_owned(),
        args: json!({ "command": "make" }),
    });
    let output: String = (0..CROP_LINES + 3).map(|i| format!("out {i}\n")).collect();
    c.apply(Update::ToolOutput(output + "partial"));
    let rows = transcript::rows(
        &c,
        &HashSet::new(),
        false,
        &mut Cache::default(),
        WIDTH,
        "⠋",
    );
    let text: Vec<String> = rows.iter().map(Row::text).collect();
    assert!(text.contains(&"⠋ bash make".to_owned()));
    assert!(text.iter().any(|t| t.ends_with("partial")));
    assert!(!text.iter().any(|t| t.ends_with("out 3")));
    assert!(rows.iter().all(|r| r.block.is_none()));
}

#[test]
fn long_commands_show_whole_once_expanded() {
    let mut c = Conversation::default();
    c.start("do it");
    let long = "word ".repeat(20);
    let command = format!("cat <<E\n{long}\nE");
    for (id, command) in [("a", long.as_str()), ("b", &command)] {
        c.apply(Update::ToolCall {
            id: id.to_owned(),
            name: "bash".to_owned(),
            args: json!({ "command": command }),
        });
    }
    // Even while they run.
    let shown = |expanded, step| rows_of(&rows(&c, &expanded), block(step, None));
    let cropped = shown(HashSet::new(), 0);
    assert_eq!(cropped.len(), 1);
    assert!(cropped[0].starts_with("* bash word") && cropped[0].ends_with('…'));
    assert_eq!(shown(HashSet::new(), 1), ["* bash cat <<E …"]);

    let whole = shown(HashSet::from([block(0, None)]), 0);
    assert!(whole.iter().all(|r| r.width() <= usize::from(WIDTH)));
    assert_eq!(whole.concat().matches("word").count(), 20);
    let whole = shown(HashSet::from([block(1, None)]), 1);
    assert_eq!(whole[0], "* bash cat <<E");
    assert!(whole[1].starts_with("       word"));
    assert_eq!(whole.last().unwrap(), "       E");
}

#[test]
fn nodes_start_where_the_tree_goes() {
    let mut c = with_calls(&[("bash", lines(2))]);
    c.apply(Update::Text("hello".to_owned()));
    let rows = rows(&c, &HashSet::new());
    let start = |node| rows.iter().position(|r| r.node == Some(node)).unwrap();
    assert_eq!(
        rows[start(Node {
            turn: 0,
            step: None
        })]
        .text(),
        " do it"
    );
    let tool = start(Node {
        turn: 0,
        step: Some(0),
    });
    assert!(rows[tool].text().starts_with("✓ bash"));
}

#[test]
fn the_tree_lists_the_tool_calls() {
    let mut c = with_calls(&[("bash", lines(1)), ("bash", json!({ "error": "no" }))]);
    c.apply(Update::Text("hello".to_owned()));
    let rows = tree::rows(&c, &HashSet::new(), tree::WIDTH, "*");
    let text: Vec<String> = rows.iter().map(|r| r.line.to_string()).collect();
    assert_eq!(text.len(), 3);
    assert_eq!(text[0], "▾ 1 do it");
    assert!(text[1].starts_with("  ├ bash make") && text[1].ends_with('✓'));
    assert!(text[2].starts_with("  └ bash make") && text[2].ends_with('✗'));
    assert!(text.iter().all(|t| t.width() <= usize::from(tree::WIDTH)));
}

#[test]
fn folded_turns_hide_their_steps() {
    let c = with_calls(&[("bash", lines(1))]);
    let rows = tree::rows(&c, &HashSet::from([0]), tree::WIDTH, "*");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].line.to_string(), "▸ 1 do it");
}

/// A conversation whose first turn holds a task whose subagent made
/// `calls` calls of `read`, and a call of `bash` after it.
fn with_task(calls: usize) -> Conversation {
    let mut c = Conversation::default();
    c.start("do it");
    c.apply(Update::ToolCall {
        id: "t".to_owned(),
        name: "task".to_owned(),
        args: json!({ "prompt": "look around" }),
    });
    for i in 0..calls {
        let id = format!("r{i}");
        c.apply(Update::TaskCall {
            task: "t".to_owned(),
            id: id.clone(),
            name: "read".to_owned(),
            args: json!({ "path": format!("src/{i}.rs") }),
        });
        c.apply(Update::TaskResult {
            task: "t".to_owned(),
            id,
            content: json!({ "content": "x" }).to_string(),
        });
    }
    c.apply(Update::ToolResult {
        id: "t".to_owned(),
        content: json!({ "answer": "found it" }).to_string(),
        details: None,
    });
    c.apply(Update::ToolCall {
        id: "b".to_owned(),
        name: "bash".to_owned(),
        args: json!({ "command": "make" }),
    });
    c
}

#[test]
fn the_calls_of_a_subagent_show_under_its_task() {
    let c = with_task(2);
    let text: Vec<String> = rows(&c, &HashSet::new()).iter().map(Row::text).collect();
    let at = text.iter().position(|t| t == "✓ task look around").unwrap();
    assert_eq!(
        text[at + 1..at + 4],
        ["    ✓ read src/0.rs", "    ✓ read src/1.rs", "  ⎿ found it"]
    );
}

#[test]
fn the_last_calls_of_a_subagent_show_until_its_task_is_expanded() {
    let c = with_task(transcript::CROP_CALLS + 2);
    let shown = rows_of(&rows(&c, &HashSet::new()), block(0, None));
    assert_eq!(shown[1], "    … +2 calls");
    assert_eq!(shown[2], "    ✓ read src/2.rs");
    assert_eq!(shown.len(), 1 + 1 + transcript::CROP_CALLS + 1);
    let expanded = HashSet::from([block(0, None)]);
    let shown = rows_of(&rows(&c, &expanded), block(0, None));
    assert_eq!(shown.len(), 1 + transcript::CROP_CALLS + 2 + 1);
}

#[test]
fn the_tree_lists_the_calls_of_a_subagent_under_its_task() {
    let c = with_task(2);
    let rows = tree::rows(&c, &HashSet::new(), tree::WIDTH, "*");
    let text: Vec<String> = rows.iter().map(|r| r.line.to_string()).collect();
    assert!(text[1].starts_with("  ├ task look around"), "{text:?}");
    assert!(text[2].starts_with("  │ ├ read 0.rs") && text[2].ends_with('✓'));
    assert!(text[3].starts_with("  │ └ read 1.rs"));
    assert!(text[4].starts_with("  └ bash make") && text[4].ends_with('*'));
    // Its calls go where the task goes.
    let task = Some(Node {
        turn: 0,
        step: Some(0),
    });
    assert!(rows[1..4].iter().all(|r| r.node == task));
}

#[test]
fn the_tree_tells_where_a_fork_starts() {
    let mut c = with_calls(&[("bash", lines(1))]);
    c.fork("20261225-103000-abcd");
    let text = |c: &Conversation| -> Vec<String> {
        let rows = tree::rows(c, &HashSet::new(), tree::WIDTH, "*");
        assert!(rows.iter().filter(|r| r.node.is_none()).count() == 1);
        rows.iter().map(|r| r.line.to_string()).collect()
    };
    assert_eq!(text(&c).last().unwrap(), "⑂ fork of 20261225-103000");
    c.start("another way");
    let shown = text(&c);
    assert_eq!(shown[2..], ["⑂ fork of 20261225-103000", "▾ 2 another way"]);
}

#[test]
fn the_plan_shows_what_is_left_of_it() {
    let plan: Vec<Todo> = serde_json::from_value(json!([
        { "content": "one", "status": "completed" },
        { "content": "two", "status": "completed" },
        { "content": "three", "status": "in_progress" },
        { "content": "four", "status": "pending" },
    ]))
    .unwrap();
    let text = |plan: &[Todo], height| -> Vec<String> {
        let lines = tree::plan(plan, tree::WIDTH, height);
        lines.iter().map(ToString::to_string).collect()
    };
    assert_eq!(
        text(&plan, 20),
        ["Plan 2/4", "✓ one", "✓ two", "◉ three", "○ four", ""]
    );
    // Short of room, it starts at the first item left.
    assert_eq!(text(&plan, 4), ["Plan 2/4", "◉ three", "○ four", ""]);
    assert!(text(&plan, 2).is_empty());
    let done: Vec<Todo> = plan[..2].to_vec();
    assert!(text(&done, 20).is_empty());
}

#[test]
fn the_scrollbar_tells_where_the_pane_is() {
    assert_eq!(scrollbar(10, 10, 0), None);
    assert_eq!(scrollbar(10, 0, 0), None);
    assert_eq!(scrollbar(40, 10, 0), Some(0..2));
    assert_eq!(scrollbar(40, 10, 15), Some(4..6));
    assert_eq!(scrollbar(40, 10, 30), Some(8..10));
    assert_eq!(scrollbar(1000, 10, 990), Some(9..10));
}

#[test]
fn the_summary_tells_the_work_of_a_second_or_more() {
    use std::time::Duration;
    assert_eq!(transcript::summary(Duration::from_millis(900), 3, 10), None);
    assert_eq!(
        transcript::summary(Duration::from_secs(1), 0, 0).as_deref(),
        Some("Worked for 1s")
    );
    assert_eq!(
        transcript::summary(Duration::from_secs(72), 1, 1_234).as_deref(),
        Some("Worked for 1m12s · 1 tool · ↓ 1.2K tokens")
    );
    assert_eq!(
        transcript::summary(Duration::from_secs(5), 3, 2_500_000).as_deref(),
        Some("Worked for 5s · 3 tools · ↓ 2.5M tokens")
    );
}
