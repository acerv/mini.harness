// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the mock driven by the mouse and the keys.

use std::time::{Duration, Instant};

use mh_mock::app::{App, Focus};
use mh_mock::demo;
use mh_mock::session::{Node, Status};
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Position;

struct Mock {
    terminal: Terminal<TestBackend>,
    app: App,
}

impl Mock {
    fn new() -> Self {
        let mut mock = Self {
            terminal: Terminal::new(TestBackend::new(110, 45)).unwrap(),
            app: App::new(demo::session()),
        };
        mock.draw();
        mock
    }

    fn draw(&mut self) {
        let app = &mut self.app;
        self.terminal.draw(|frame| app.draw(frame)).unwrap();
    }

    fn mouse(&mut self, kind: MouseEventKind, pos: Position) {
        self.app.handle(Event::Mouse(MouseEvent {
            kind,
            column: pos.x,
            row: pos.y,
            modifiers: KeyModifiers::NONE,
        }));
        self.draw();
    }

    fn click(&mut self, pos: Position) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), pos);
        self.mouse(MouseEventKind::Up(MouseButton::Left), pos);
    }

    fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) {
        self.app.handle(Event::Key(KeyEvent::new(code, modifiers)));
        self.draw();
    }

    /// The text on the screen, a line per row.
    fn screen(&self) -> String {
        let buffer = self.terminal.backend().buffer();
        let rows = buffer.content.chunks(usize::from(buffer.area.width));
        let lines: Vec<String> = rows
            .map(|row| row.iter().map(|cell| cell.symbol()).collect())
            .collect();
        lines.join("\n")
    }

    /// Type `text` and send it.
    fn send(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c), KeyModifiers::NONE);
        }
        self.key(KeyCode::Enter, KeyModifiers::NONE);
    }

    /// Where the transcript shows the first row whose text has `text`.
    fn find(&self, text: &str) -> Position {
        let left = self.app.left();
        let row = self.app.rows()[self.app.scroll()..]
            .iter()
            .position(|r| r.text().contains(text))
            .unwrap();
        Position::new(left.x + 4, left.y + row as u16)
    }
}

#[test]
fn a_click_anywhere_on_a_call_expands_it() {
    let mut mock = Mock::new();
    // A line of the result, not its header.
    let pos = mock.find("warning: unused import");
    let block = mock.app.block_at(pos).unwrap();
    mock.click(pos);
    assert!(mock.app.expanded().contains(&block));
    let rows = mock.app.rows().iter().filter(|r| r.block == Some(block));
    assert!(!rows.clone().any(|r| r.text().contains("… +")));
    assert!(rows.count() > 16);

    mock.click(pos);
    assert!(mock.app.expanded().is_empty());
}

#[test]
fn a_click_on_what_shows_whole_expands_nothing() {
    let mut mock = Mock::new();
    mock.click(mock.find("Let me check"));
    let edit = mock.find("use std::fmt;");
    assert_eq!(mock.app.block_at(edit), None);
    mock.click(edit);
    assert!(mock.app.expanded().is_empty());
}

#[test]
fn a_click_does_not_pick() {
    let mut mock = Mock::new();
    mock.click(mock.find("warning: unused import"));
    assert_eq!(mock.app.focus(), Focus::Prompt);
}

#[test]
fn a_click_in_the_tree_goes_to_the_step() {
    let mut mock = Mock::new();
    let node = Node {
        turn: 1,
        step: Some(2),
    };
    let at = mock.app.tree_rows().iter().position(|r| r.node == node);
    let tree = mock.app.tree();
    mock.click(Position::new(tree.x + 6, tree.y + at.unwrap() as u16));
    let top = &mock.app.rows()[mock.app.scroll()];
    assert_eq!(top.node, Some(node));
    assert!(top.text().contains("cargo test"));
    assert_eq!(mock.app.focus(), Focus::Tree);
}

#[test]
fn a_click_on_the_fold_mark_folds_the_turn() {
    let mut mock = Mock::new();
    let before = mock.app.tree_rows().len();
    let tree = mock.app.tree();
    mock.click(Position::new(tree.x, tree.y));
    assert_eq!(mock.app.tree_rows().len(), before - 5);
    assert_eq!(mock.app.scroll(), 0);
}

#[test]
fn a_drag_selects_text() {
    let mut mock = Mock::new();
    let from = mock.find("Let me check");
    let from = Position::new(mock.app.left().x, from.y);
    mock.mouse(MouseEventKind::Down(MouseButton::Left), from);
    let to = Position::new(from.x + 5, from.y + 2);
    mock.mouse(MouseEventKind::Drag(MouseButton::Left), to);
    assert_eq!(
        mock.app.selected_text(),
        "Let me check what clippy reports.\n\n✗ bash"
    );
    assert!(mock.app.expanded().is_empty());
}

