// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! A list over the prompt to pick a session or a model from, filtered by
//! what is typed.

use std::time::{SystemTime, UNIX_EPOCH};

use mh_core::{ModelInfo, SessionSummary};
use ratatui::crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::footer::choice;
use crate::slash::SlashCommand;
use crate::text::truncate;
use crate::theme;

/// Most rows of the list that show.
const MAX_PICKER_ROWS: usize = 8;

/// Longest filter typed, in characters.
const MAX_FILTER_CHARS: usize = 128;

/// Least columns of a label shown beside its detail.
const MIN_LABEL_COLS: usize = 12;

/// What the user does in the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Run this command, which uses the entry picked.
    Run(SlashCommand),
    Close,
}

#[derive(Debug)]
struct Entry {
    /// What the command gets.
    id: String,
    label: String,
    detail: String,
    /// What the filter looks in, in lowercase.
    search: String,
}

#[derive(Debug)]
pub struct Picker {
    title: &'static str,
    /// What shows when no entry matches.
    none: &'static str,
    entries: Vec<Entry>,
    /// The entries that match the filter.
    shown: Vec<usize>,
    pick: usize,
    filter: String,
    /// The command an entry runs.
    command: fn(Option<String>) -> SlashCommand,
}

impl Picker {
    /// The sessions of `summaries`, newest first; `current` is the one the
    /// conversation is in, if any.
    pub fn sessions(summaries: Vec<SessionSummary>, current: Option<&str>) -> Self {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        let entries = summaries
            .into_iter()
            .map(|s| {
                let messages = match s.message_count {
                    1 => "1 message".to_owned(),
                    n => format!("{n} messages"),
                };
                let fork = (s.forked_from.as_deref())
                    .map(|id| format!(" · fork of {}", mh_cli::short_id(id)))
                    .unwrap_or_default();
                let mark = if current == Some(s.id.as_str()) {
                    " (current)"
                } else {
                    ""
                };
                let age = age(s.updated_at, now);
                let label = s.first_prompt.unwrap_or_else(|| "(empty)".to_owned());
                let label = mh_cli::printable(&label).replace('\n', " ");
                Entry {
                    search: format!("{} {} {label}", s.id, s.model).to_lowercase(),
                    detail: format!(" · {age} · {messages} · {}{fork}{mark}", s.model),
                    label,
                    id: s.id,
                }
            })
            .collect();
        Self::new(
            "Resume a session",
            "no session matches",
            entries,
            0,
            SlashCommand::Resume,
        )
    }

    /// The models of `models`, the one in use, `current`, picked.
    pub fn models(models: &[ModelInfo], current: &str) -> Self {
        let is_current = |m: &ModelInfo| {
            m.id == current
                || current
                    .strip_prefix(m.provider.as_str())
                    .and_then(|rest| rest.strip_prefix("::"))
                    == Some(m.id.as_str())
        };
        let pick = models.iter().position(is_current).unwrap_or(0);
        let entries = models
            .iter()
            .map(|m| {
                let mark = if is_current(m) { " (current)" } else { "" };
                Entry {
                    id: m.id.clone(),
                    label: m.id.clone(),
                    detail: format!(" · {}{mark}", m.provider),
                    search: format!("{} {}", m.id, m.provider).to_lowercase(),
                }
            })
            .collect();
        Self::new(
            "Pick a model",
            "no model matches",
            entries,
            pick,
            SlashCommand::Model,
        )
    }

    fn new(
        title: &'static str,
        none: &'static str,
        entries: Vec<Entry>,
        pick: usize,
        command: fn(Option<String>) -> SlashCommand,
    ) -> Self {
        Self {
            title,
            none,
            shown: (0..entries.len()).collect(),
            pick: pick.min(entries.len().saturating_sub(1)),
            entries,
            filter: String::new(),
            command,
        }
    }

