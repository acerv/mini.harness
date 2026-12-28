// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The bottom of the screen, as in harness: what the agent does while it
//! works, the messages waiting for it, the prompt between two rules, and
//! the status line.

use std::time::Duration;

use mh_core::Thinking;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::style::{Modifier, Style};
use ratatui::text::{Line, Span, Text};
use unicode_width::UnicodeWidthStr;

use crate::ask::Ask;
use crate::complete::Completion;
use crate::input::Input;
use crate::picker::Picker;
use crate::search::Search;
use crate::text::{Tokens, tilde, truncate};
use crate::theme;
use crate::transcript::format_elapsed;

pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

const PROMPT: &str = "❯ ";

/// What marks the choice picked in a list.
const PICK_MARK: &str = "❯ ";
const HINT: &str = "Type a message…";
const BUSY_HINT: &str = "Type a message to send while the agent works…";

const PLAN_HINT: &str = "Describe what to plan… (shift+tab to leave plan mode)";

const SEARCH_HINT: &str = "Search the conversation…";

/// Cells of the wave of the thinking effort: one per level above off.
const EFFORT_CELLS: usize = Thinking::ALL.len() - 2;

/// Percent of the size to compact at from which the context shows in the
/// warning color.
const NEAR_COMPACT_PERCENT: u64 = 80;

/// Characters of the band moving across the activity.
const SHIMMER_WIDTH: usize = 2;

/// Least columns between the two sides of the status line.
const STATUS_GAP: usize = 2;

/// Rows of the rules and the status line.
const FIXED_ROWS: u16 = 3;

/// Most rows of the prompt that show.
const MAX_EDITOR_ROWS: usize = 8;

/// Most messages waiting for the agent that show.
const MAX_QUEUED_ROWS: usize = 3;

/// What the agent does while it works, and for how long it did.
#[derive(Debug, Clone, Copy)]
pub struct Activity {
    /// `Thinking`, `Running` or `Working`.
    pub label: &'static str,
    pub elapsed: Duration,
    /// Tokens the model wrote so far.
    pub tokens: u64,
}

/// The footer as the next draw shows it.
#[derive(Debug)]
pub struct Footer<'a> {
    pub input: &'a Input,
    /// The question waiting for an answer, which takes the prompt.
    pub ask: Option<&'a Ask>,
    /// The list to pick in, which takes the keys.
    pub picker: Option<&'a Picker>,
    /// What completes the prompt.
    pub completion: &'a Completion,
    /// The search in the conversation, which takes the prompt.
    pub search: Option<&'a Search>,
    pub activity: Option<Activity>,
    /// Messages sent while the agent works, waiting for it.
    pub queued: &'a [String],
    /// The frame of [`SPINNER`].
    pub frame: usize,
    /// Whether the prompt has the cursor.
    pub cursor: bool,
    /// Whether the agent only plans.
    pub plan: bool,
    pub model: &'a str,
    pub thinking: Thinking,
    /// Tokens the last request sent, and the size to compact at.
    pub context: u64,
    pub compact_at: Option<u64>,
    /// Whether the tools run in the sandbox.
    pub sandbox: bool,
    /// The working folder, at the right of the status line when idle.
    pub folder: &'a str,
    /// What the status line tells for a while, at the end of its left side.
    pub message: Option<&'static str>,
}

