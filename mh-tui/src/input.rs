// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The prompt editor: many lines, a cursor, and the prompts sent before
//! on Up and Down.

use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

/// What the editor holds, and where its cursor is.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Input {
    buf: String,
    /// Byte offset of the cursor in `buf`, on a character boundary.
    cursor: usize,
    /// The entry of the history shown, while browsing it.
    history_idx: Option<usize>,
    /// What was typed before browsing the history.
    draft: String,
}

/// The editor in rows of a width, and where its cursor is.
#[derive(Debug, PartialEq, Eq)]
pub struct EditorLayout {
    pub rows: Vec<String>,
    pub cursor_row: usize,
    pub cursor_col: usize,
}

impl Input {
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    pub fn text(&self) -> &str {
        &self.buf
    }

    /// Whether the text is a prompt sent before, not edited since.
    pub fn in_history(&self) -> bool {
        self.history_idx.is_some()
    }

    /// Replace the text with `text`, the cursor at its end.
    pub fn set_text(&mut self, text: &str) {
        self.buf.clear();
        self.buf.push_str(text);
        self.cursor = self.buf.len();
        self.history_idx = None;
    }

    /// `(row, column)` of the cursor, from 0.
    pub fn cursor_pos(&self) -> (usize, usize) {
        let before = &self.buf[..self.cursor];
        let row = before.bytes().filter(|&b| b == b'\n').count();
        let line_start = before.rfind('\n').map_or(0, |i| i + 1);
        (row, before[line_start..].width())
    }

    pub fn clear(&mut self) {
        self.take();
    }

    /// Take the text, and empty the editor.
    pub fn take(&mut self) -> String {
        self.cursor = 0;
        self.history_idx = None;
        self.draft.clear();
        std::mem::take(&mut self.buf)
    }

    /// Insert `text` at the cursor, its `\r\n` and `\r` made `\n`.
    pub fn paste(&mut self, text: &str) -> bool {
        if text.is_empty() {
            return false;
        }
        let clean = text.replace("\r\n", "\n").replace('\r', "\n");
        self.buf.insert_str(self.cursor, &clean);
        self.cursor += clean.len();
        self.history_idx = None;
        true
    }

    /// Edit with `key`; Up and Down past the first and last lines browse
    /// `history`, oldest first. Returns whether the text or the cursor
    /// changed.
    pub fn handle_key(&mut self, key: KeyEvent, history: &[String]) -> bool {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        let shift = key.modifiers.contains(KeyModifiers::SHIFT);

        match key.code {
            // A new line: Shift+Enter, Alt+Enter, or Ctrl+J.
            KeyCode::Enter if shift || alt => self.insert_char('\n'),
            KeyCode::Char('j') if ctrl => self.insert_char('\n'),

            KeyCode::Char('a') if ctrl => self.move_to(self.line_start(self.cursor)),
            KeyCode::Home if !ctrl => self.move_to(self.line_start(self.cursor)),
            KeyCode::Char('e') if ctrl => self.move_to(self.line_end(self.cursor)),
            KeyCode::End if !ctrl => self.move_to(self.line_end(self.cursor)),

            KeyCode::Char('u') if ctrl => self.delete_to_line_start(),
            KeyCode::Char('k') if ctrl => self.delete_to_line_end(),
            KeyCode::Char('w') if ctrl => self.delete_prev_word(),

            KeyCode::Left if !ctrl => self.prev_boundary().is_some_and(|p| self.move_to(p)),
            KeyCode::Right if !ctrl => self.next_boundary().is_some_and(|p| self.move_to(p)),
            KeyCode::Up if !ctrl => self.move_up_or_history(history),
            KeyCode::Down if !ctrl => self.move_down_or_history(history),

            KeyCode::Backspace if !ctrl => self.backspace(),
            KeyCode::Delete if !ctrl => self.delete_forward(),

            KeyCode::Char(c) if !ctrl && !alt => self.insert_char(c),
            _ => false,
        }
    }

    /// The text cut into rows of `width` columns, and where the cursor is
    /// in them.
    pub fn layout(&self, width: usize) -> EditorLayout {
        let (target_row, target_col) = self.cursor_pos();
        let mut rows = Vec::new();
        let mut cursor_row = 0;
        let mut cursor_col = 0;

        for (lrow, line) in self.buf.split('\n').enumerate() {
            let mut cur = String::new();
            let mut col = 0;
            let mut logical_col = 0;
            let mut cursor_set = false;

            if lrow == target_row && target_col == 0 {
                cursor_row = rows.len();
                cursor_col = 0;
                cursor_set = true;
            }

            for ch in line.chars() {
                let ch_w = ch.width().unwrap_or(0);
                if col > 0 && col + ch_w > width {
                    rows.push(std::mem::take(&mut cur));
                    col = 0;
                }
                cur.push(ch);
                col += ch_w;
                logical_col += ch_w;

                if lrow == target_row && !cursor_set && logical_col >= target_col {
                    if col >= width {
                        rows.push(std::mem::take(&mut cur));
                        col = 0;
                        cursor_row = rows.len();
                        cursor_col = 0;
                    } else {
                        cursor_row = rows.len();
                        cursor_col = col;
                    }
                    cursor_set = true;
                }
            }
            rows.push(cur);
        }

        EditorLayout {
            rows,
            cursor_row,
            cursor_col,
        }
    }