    /// Move in the list, filter it, or pick with `key`.
    pub fn key(&mut self, key: KeyEvent) -> Option<Outcome> {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let last = self.shown.len().saturating_sub(1);
        match key.code {
            KeyCode::Esc => return Some(Outcome::Close),
            KeyCode::Char('c') if ctrl => return Some(Outcome::Close),
            KeyCode::Enter => {
                let entry = &self.entries[*self.shown.get(self.pick)?];
                return Some(Outcome::Run((self.command)(Some(entry.id.clone()))));
            }
            KeyCode::Up => self.pick = self.pick.saturating_sub(1),
            KeyCode::Char('p') if ctrl => self.pick = self.pick.saturating_sub(1),
            KeyCode::Down => self.pick = (self.pick + 1).min(last),
            KeyCode::Char('n') if ctrl => self.pick = (self.pick + 1).min(last),
            KeyCode::Home => self.pick = 0,
            KeyCode::End => self.pick = last,
            KeyCode::Backspace => {
                self.filter.pop();
                self.refilter();
            }
            KeyCode::Char(c) if !ctrl => self.paste(&c.to_string()),
            _ => {}
        }
        None
    }

    /// Add `text` to the filter.
    pub fn paste(&mut self, text: &str) {
        let room = MAX_FILTER_CHARS.saturating_sub(self.filter.chars().count());
        let typed = text.chars().filter(|c| !c.is_control()).take(room);
        self.filter.extend(typed);
        self.refilter();
    }

    fn refilter(&mut self) {
        let filter = self.filter.trim().to_lowercase();
        self.shown = (self.entries.iter().enumerate())
            .filter(|(_, entry)| entry.search.contains(&filter))
            .map(|(i, _)| i)
            .collect();
        self.pick = 0;
    }

    /// The title, then the entries that match, in `width` columns,
    /// scrolled to the one picked.
    pub fn lines(&self, width: usize) -> Vec<Line<'static>> {
        let title = Span::styled(self.title, theme::PROMPT);
        let header = if self.filter.is_empty() {
            let keys = "  ↑ ↓ to move, type to filter, Enter to pick, Esc to close";
            Line::from(vec![title, Span::styled(keys, theme::MUTED)])
        } else {
            let count = format!("  {}/{}", self.shown.len(), self.entries.len());
            Line::from(vec![
                title,
                Span::styled(" · ", theme::MUTED),
                Span::raw(self.filter.clone()),
                Span::styled(count, theme::MUTED),
            ])
        };
        let mut lines = vec![header];
        if self.shown.is_empty() {
            lines.push(Line::styled(format!("  {}", self.none), theme::MUTED));
            return lines;
        }
        let rows = self.shown.len().min(MAX_PICKER_ROWS);
        let scroll = self.pick.saturating_sub(rows - 1);
        let shown = self.shown.iter().enumerate().skip(scroll).take(rows);
        lines.extend(shown.map(|(i, &entry)| {
            let Entry { label, detail, .. } = &self.entries[entry];
            // The detail shows whole while the label keeps a few columns.
            let room = width.saturating_sub(2);
            let (label, detail) = if detail.width() + MIN_LABEL_COLS <= room {
                (truncate(label, room - detail.width()), detail.as_str())
            } else {
                (truncate(label, room), "")
            };
            choice(&label, detail, i == self.pick, width)
        }));
        lines
    }
}

/// How long ago `timestamp` was at `now`, both in seconds.
fn age(timestamp: u64, now: u64) -> String {
    match now.saturating_sub(timestamp) {
        secs if secs < 60 => "just now".to_owned(),
        secs if secs < 3_600 => format!("{}m ago", secs / 60),
        secs if secs < 86_400 => format!("{}h ago", secs / 3_600),
        secs if secs < 86_400 * 30 => format!("{}d ago", secs / 86_400),
        secs => format!("{}mo ago", secs / (86_400 * 30)),
    }
}
