// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The right pane: every turn of the session, with its tool calls under
//! it.

use std::collections::HashSet;

use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use mh_core::tools::EDIT_TOOL;

use crate::model::{Node, Output, Status, Step, Turn};
use crate::text::truncate;
use crate::theme;

/// Columns of the pane, its border included.
pub const WIDTH: u16 = 33;

/// A row of the pane, and the node a click on it goes to.
#[derive(Debug)]
pub struct TreeRow {
    pub line: Line<'static>,
    pub node: Node,
}

/// The rows of `session` in `width` columns, without the steps of the
/// turns in `folded`, and `spinner` as the mark of the calls that run.
pub fn rows(session: &[Turn], folded: &HashSet<usize>, width: u16, spinner: &str) -> Vec<TreeRow> {
    let width = usize::from(width);
    let mut rows = Vec::new();
    for (turn, t) in session.iter().enumerate() {
        let fold = if folded.contains(&turn) {
            "▸ "
        } else {
            "▾ "
        };
        let number = format!("{} ", turn + 1);
        let room = width.saturating_sub(fold.width() + number.width());
        let title = t.prompt.lines().next().unwrap_or_default();
        rows.push(TreeRow {
            line: Line::from(vec![
                Span::styled(fold, theme::MUTED),
                Span::styled(number, theme::ACCENT),
                Span::raw(truncate(title, room).into_owned()),
            ]),
            node: Node { turn, step: None },
        });
        if folded.contains(&turn) {
            continue;
        }
        let steps: Vec<_> = t
            .steps
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.tools().is_empty())
            .collect();
        for (i, &(step, s)) in steps.iter().enumerate() {
            let branch = if i + 1 == steps.len() {
                "  └ "
            } else {
                "  ├ "
            };
            rows.push(TreeRow {
                line: step_line(s, branch, width, spinner),
                node: Node {
                    turn,
                    step: Some(step),
                },
            });
        }
    }
    rows
}

/// `step` after `branch`, with its mark at the right end.
fn step_line(step: &Step, branch: &'static str, width: usize, spinner: &str) -> Line<'static> {
    let (mark, mark_style) = theme::mark(step.status(), spinner);
    let (name, detail) = match step {
        Step::Tool(tool) => (tool.name.clone(), short_detail(&tool.name, &tool.detail)),
        _ => step.label(),
    };
    let detail = match step {
        Step::Tool(tool) if tool.name == EDIT_TOOL && tool.status == Status::Done => {
            format!("{detail} {}", diff_size(&tool.output))
        }
        _ => detail,
    };
    // The branch, then the label, a space and the mark.
    let room = width.saturating_sub(branch.width() + 1 + mark.width());
    let name = truncate(&name, room).into_owned();
    let detail = truncate(&detail, room.saturating_sub(name.width() + 1)).into_owned();
    let used = name.width() + 1 + detail.width();
    Line::from(vec![
        Span::styled(branch, theme::MUTED),
        Span::styled(name, theme::TOOL),
        Span::raw(" "),
        Span::styled(detail, theme::TOOL_ARG),
        Span::raw(" ".repeat(room.saturating_sub(used) + 1)),
        Span::styled(mark, mark_style),
    ])
}

/// What a call of `name` works on, with only the file name of a path.
fn short_detail(name: &str, detail: &str) -> String {
    match name {
        "read" | "write" | "edit" => detail.rsplit('/').next().unwrap_or(detail).to_owned(),
        _ => detail.to_owned(),
    }
}

/// The lines a diff adds and removes, as `+3 −5`.
fn diff_size(output: &[Output]) -> String {
    let count = |sign| {
        output
            .iter()
            .filter(|line| matches!(line, Output::Diff(_, s, _) if *s == sign))
            .count()
    };
    format!("+{} −{}", count('+'), count('-'))
}
