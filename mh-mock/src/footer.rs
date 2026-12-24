// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The bottom of the screen, as in harness: what the agent does while it
//! works, the prompt between two rules, and the status line.

use std::time::Duration;

use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Position, Rect};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::theme;

pub const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];

const PROMPT: &str = "❯ ";
const HINT: &str = "Type a message…";

/// The made-up model, thinking effort and context of the status line.
const MODEL: &str = "claude-sonnet-4-5";
const EFFORT: &str = "medium";
const EFFORT_FILLED: usize = 2;
const EFFORT_CELLS: usize = 5;
const CONTEXT: &str = "18.2k/200k context";

/// Characters of the band moving across the activity.
const SHIMMER_WIDTH: usize = 2;

/// Least columns between the two sides of the status line.
const STATUS_GAP: usize = 2;

/// Rows of the rules, the prompt and the status line.
const FIXED_ROWS: u16 = 4;

/// What the agent does while it works, and for how long it did.
#[derive(Debug, Clone, Copy)]
pub struct Activity {
    /// `Running` while a tool runs, `Working` otherwise.
    pub label: &'static str,
    pub elapsed: Duration,
}

/// The footer as the next draw shows it.
#[derive(Debug)]
pub struct Footer<'a> {
    pub input: &'a str,
    pub activity: Option<Activity>,
    /// The frame of [`SPINNER`].
    pub frame: usize,
    /// Whether the prompt has the cursor.
    pub cursor: bool,
    /// The working folder, at the right of the status line when idle.
    pub folder: &'a str,
}

impl Footer<'_> {
    /// Rows it takes: a blank row on each side of the activity.
    pub fn height(&self) -> u16 {
        FIXED_ROWS + if self.activity.is_some() { 3 } else { 0 }
    }

    /// Draw it in `area`, and return where the prompt is.
    pub fn render(&self, frame: &mut Frame, area: Rect) -> Rect {
        use Constraint::Length;
        let [activity, top, editor, bottom, status] = Layout::vertical([
            Length(self.height() - FIXED_ROWS),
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
        let rule = Line::styled("─".repeat(usize::from(area.width)), border);
        frame.render_widget(rule.clone(), top);
        frame.render_widget(rule, bottom);
        self.render_editor(frame, editor);
        frame.render_widget(self.status_line(usize::from(area.width)), status);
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

    fn render_editor(&self, frame: &mut Frame, area: Rect) {
        let text = if self.input.is_empty() {
            Span::styled(HINT, theme::MUTED)
        } else {
            Span::raw(self.input.to_owned())
        };
        frame.render_widget(
            Line::from(vec![Span::styled(PROMPT, theme::PROMPT), text]),
            area,
        );
        if self.cursor {
            let x = (PROMPT.width() + self.input.width())
                .min(usize::from(area.width).saturating_sub(1));
            frame.set_cursor_position(Position::new(area.x + x as u16, area.y));
        }
    }

    /// The model, its effort and the context on the left; on the right the
    /// keys while busy, else the folder, as much as fits.
    fn status_line(&self, width: usize) -> Line<'static> {
        let mut left = vec![
            Span::raw(format!("{MODEL} ")),
            Span::styled("▰".repeat(EFFORT_FILLED), theme::ACCENT),
            Span::styled("▱".repeat(EFFORT_CELLS - EFFORT_FILLED), theme::BORDER_IDLE),
            Span::styled(format!(" {EFFORT} · {CONTEXT}"), theme::MUTED),
        ];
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