impl Footer<'_> {
    /// Rows it takes in `width` columns: a blank row on each side of the
    /// activity.
    pub fn height(&self, width: u16) -> u16 {
        let activity = if self.activity.is_some() { 3 } else { 0 };
        let rows = self.panel(width).len() + self.editor_rows(width) + self.completion_rows();
        FIXED_ROWS + activity + rows as u16
    }

    /// Rows of the completion list, which shows under the prompt but for
    /// an answer or a list to pick in.
    fn completion_rows(&self) -> usize {
        if self.ask.is_some() || self.picker.is_some() || self.search.is_some() {
            0
        } else {
            self.completion.rows()
        }
    }

    fn editor_rows(&self, width: u16) -> usize {
        let rows = self.editor().0.layout(editor_width(width)).rows.len();
        rows.clamp(1, MAX_EDITOR_ROWS)
    }

    /// What the top rule names, and its style: the search, a command for
    /// the shell, or plan mode.
    fn mode(&self) -> Option<(&'static str, Style)> {
        if self.search.is_some() {
            Some((" search ", theme::ACCENT))
        } else if self.ask.is_none() && self.input.text().trim_start().starts_with('!') {
            Some((" shell ", theme::WARN))
        } else if self.plan {
            Some((" plan ", theme::PLAN))
        } else {
            None
        }
    }

    /// What the prompt edits, and what it shows while empty.
    fn editor(&self) -> (&Input, &'static str) {
        if let Some(search) = self.search {
            return (&search.query, SEARCH_HINT);
        }
        match self.ask {
            Some(ask) => (&ask.answer, ask.hint()),
            None if self.activity.is_some() => (self.input, BUSY_HINT),
            None if self.plan => (self.input, PLAN_HINT),
            None => (self.input, HINT),
        }
    }

    /// The lines over the prompt: the messages waiting for the agent, then
    /// its question, or the list to pick in.
    fn panel(&self, width: u16) -> Vec<Line<'static>> {
        let width = usize::from(width);
        let mut lines: Vec<Line> = self
            .queued
            .iter()
            .take(MAX_QUEUED_ROWS)
            .map(|text| {
                let text = truncate(
                    text.lines().next().unwrap_or_default(),
                    width.saturating_sub(2),
                );
                Line::styled(format!("↳ {text}"), theme::MUTED)
            })
            .collect();
        if let Some(ask) = self.ask {
            lines.extend(ask.lines(width));
        }
        if let Some(picker) = self.picker {
            lines.extend(picker.lines(width));
        }
        lines
    }

    /// Draw it in `area`, and return where the prompt is.
    pub fn render(&self, frame: &mut Frame, area: Rect) -> Rect {
        use Constraint::Length;
        let activity_rows = if self.activity.is_some() { 3 } else { 0 };
        let panel = self.panel(area.width);
        let [activity, above, top, editor, bottom, below, status] = Layout::vertical([
            Length(activity_rows),
            Length(panel.len() as u16),
            Length(1),
            Length(self.editor_rows(area.width) as u16),
            Length(1),
            Length(self.completion_rows() as u16),
            Length(1),
        ])
        .areas(area);
        let border = if let Some(a) = self.activity {
            if activity.height >= 2 {
                let row = Rect {
                    y: activity.y + 1,
                    height: 1,
                    ..activity
                };
                frame.render_widget(self.activity_line(a), row);
            }
            theme::BORDER_BUSY
        } else if let Some((_, style)) = self.mode() {
            style
        } else {
            theme::BORDER_IDLE
        };
        let width = usize::from(area.width);
        frame.render_widget(Text::from(panel), above);
        if below.height > 0 {
            frame.render_widget(Text::from(self.completion.lines(width)), below);
        }
        let rule = Line::styled("─".repeat(width), border);
        frame.render_widget(rule.clone(), bottom);
        match self.mode() {
            Some((label, style)) => {
                let label = vec![
                    Span::styled("──", border),
                    Span::styled(label, style.add_modifier(Modifier::BOLD)),
                    Span::styled("─".repeat(width.saturating_sub(label.len() + 2)), border),
                ];
                frame.render_widget(Line::from(label), top);
            }
            None => frame.render_widget(rule, top),
        }
        self.render_editor(frame, editor);
        frame.render_widget(self.status_line(width), status);
        editor
    }

    /// The spinner, the activity with a band moving across it, how long
    /// it took and the tokens the model wrote so far.
    fn activity_line(&self, activity: Activity) -> Line<'static> {
        let label = activity.label;
        let end = self.frame.min(label.len());
        let start = self.frame.saturating_sub(SHIMMER_WIDTH).min(end);
        let mut elapsed = match format_elapsed(activity.elapsed) {
            secs if secs.is_empty() => secs,
            secs => format!(" {secs}"),
        };
        if activity.tokens > 0 {
            elapsed.push_str(&format!(" · ↓ {} tokens", Tokens(activity.tokens)));
        }
        Line::from(vec![
            Span::styled(format!("{} ", SPINNER[self.frame]), theme::ACCENT),
            Span::raw(&label[..start]),
            Span::styled(&label[start..end], theme::PROMPT),
            Span::raw(&label[end..]),
            Span::styled(format!("…{elapsed}"), theme::MUTED),
        ])
    }

    /// The prompt in `area`, scrolled to show the cursor.
    fn render_editor(&self, frame: &mut Frame, area: Rect) {
        let prompt = Span::styled(PROMPT, theme::PROMPT);
        let (input, hint) = self.editor();
        if input.is_empty() {
            let line = Line::from(vec![prompt, Span::styled(hint, theme::MUTED)]);
            frame.render_widget(line, area);
            self.set_cursor(frame, area, 0, 0);
            return;
        }
        let layout = input.layout(editor_width(area.width));
        let shown = usize::from(area.height);
        let scroll = layout.cursor_row.saturating_sub(shown.saturating_sub(1));
        for (i, (y, text)) in (area.top()..area.bottom())
            .zip(&layout.rows[scroll..])
            .enumerate()
        {
            let prefix = if scroll + i == 0 {
                prompt.clone()
            } else {
                Span::raw(" ".repeat(PROMPT.width()))
            };
            let row = Rect {
                y,
                height: 1,
                ..area
            };
            frame.render_widget(Line::from(vec![prefix, Span::raw(text.as_str())]), row);
        }
        self.set_cursor(frame, area, layout.cursor_row - scroll, layout.cursor_col);
    }

    /// Put the cursor, when the prompt has it, at `row` and `col` of the
    /// text in `area`.
    fn set_cursor(&self, frame: &mut Frame, area: Rect, row: usize, col: usize) {
        if self.cursor {
            let x = area.x + (PROMPT.width() + col) as u16;
            let y = area.y + row as u16;
            frame.set_cursor_position(Position::new(x.min(area.right().saturating_sub(1)), y));
        }
    }

    /// The model, its effort, the context, the sandbox and the message on
    /// the left; on the right the keys while busy, else the folder, as
    /// much as fits.
    fn status_line(&self, width: usize) -> Line<'static> {
        let mut left = vec![Span::raw(format!("{} ", self.model))];
        left.extend(effort_spans(self.thinking));
        let (text, near) = match self.compact_at.filter(|&limit| limit > 0) {
            Some(limit) => (
                format!(" · {}/{} context", Tokens(self.context), Tokens(limit)),
                self.context.saturating_mul(100) >= limit.saturating_mul(NEAR_COMPACT_PERCENT),
            ),
            None => (format!(" · {} context", Tokens(self.context)), false),
        };
        left.push(Span::styled(
            text,
            if near { theme::WARN } else { theme::MUTED },
        ));
        if self.sandbox {
            left.push(Span::styled(" · sandbox", theme::MUTED));
        }
        if let Some(message) = self.message {
            left.push(Span::styled(" · ", theme::MUTED));
            left.push(Span::styled(message, theme::ACCENT));
        }
        let found = self.search.map(Search::status);
        let mut right = match (&found, self.activity) {
            (Some(found), _) => vec![found.as_str(), "↑↓ to move", "esc to close"],
            (None, Some(_)) => vec!["esc to cancel", "ctrl+o expand all"],
            (None, None) => vec![self.folder],
        };
        right.retain(|text| !text.is_empty());
        let left_width: usize = left.iter().map(Span::width).sum();
        let mut text = right.join(" · ");
        while !right.is_empty() && left_width + STATUS_GAP + text.width() > width {
            right.pop();
            text = right.join(" · ");
        }
        if !text.is_empty() {
            let gap = width - left_width - text.width();
            left.push(Span::raw(" ".repeat(gap)));
            left.push(Span::styled(text, theme::MUTED));
        }
        Line::from(left)
    }
}

