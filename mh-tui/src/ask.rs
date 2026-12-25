// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! A question of the agent waiting for the user: one of the model, or
//! whether a tool call may run. The answer is one of its options, picked
//! with the arrows, or what the user types.

use ratatui::crossterm::event::{KeyCode, KeyEvent};
use ratatui::text::{Line, Span};

use crate::input::Input;
use crate::text::{truncate, wrap};
use crate::theme;

/// Most rows of the question that show.
const MAX_QUESTION_ROWS: usize = 10;

/// What marks the question, and the option picked.
const QUESTION_MARK: &str = "? ";
const PICK_MARK: &str = "❯ ";

#[derive(Debug)]
pub struct Ask {
    text: String,
    options: Vec<String>,
    pick: usize,
    /// What the user types instead of an option.
    pub answer: Input,
}

impl Ask {
    pub fn new(text: &str, options: &[String]) -> Self {
        Self {
            text: mh_cli::printable(text).into_owned(),
            options: options
                .iter()
                .map(|option| mh_cli::printable(option).replace('\n', " "))
                .collect(),
            pick: 0,
            answer: Input::default(),
        }
    }

    /// Pick an option with `key`, or edit the answer; on Enter, the answer
    /// if any is typed, else the option picked.
    pub fn key(&mut self, key: KeyEvent) -> Option<String> {
        let last = self.options.len().saturating_sub(1);
        match key.code {
            KeyCode::Up if !self.options.is_empty() => self.pick = self.pick.saturating_sub(1),
            KeyCode::Down if !self.options.is_empty() => self.pick = (self.pick + 1).min(last),
            KeyCode::Enter if key.modifiers.is_empty() => {
                let typed = self.answer.text().trim();
                return match self.options.get(self.pick) {
                    _ if !typed.is_empty() => Some(typed.to_owned()),
                    Some(option) => Some(option.clone()),
                    None => None,
                };
            }
            _ => {
                self.answer.handle_key(key, &[]);
            }
        }
        None
    }

    /// What the prompt shows while it is empty.
    pub fn hint(&self) -> &'static str {
        if self.options.is_empty() {
            "Type your answer…"
        } else {
            "Pick an answer with ↑ ↓, or type another…"
        }
    }

    /// The question, then its options, in `width` columns.
    pub fn lines(&self, width: usize) -> Vec<Line<'static>> {
        let room = width.saturating_sub(QUESTION_MARK.len()).max(1);
        let rows = self
            .text
            .trim()
            .split('\n')
            .flat_map(|line| wrap(line, room));
        let mut lines: Vec<Line> = rows
            .take(MAX_QUESTION_ROWS)
            .enumerate()
            .map(|(i, row)| {
                let mark = if i == 0 { QUESTION_MARK } else { "  " };
                Line::from(vec![
                    Span::styled(mark, theme::PROMPT),
                    Span::raw(row.to_owned()),
                ])
            })
            .collect();
        for (i, option) in self.options.iter().enumerate() {
            let option = truncate(option, room).into_owned();
            let line = if i == self.pick {
                Line::from(vec![
                    Span::styled(PICK_MARK, theme::PROMPT),
                    Span::styled(option, theme::ACCENT),
                ])
            } else {
                Line::from(vec![Span::raw("  "), Span::styled(option, theme::MUTED)])
            };
            lines.push(line);
        }
        lines
    }
}
