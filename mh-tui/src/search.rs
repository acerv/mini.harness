// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Search in the conversation: what the user types in the prompt, found
//! in the rows as they show, ignoring case, and the match gone to.

use std::ops::Range;

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use unicode_width::UnicodeWidthChar;

use crate::input::Input;
use crate::transcript::Row;

/// Text found in a row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Match {
    pub row: usize,
    /// Its columns in the row.
    pub cols: Range<usize>,
}

/// Where the next draw goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Go {
    /// To the last match, as the text looked for changed.
    Last,
    /// To the match above the current one.
    Up,
    /// To the match below it.
    Down,
}

#[derive(Debug, Default)]
pub struct Search {
    /// What to look for.
    pub query: Input,
    /// The matches at the last draw, from the top.
    matches: Vec<Match>,
    /// The match gone to.
    current: Option<Match>,
    go: Option<Go>,
}

impl Search {
    /// Edit what to look for with `key`; Up and Enter go to the match
    /// above, Down to the one below.
    pub fn key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Up | KeyCode::Enter => self.go = Some(Go::Up),
            KeyCode::Down => self.go = Some(Go::Down),
            _ => {
                let before = self.query.text().to_owned();
                self.query.handle_key(key, &[]);
                if self.query.text() != before {
                    self.go = Some(Go::Last);
                }
            }
        }
    }

    /// Paste `text` into what to look for, without control characters.
    pub fn paste(&mut self, text: &str) {
        let clean: String = text.chars().filter(|c| !c.is_control()).collect();
        if self.query.paste(&clean) {
            self.go = Some(Go::Last);
        }
    }

    /// Find the matches in `rows`, and go where the keys asked. Returns
    /// the row of the match gone to, to show it.
    pub fn update(&mut self, rows: &[Row]) -> Option<usize> {
        let query: Vec<char> = self.query.text().chars().map(lower).collect();
        self.matches = (rows.iter().enumerate())
            .flat_map(|(row, r)| {
                let found = find(&r.text(), &query);
                found.into_iter().map(move |cols| Match { row, cols })
            })
            .collect();
        let go = self.go.take()?;
        let last = self.matches.len().checked_sub(1)?;
        let next = match (go, self.index()) {
            (Go::Last, _) | (Go::Up | Go::Down, None) => last,
            (Go::Up, Some(i)) => i.checked_sub(1).unwrap_or(last),
            (Go::Down, Some(i)) => {
                if i == last {
                    0
                } else {
                    i + 1
                }
            }
        };
        let current = self.matches[next].clone();
        let row = current.row;
        self.current = Some(current);
        Some(row)
    }

    /// The index of the current match, if it is still one.
    fn index(&self) -> Option<usize> {
        let current = self.current.as_ref()?;
        self.matches.iter().position(|m| m == current)
    }

    /// The matches at the last draw, from the top.
    pub fn matches(&self) -> &[Match] {
        &self.matches
    }

    /// Whether `m` is the match gone to.
    pub fn is_current(&self, m: &Match) -> bool {
        self.current.as_ref() == Some(m)
    }

    /// How many matches, and which one is gone to: `3/12`.
    pub fn status(&self) -> String {
        match (self.index(), self.matches.len()) {
            (_, 0) if self.query.is_empty() => String::new(),
            (_, 0) => "no match".to_owned(),
            (Some(i), n) => format!("{}/{n}", i + 1),
            (None, n) => format!("{n} matches"),
        }
    }
}

fn lower(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The columns of `text` where `query`, lowercase, is, ignoring case.
fn find(text: &str, query: &[char]) -> Vec<Range<usize>> {
    let mut found = Vec::new();
    if query.is_empty() {
        return found;
    }
    let chars: Vec<char> = text.chars().map(lower).collect();
    // The column each character starts at, and the end of the text.
    let cols: Vec<usize> = std::iter::once(0)
        .chain(text.chars().scan(0, |col, c| {
            *col += c.width().unwrap_or(0);
            Some(*col)
        }))
        .collect();
    let mut i = 0;
    while i + query.len() <= chars.len() {
        if chars[i..].starts_with(query) {
            found.push(cols[i]..cols[i + query.len()]);
            i += query.len();
        } else {
            i += 1;
        }
    }
    found
}