#[test]
fn ctrl_o_expands_and_crops_everything() {
    let mut mock = Mock::new();
    let cropped = mock.app.rows().len();
    mock.key(KeyCode::Char('o'), KeyModifiers::CONTROL);
    assert!(mock.app.rows().len() > cropped);
    assert!(!mock.app.rows().iter().any(|r| r.text().contains("… +")));
    mock.key(KeyCode::Char('o'), KeyModifiers::CONTROL);
    assert_eq!(mock.app.rows().len(), cropped);
}

#[test]
fn the_keys_pick_and_expand_a_call() {
    let mut mock = Mock::new();
    mock.key(KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(mock.app.focus(), Focus::Transcript);
    mock.key(KeyCode::Down, KeyModifiers::NONE);
    mock.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(mock.app.expanded().len(), 1);
}

#[test]
fn the_wheel_scrolls_and_stops_at_the_end() {
    let mut mock = Mock::new();
    let pos = mock.find("Let me check");
    for _ in 0..1000 {
        mock.app.handle(Event::Mouse(MouseEvent {
            kind: MouseEventKind::ScrollDown,
            column: pos.x,
            row: pos.y,
            modifiers: KeyModifiers::NONE,
        }));
    }
    mock.draw();
    let height = usize::from(mock.app.left().height);
    assert_eq!(mock.app.scroll() + height, mock.app.rows().len());
}

#[test]
fn a_prompt_plays_the_made_up_answer() {
    let mut mock = Mock::new();
    let turns = mock.app.session().len();
    mock.send("hi");
    let turn = &mock.app.session()[turns];
    assert_eq!(turn.prompt, "hi");
    assert!(turn.steps.is_empty());

    // Each tick comes long after the one before.
    let mut now = Instant::now();
    let mut tick = |app: &mut App| {
        now += Duration::from_secs(60);
        app.tick(now);
    };
    for _ in 0..3 {
        tick(&mut mock.app);
    }
    let steps = &mock.app.session()[turns].steps;
    assert_eq!(steps.last().unwrap().status(), Status::Running);

    for _ in 0..20 {
        tick(&mut mock.app);
    }
    let steps = &mock.app.session()[turns].steps;
    assert_eq!(steps.len(), demo::reply().len());
    assert!(steps.iter().all(|s| s.status() == Status::Done));
    mock.draw();
    let end = mock.app.rows().len() - usize::from(mock.app.left().height);
    assert_eq!(mock.app.scroll(), end);
}

#[test]
fn ctrl_c_quits() {
    let mut mock = Mock::new();
    mock.key(KeyCode::Char('c'), KeyModifiers::CONTROL);
    assert!(mock.app.quit());
}

#[test]
fn the_footer_is_the_one_of_harness() {
    let mut mock = Mock::new();
    let idle = mock.screen();
    assert!(idle.contains("❯ Type a message…"));
    assert!(idle.contains("claude-sonnet-4-5 ▰▰▱▱▱ medium · 18.2k/200k context"));
    assert!(!idle.contains("esc to cancel"));

    mock.send("hi");
    let busy = mock.screen();
    assert!(busy.contains("Working…"));
    assert!(busy.contains("esc to cancel"));
}

#[test]
fn the_tree_goes_down_to_the_bottom() {
    let mock = Mock::new();
    let tree = mock.app.tree();
    let left = mock.app.left();
    // The footer takes 4 rows under the transcript; the tree keeps one
    // blank row at the bottom.
    assert_eq!(left.bottom() + 4, 45);
    assert_eq!(tree.bottom() + 1, 45);
    assert!(mock.app.prompt_area().right() <= tree.left());
    // A line parts them, from top to bottom.
    let border = usize::from(tree.x - 2);
    assert!(
        mock.screen()
            .lines()
            .all(|row| row.chars().nth(border) == Some('│'))
    );
}

#[test]
fn esc_cancels_the_answer() {
    let mut mock = Mock::new();
    let turns = mock.app.session().len();
    mock.send("hi");
    let mut now = Instant::now();
    for _ in 0..3 {
        now += Duration::from_secs(60);
        mock.app.tick(now);
    }
    mock.key(KeyCode::Esc, KeyModifiers::NONE);
    let steps = mock.app.session()[turns].steps.len();
    assert_eq!(steps, 2);
    mock.app.tick(now + Duration::from_secs(60));
    assert_eq!(mock.app.session()[turns].steps.len(), steps);
    assert!(!mock.screen().contains("esc to cancel"));
}
