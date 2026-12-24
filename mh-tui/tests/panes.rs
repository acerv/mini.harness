// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the rows of the transcript and of the tree.

use std::collections::HashSet;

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
    transcript::rows(c, expanded, &mut Cache::default(), WIDTH, "*")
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
    let rows = transcript::rows(&c, &HashSet::new(), &mut Cache::default(), WIDTH, "⠋");
    let text: Vec<String> = rows.iter().map(Row::text).collect();
    assert!(text.contains(&"⠋ bash make".to_owned()));
    assert!(text.iter().any(|t| t.ends_with("partial")));
    assert!(!text.iter().any(|t| t.ends_with("out 3")));
    assert!(rows.iter().all(|r| r.block.is_none()));
}

#[test]
fn thoughts_expand_to_the_thinking() {
    let mut c = Conversation::default();
    c.start("do it");
    c.apply(Update::ReasoningDelta("let me see".to_owned()));
    c.apply(Update::Text("done".to_owned()));
    let thought = rows_of(&rows(&c, &HashSet::new()), block(0, None));
    assert_eq!(thought, ["∴ Thought"]);
    let expanded = HashSet::from([block(0, None)]);
    let thought = rows_of(&rows(&c, &expanded), block(0, None));
    assert_eq!(thought, ["∴ Thought", "    let me see"]);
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
    let rows = tree::rows(&c.turns, &HashSet::new(), tree::WIDTH, "*");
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
    let rows = tree::rows(&c.turns, &HashSet::from([0]), tree::WIDTH, "*");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].line.to_string(), "▸ 1 do it");
}