    fn insert_char(&mut self, c: char) -> bool {
        self.buf.insert(self.cursor, c);
        self.cursor += c.len_utf8();
        self.history_idx = None;
        true
    }

    fn backspace(&mut self) -> bool {
        let Some(pos) = self.prev_boundary() else {
            return false;
        };
        self.buf.drain(pos..self.cursor);
        self.cursor = pos;
        self.history_idx = None;
        true
    }

    fn delete_forward(&mut self) -> bool {
        let Some(pos) = self.next_boundary() else {
            return false;
        };
        self.buf.drain(self.cursor..pos);
        self.history_idx = None;
        true
    }

    fn delete_to_line_start(&mut self) -> bool {
        let start = self.line_start(self.cursor);
        if start == self.cursor {
            return false;
        }
        self.buf.drain(start..self.cursor);
        self.cursor = start;
        self.history_idx = None;
        true
    }

    fn delete_to_line_end(&mut self) -> bool {
        let end = self.line_end(self.cursor);
        if end == self.cursor {
            return false;
        }
        self.buf.drain(self.cursor..end);
        self.history_idx = None;
        true
    }

    fn delete_prev_word(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        let mut pos = self.cursor;
        // The blanks before the word, on the same line unless the cursor
        // is right after `\n`.
        while let Some((i, c)) = self.buf[..pos].char_indices().next_back() {
            if c == '\n' {
                if pos == self.cursor {
                    pos = i;
                }
                break;
            }
            if !c.is_whitespace() {
                break;
            }
            pos = i;
        }
        while let Some((i, c)) = self.buf[..pos].char_indices().next_back() {
            if c.is_whitespace() {
                break;
            }
            pos = i;
        }
        if pos == self.cursor {
            return false;
        }
        self.buf.drain(pos..self.cursor);
        self.cursor = pos;
        self.history_idx = None;
        true
    }

    fn move_up_or_history(&mut self, history: &[String]) -> bool {
        let start = self.line_start(self.cursor);
        if start > 0 {
            let col = self.buf[start..self.cursor].width();
            let prev_end = start - 1;
            let prev_start = self.line_start(prev_end);
            let target = at_column(&self.buf[prev_start..prev_end], col);
            return self.move_to(prev_start + target);
        }
        self.history_prev(history)
    }

    fn move_down_or_history(&mut self, history: &[String]) -> bool {
        let end = self.line_end(self.cursor);
        if end < self.buf.len() {
            let start = self.line_start(self.cursor);
            let col = self.buf[start..self.cursor].width();
            let next_start = end + 1;
            let next_end = self.line_end(next_start);
            let target = at_column(&self.buf[next_start..next_end], col);
            return self.move_to(next_start + target);
        }
        self.history_next(history)
    }

    fn history_prev(&mut self, history: &[String]) -> bool {
        let idx = match self.history_idx {
            None if history.is_empty() => return false,
            None => {
                self.draft = self.buf.clone();
                history.len() - 1
            }
            Some(0) => return false,
            Some(i) => i - 1,
        };
        self.history_idx = Some(idx);
        self.buf = history[idx].clone();
        self.cursor = self.buf.len();
        true
    }

    fn history_next(&mut self, history: &[String]) -> bool {
        let Some(idx) = self.history_idx else {
            return false;
        };
        if idx + 1 < history.len() {
            self.history_idx = Some(idx + 1);
            self.buf = history[idx + 1].clone();
        } else {
            self.history_idx = None;
            self.buf = std::mem::take(&mut self.draft);
        }
        self.cursor = self.buf.len();
        true
    }

    fn move_to(&mut self, pos: usize) -> bool {
        if self.cursor == pos {
            return false;
        }
        self.cursor = pos;
        true
    }

    fn line_start(&self, pos: usize) -> usize {
        self.buf[..pos].rfind('\n').map_or(0, |i| i + 1)
    }

    fn line_end(&self, pos: usize) -> usize {
        self.buf[pos..]
            .find('\n')
            .map_or(self.buf.len(), |i| pos + i)
    }

    fn prev_boundary(&self) -> Option<usize> {
        self.buf[..self.cursor]
            .char_indices()
            .next_back()
            .map(|(i, _)| i)
    }

    fn next_boundary(&self) -> Option<usize> {
        self.buf[self.cursor..]
            .chars()
            .next()
            .map(|c| self.cursor + c.len_utf8())
    }
}

/// The offset in `line` of the character at the column `col`, the end of
/// `line` when it is shorter. A wide character takes two columns.
fn at_column(line: &str, col: usize) -> usize {
    let mut width = 0;
    for (i, c) in line.char_indices() {
        width += c.width().unwrap_or(0);
        if width > col {
            return i;
        }
    }
    line.len()
}
