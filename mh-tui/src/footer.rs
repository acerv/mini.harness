// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The bottom of the screen, as in harness: what the agent does while it
//! works, the messages waiting for it, the prompt between two rules, and
//! the status line.

use std::fmt;
use std::time::Duration;

use mh_core::Thinking;
use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::text::{Line, Span};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::text::truncate;
use crate::theme;

pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

const PROMPT: &str = "❯ ";
const HINT: &str = "Type a message…";
const BUSY_HINT: &str = "Type a message to send while the agent works…";

/// Cells of the thinking effort gauge: one per level above off.
const EFFORT_CELLS: usize = Thinking::ALL.len() - 2;

/// Percent of the size to compact at from which the context shows in the
/// warning color.
const NEAR_COMPACT_PERCENT: u64 = 80;

/// Characters of the band moving across the activity.
const SHIMMER_WIDTH: usize = 2;

/// Least columns between the two sides of the status line.
const STATUS_GAP: usize = 2;

/// Rows of the rules, the prompt and the status line.
const FIXED_ROWS: u16 = 4;

/// Most messages waiting for the agent that show.
const MAX_QUEUED_ROWS: usize = 3;

/// What the agent does while it works, and for how long it did.
#[derive(Debug, Clone, Copy)]
pub struct Activity {
    /// `Thinking`, `Running` or `Working`.
    pub label: &'static str,
    pub elapsed: Duration,
}

/// The footer as the next draw shows it.
#[derive(Debug)]
pub struct Footer<'a> {
    pub input: &'a str,
    pub activity: Option<Activity>,
    /// Messages sent while the agent works, waiting for it.
    pub queued: &'a [String],
    /// The frame of [`SPINNER`].
    pub frame: usize,
    /// Whether the prompt has the cursor.
    pub cursor: bool,
    pub model: &'a str,
    pub thinking: Thinking,
    /// Tokens the last request sent, and the size to compact at.
    pub context: u64,
    pub compact_at: Option<u64>,
    /// The working folder, at the right of the status line when idle.
    pub folder: &'a str,
}

