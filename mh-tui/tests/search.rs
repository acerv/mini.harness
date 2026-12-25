// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the search in the conversation.

use mh_tui::search::{Match, Search};
use mh_tui::transcript::Row;
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::Line;

fn rows(texts: &[&str]) -> Vec<Row> {
    let row = |text: &&str| Row {
        line: Line::raw(text.to_string()),
        block: None,
        node: None,
    };
    texts.iter().map(row).collect()
}

fn typed(search: &mut Search, text: &str) {
    for c in text.chars() {
        search.key(KeyEvent::new(KeyCode::Char(c), KeyModifiers::NONE));
    }
}

#[test]
fn matches_are_in_columns_ignoring_case() {
    let rows = rows(&["日本 Abc aBC", "none", "abcabc"]);
    let mut search = Search::default();
    assert_eq!(search.status(), "");
    typed(&mut search, "abc");
    assert_eq!(search.update(&rows), Some(2));
    let found: Vec<Match> = search.matches().to_vec();
    let at = |row, cols| Match { row, cols };
    assert_eq!(found, [at(0, 5..8), at(0, 9..12), at(2, 0..3), at(2, 3..6)]);
    assert!(search.is_current(&found[3]));
    assert_eq!(search.status(), "4/4");
    // Nowhere to go until a key asks.
    assert_eq!(search.update(&rows), None);
    assert_eq!(search.status(), "4/4");
}

#[test]
fn the_current_match_stays_while_rows_come() {
    let mut search = Search::default();
    typed(&mut search, "x");
    search.update(&rows(&["x", "x"]));
    search.key(KeyEvent::new(KeyCode::Up, KeyModifiers::NONE));
    assert_eq!(search.update(&rows(&["x", "x"])), Some(0));
    assert_eq!(search.update(&rows(&["x", "x", "x"])), None);
    assert_eq!(search.status(), "1/3");
    assert_eq!(search.update(&rows(&["y"])), None);
    assert_eq!(search.status(), "no match");
}
