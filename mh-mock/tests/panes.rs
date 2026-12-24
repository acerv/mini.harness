// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the rows of the transcript and of the tree.

use std::collections::HashSet;
use std::time::Duration;

use mh_mock::session::{Block, Node, Output, Status, Step, Tool, Turn};
use mh_mock::transcript::{self, CROP_LINES, Row};
use mh_mock::tree;
use unicode_width::UnicodeWidthStr;

const WIDTH: u16 = 60;

fn tool(name: &str, lines: usize) -> Tool {
    Tool {
        name: name.to_owned(),
        detail: "src/lib.rs".to_owned(),
        status: Status::Done,
        elapsed: Duration::ZERO,
        output: (0..lines)
            .map(|i| Output::Text(format!("line {i}")))
            .collect(),
    }
}

fn turn(steps: Vec<Step>) -> Vec<Turn> {
    vec![Turn {
        prompt: "do it".to_owned(),
        steps,
    }]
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

#[test]
fn long_results_are_cropped() {
    let session = turn(vec![Step::Tool(tool("bash", CROP_LINES + 5))]);
    let rows = transcript::rows(&session, &HashSet::new(), WIDTH, "*");
    let shown = rows_of(&rows, block(0, None));
    assert_eq!(shown.len(), 1 + CROP_LINES + 1);
    assert!(shown[0].starts_with("✓ bash src/lib.rs"));
    assert_eq!(shown[1], "  ⎿ line 0");
    assert_eq!(shown.last().unwrap(), "    … +5 lines");
}

#[test]
fn expanded_results_are_whole() {
    let session = turn(vec![Step::Tool(tool("bash", CROP_LINES + 5))]);
    let expanded = HashSet::from([block(0, None)]);
    let rows = transcript::rows(&session, &expanded, WIDTH, "*");
    let shown = rows_of(&rows, block(0, None));
    assert_eq!(shown.len(), 1 + CROP_LINES + 5);
    assert!(!shown.iter().any(|row| row.contains('…')));
}

#[test]
fn short_results_are_whole_and_do_not_expand() {
    let session = turn(vec![Step::Tool(tool("bash", CROP_LINES))]);
    let rows = transcript::rows(&session, &HashSet::new(), WIDTH, "*");
    let output = rows.iter().filter(|r| r.text().contains("line "));
    assert_eq!(output.count(), CROP_LINES);
    assert!(rows.iter().all(|r| r.block.is_none()));
}

#[test]
fn wrapped_output_stays_in_its_block() {
    let mut long = tool("bash", CROP_LINES);
    long.output.insert(0, Output::Text("word ".repeat(30)));
    let session = turn(vec![Step::Tool(long)]);
    let rows = transcript::rows(&session, &HashSet::new(), WIDTH, "*");
    let shown = rows_of(&rows, block(0, None));
    assert_eq!(shown.len(), 1 + 3 + (CROP_LINES - 1) + 1);
    assert!(shown[2].starts_with("    word"));
    assert!(rows.iter().all(|r| r.text().width() <= usize::from(WIDTH)));
}

#[test]
fn groups_expand_into_their_calls() {
    let group = Step::Group(vec![tool("read", 3), tool("read", CROP_LINES + 1)]);
    let session = turn(vec![group]);
    let rows = transcript::rows(&session, &HashSet::new(), WIDTH, "*");
    assert_eq!(rows_of(&rows, block(0, None)), ["✓ read 2 files"]);
    assert!(rows_of(&rows, block(0, Some(1))).is_empty());

    let expanded = HashSet::from([block(0, None)]);
    let rows = transcript::rows(&session, &expanded, WIDTH, "*");
    // A call that cannot expand belongs to its group.
    let group = rows_of(&rows, block(0, None));
    assert_eq!(group.len(), 1 + 1 + 3);
    assert_eq!(group[1], "  ✓ read src/lib.rs");
    let sub = rows_of(&rows, block(0, Some(1)));
    assert_eq!(sub.len(), 1 + CROP_LINES + 1);
    assert!(rows_of(&rows, block(0, Some(0))).is_empty());
}

#[test]
fn running_calls_show_the_spinner() {
    let session = turn(vec![Step::Tool(tool("bash", 0).running())]);
    let rows = transcript::rows(&session, &HashSet::new(), WIDTH, "⠋");
    assert!(rows.iter().any(|r| r.text() == "⠋ bash src/lib.rs"));
}

#[test]
fn nodes_start_where_the_tree_goes() {
    let session = turn(vec![
        Step::Text("hello".to_owned()),
        Step::Tool(tool("bash", 2)),
    ]);
    let rows = transcript::rows(&session, &HashSet::new(), WIDTH, "*");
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
        step: Some(1),
    });
    assert!(rows[tool].text().starts_with("✓ bash"));
}

#[test]
fn the_tree_lists_the_tool_calls() {
    let mut edit = tool("edit", 0);
    edit.output = vec![
        Output::Diff(1, '-', "old".to_owned()),
        Output::Diff(1, '+', "new".to_owned()),
        Output::Diff(2, '+', "more".to_owned()),
    ];
    let session = turn(vec![
        Step::Text("hello".to_owned()),
        Step::Tool(edit),
        Step::Tool(tool("bash", 1)),
    ]);
    let rows = tree::rows(&session, &HashSet::new(), tree::WIDTH, "*");
    let text: Vec<String> = rows.iter().map(|r| r.line.to_string()).collect();
    assert_eq!(text.len(), 3);
    assert_eq!(text[0], "▾ 1 do it");
    assert!(text[1].starts_with("  ├ edit lib.rs +2 −1"));
    assert!(text[2].starts_with("  └ bash src/lib.rs"));
    assert!(text[1..].iter().all(|t| t.ends_with('✓')));
    assert!(text.iter().all(|t| t.width() <= usize::from(tree::WIDTH)));
    assert_eq!(
        rows[2].node,
        Node {
            turn: 0,
            step: Some(2)
        }
    );
}

#[test]
fn folded_turns_hide_their_steps() {
    let session = turn(vec![Step::Tool(tool("bash", 1))]);
    let rows = tree::rows(&session, &HashSet::from([0]), tree::WIDTH, "*");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].line.to_string(), "▸ 1 do it");
}
