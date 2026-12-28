// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the prompt editor.

use mh_tui::input::{EditorLayout, Input};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};

fn press(input: &mut Input, code: KeyCode, modifiers: KeyModifiers, history: &[String]) {
    input.handle_key(KeyEvent::new(code, modifiers), history);
}

fn key(input: &mut Input, code: KeyCode) {
    press(input, code, KeyModifiers::NONE, &[]);
}

fn typed(input: &mut Input, text: &str) {
    for c in text.chars() {
        key(input, KeyCode::Char(c));
    }
}

#[test]
fn shift_enter_alt_enter_and_ctrl_j_start_a_line() {
    let mut input = Input::default();
    typed(&mut input, "a");
    press(&mut input, KeyCode::Enter, KeyModifiers::SHIFT, &[]);
    typed(&mut input, "b");
    press(&mut input, KeyCode::Enter, KeyModifiers::ALT, &[]);
    typed(&mut input, "c");
    press(&mut input, KeyCode::Char('j'), KeyModifiers::CONTROL, &[]);
    assert_eq!(input.text(), "a\nb\nc\n");
    assert_eq!(input.cursor_pos(), (3, 0));
}

#[test]
fn up_and_down_keep_the_column_across_wide_characters() {
    let mut input = Input::default();
    input.paste("日本語\nabcdef");
    for _ in 0..3 {
        key(&mut input, KeyCode::Left);
    }
    // Column 3 is the second half of the second wide character.
    key(&mut input, KeyCode::Up);
    typed(&mut input, "X");
    assert_eq!(input.text(), "日X本語\nabcdef");

    input.set_text("abcdef\n日本語");
    key(&mut input, KeyCode::Up);
    typed(&mut input, "X");
    assert_eq!(input.text(), "abcdefX\n日本語");
}

#[test]
fn history_comes_back_and_the_draft_stays() {
    let history = ["first".to_owned(), "a\nb".to_owned()];
    let mut input = Input::default();
    typed(&mut input, "draft");
    let up = |input: &mut Input| press(input, KeyCode::Up, KeyModifiers::NONE, &history);
    let down = |input: &mut Input| press(input, KeyCode::Down, KeyModifiers::NONE, &history);
    up(&mut input);
    assert_eq!(input.text(), "a\nb");
    // Up moves within the entry before going on.
    up(&mut input);
    up(&mut input);
    assert_eq!(input.text(), "first");
    up(&mut input);
    assert_eq!(input.text(), "first");
    down(&mut input);
    down(&mut input);
    down(&mut input);
    assert_eq!(input.text(), "draft");
}

#[test]
fn ctrl_keys_delete_words_and_lines() {
    let mut input = Input::default();
    input.paste("one two  three");
    press(&mut input, KeyCode::Char('w'), KeyModifiers::CONTROL, &[]);
    assert_eq!(input.text(), "one two  ");
    press(&mut input, KeyCode::Char('a'), KeyModifiers::CONTROL, &[]);
    key(&mut input, KeyCode::Right);
    press(&mut input, KeyCode::Char('k'), KeyModifiers::CONTROL, &[]);
    assert_eq!(input.text(), "o");
    key(&mut input, KeyCode::End);
    press(&mut input, KeyCode::Char('u'), KeyModifiers::CONTROL, &[]);
    assert!(input.is_empty());
}

#[test]
fn a_paste_makes_lines_of_carriage_returns() {
    let mut input = Input::default();
    input.paste("a\r\nb\rc");
    assert_eq!(input.take(), "a\nb\nc");
    assert!(input.is_empty());
}

#[test]
fn the_layout_wraps_and_follows_the_cursor() {
    let mut input = Input::default();
    input.paste("abcdef\ngh");
    assert_eq!(
        input.layout(4),
        EditorLayout {
            rows: vec!["abcd".into(), "ef".into(), "gh".into()],
            cursor_row: 2,
            cursor_col: 2,
        }
    );
    input.set_text("abcd");
    let layout = input.layout(4);
    // The cursor at the end of a full row goes to the next.
    assert_eq!((layout.cursor_row, layout.cursor_col), (1, 0));
}

#[test]
fn layout_keeps_cursor_on_emoji_presentation_and_combining_marks() {
    let mut input = Input::default();
    // Heart emoji presentation sequence (U+2764 + U+FE0F) has str width 2.
    input.set_text("line1\n❤️");
    assert_eq!(
        input.layout(10),
        EditorLayout {
            rows: vec!["line1".into(), "❤️".into()],
            cursor_row: 1,
            cursor_col: 2,
        }
    );

    // A combining mark at the wrap boundary stays with its base character.
    input.set_text("abce\u{0301}x");
    assert_eq!(
        input.layout(4),
        EditorLayout {
            rows: vec!["abce\u{0301}".into(), "x".into()],
            cursor_row: 1,
            cursor_col: 1,
        }
    );
}