impl Footer<'_> {
    /// Rows it takes: a blank row on each side of the activity.
    pub fn height(&self) -> u16 {
        let activity = if self.activity.is_some() { 3 } else { 0 };
        FIXED_ROWS + activity + self.queued_rows() as u16
    }

    fn queued_rows(&self) -> usize {
        self.queued.len().min(MAX_QUEUED_ROWS)
    }

    /// Draw it in `area`, and return where the prompt is.
    pub fn render(&self, frame: &mut Frame, area: Rect) -> Rect {
        use Constraint::Length;
        let activity_rows = if self.activity.is_some() { 3 } else { 0 };
        let [activity, queued, top, editor, bottom, status] = Layout::vertical([
            Length(activity_rows),
            Length(self.queued_rows() as u16),
            Length(1),
            Length(1),
            Length(1),
            Length(1),
        ])
        .areas(area);
        let border = if let Some(a) = self.activity {
            let row = Rect {
                y: activity.y + 1,
                height: 1,
                ..activity
            };
            frame.render_widget(self.activity_line(a), row);
            theme::BORDER_BUSY
        } else {
            theme::BORDER_IDLE
        };
        let width = usize::from(area.width);
        for (y, text) in (queued.top()..).zip(self.queued) {
            let text = truncate(text.lines().next().unwrap_or_default(), width - 2);
            let line = Line::styled(format!("↳ {text}"), theme::MUTED);
            frame.render_widget(
                line,
                Rect {
                    y,
                    height: 1,
                    ..queued
                },
            );
        }
        let rule = Line::styled("─".repeat(width), border);
        frame.render_widget(rule.clone(), top);
        frame.render_widget(rule, bottom);
        self.render_editor(frame, editor);
        frame.render_widget(self.status_line(width), status);
        editor
    }

    /// The spinner, the activity with a band moving across it, and how
    /// long it took so far.
    fn activity_line(&self, activity: Activity) -> Line<'static> {
        let label = activity.label;
        let end = self.frame.min(label.len());
        let start = self.frame.saturating_sub(SHIMMER_WIDTH).min(end);
        let elapsed = match activity.elapsed.as_secs() {
            0 => String::new(),
            secs => format!(" {secs}s"),
        };
        Line::from(vec![
            Span::styled(format!("{} ", SPINNER[self.frame]), theme::ACCENT),
            Span::raw(&label[..start]),
            Span::styled(&label[start..end], theme::PROMPT),
            Span::raw(&label[end..]),
            Span::styled(format!("…{elapsed}"), theme::MUTED),
        ])
    }

    /// The prompt, scrolled to show its end when it is wider than `area`.
    fn render_editor(&self, frame: &mut Frame, area: Rect) {
        let room = usize::from(area.width).saturating_sub(PROMPT.width() + 1);
        let text = if self.input.is_empty() {
            let hint = if self.activity.is_some() {
                BUSY_HINT
            } else {
                HINT
            };
            Span::styled(hint, theme::MUTED)
        } else {
            Span::raw(tail(self.input, room).to_owned())
        };
        let cursor = PROMPT.width() + text.width().min(room);
        frame.render_widget(
            Line::from(vec![Span::styled(PROMPT, theme::PROMPT), text]),
            area,
        );
        if self.cursor {
            let x = if self.input.is_empty() {
                PROMPT.width()
            } else {
                cursor
            };
            frame.set_cursor_position(Position::new(area.x + x as u16, area.y));
        }
    }

    /// The model, its effort and the context on the left; on the right the
    /// keys while busy, else the folder, as much as fits.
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
        let mut right = match self.activity {
            Some(_) => vec!["esc to cancel", "ctrl+o expand all"],
            None => vec![self.folder],
        };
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

/// The end of `text` that fits in `width` columns.
fn tail(text: &str, width: usize) -> &str {
    let mut cols = 0;
    for (i, ch) in text.char_indices().rev() {
        cols += ch.width().unwrap_or(0);
        if cols > width {
            return &text[i + ch.len_utf8()..];
        }
    }
    text
}

/// `thinking` as a gauge filled by effort, then its name; only the name
/// for the default of the provider, whose effort is unknown.
fn effort_spans(thinking: Thinking) -> Vec<Span<'static>> {
    let name = Span::styled(thinking.as_str(), theme::MUTED);
    let level = Thinking::ALL.iter().position(|&t| t == thinking);
    let Some(filled) = level.and_then(|level| level.checked_sub(1)) else {
        return vec![name];
    };
    vec![
        Span::styled("▰".repeat(filled), theme::ACCENT),
        Span::styled("▱".repeat(EFFORT_CELLS - filled), theme::BORDER_IDLE),
        Span::raw(" "),
        name,
    ]
}

/// A count of tokens, in thousands or millions past them: `12.3K`.
struct Tokens(u64);

impl fmt::Display for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (tenth_unit, suffix) = if self.0 >= 1_000_000 {
            (100_000, 'M')
        } else if self.0 >= 1_000 {
            (100, 'K')
        } else {
            return write!(f, "{}", self.0);
        };
        let tenths = self.0 / tenth_unit;
        let (whole, frac) = (tenths / 10, tenths % 10);
        if frac == 0 {
            write!(f, "{whole}{suffix}")
        } else {
            write!(f, "{whole}.{frac}{suffix}")
        }
    }
}

/// The working folder, with `~` for the home folder.
pub fn folder() -> String {
    let Ok(cwd) = std::env::current_dir() else {
        return String::new();
    };
    let home = std::env::var_os("HOME").map(std::path::PathBuf::from);
    match home.and_then(|home| cwd.strip_prefix(home).ok().map(|p| p.to_owned())) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => cwd.display().to_string(),
    }
}