/// `label` as a choice of a list in `width` columns, marked when picked,
/// then its `detail` as much as fits.
pub fn choice(label: &str, detail: &str, picked: bool, width: usize) -> Line<'static> {
    let room = width.saturating_sub(PICK_MARK.width());
    let label = truncate(label, room).into_owned();
    let detail = truncate(detail, room.saturating_sub(label.width())).into_owned();
    let (mark, style) = if picked {
        (Span::styled(PICK_MARK, theme::PROMPT), theme::ACCENT)
    } else {
        (Span::raw(" ".repeat(PICK_MARK.width())), theme::MUTED)
    };
    Line::from(vec![
        mark,
        Span::styled(label, style),
        Span::styled(detail, theme::MUTED),
    ])
}

/// Columns of the text of the prompt in `width`.
fn editor_width(width: u16) -> usize {
    usize::from(width).saturating_sub(PROMPT.width()).max(1)
}

/// `thinking` as a brain wave, flat when off and longer with the effort,
/// then its name; only the name for the default of the provider, whose
/// effort is unknown.
fn effort_spans(thinking: Thinking) -> Vec<Span<'static>> {
    let name = Span::styled(thinking.as_str(), theme::MUTED);
    let level = Thinking::ALL.iter().position(|&t| t == thinking);
    let Some(waves) = level.and_then(|level| level.checked_sub(1)) else {
        return vec![name];
    };
    vec![
        Span::styled("∿".repeat(waves), theme::effort(thinking)),
        Span::styled("─".repeat(EFFORT_CELLS - waves), theme::BORDER_IDLE),
        Span::raw(" "),
        name,
    ]
}

/// The working folder, with `~` for the home folder.
pub fn folder() -> String {
    std::env::current_dir().map_or_else(|_| String::new(), |cwd| tilde(&cwd))
}
