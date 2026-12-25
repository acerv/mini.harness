// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The right pane: every turn of the session, with its tool calls under
//! it.

use std::collections::HashSet;
use std::ops::Range;

use mh_cli::{printable, short_id};
use ratatui::style::Style;
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use mh_core::tools::{EDIT_TOOL, Todo, TodoStatus};

use crate::model::{Conversation, Node, Output, Status, Step, Tool};
use crate::text::truncate;
use crate::theme;

/// Columns of the pane, its border included.
pub const WIDTH: u16 = 33;

/// What the pane shows before the first prompt.
pub const EMPTY: &str = "History empty";

/// Columns of the narrowest screen that shows the pane.
pub const MIN_SCREEN_WIDTH: u16 = 90;

/// Most items of the plan shown at the top of the pane.
pub const MAX_PLAN_ITEMS: usize = 6;

/// A row of the pane, and the node a click on it goes to, if any.
#[derive(Debug)]
pub struct TreeRow {
    pub line: Line<'static>,
    pub node: Option<Node>,
}

/// The rows of `conversation` in `width` columns, without the steps of
/// the turns in `folded`, and `spinner` as the mark of the calls that run.
/// The turns of a fork follow a row telling the session it copied.
pub fn rows(
    conversation: &Conversation,
    folded: &HashSet<usize>,
    width: u16,
    spinner: &str,
) -> Vec<TreeRow> {
    let width = usize::from(width);
    let turns = &conversation.turns;
    let fork_row = |turn: usize| {
        let fork = conversation
            .fork
            .as_ref()
            .filter(|f| f.turn.min(turns.len()) == turn)?;
        let text = format!("fork of {}", short_id(&fork.from));
        let line = Line::from(vec![
            Span::styled("⑂ ", theme::ACCENT),
            Span::styled(
                truncate(&text, width.saturating_sub(2)).into_owned(),
                theme::MUTED,
            ),
        ]);
        Some(TreeRow { line, node: None })
    };
    let mut rows = Vec::new();
    for (turn, t) in turns.iter().enumerate() {
        rows.extend(fork_row(turn));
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
            node: Some(Node { turn, step: None }),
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
            let last = i + 1 == steps.len();
            let node = Some(Node {
                turn,
                step: Some(step),
            });
            let (name, detail) = match s {
                Step::Tool(tool) => label(tool),
                _ => s.label(),
            };
            let branch = if last { "  └ " } else { "  ├ " };
            rows.push(TreeRow {
                line: line(branch, s.status(), name, detail, width, spinner),
                node,
            });
            // The calls of a subagent, under its task.
            let calls = s.tools().iter().flat_map(|t| &t.calls);
            let count = calls.clone().count();
            for (j, call) in calls.enumerate() {
                let branch = match (last, j + 1 == count) {
                    (false, false) => "  │ ├ ",
                    (false, true) => "  │ └ ",
                    (true, false) => "    ├ ",
                    (true, true) => "    └ ",
                };
                let (name, detail) = label(call);
                rows.push(TreeRow {
                    line: line(branch, call.status, name, detail, width, spinner),
                    node,
                });
            }
        }
    }
    rows.extend(fork_row(turns.len()));
    rows
}

/// The rows of the thumb of a scrollbar `height` rows high, for `rows`
/// rows scrolled by `scroll`; none when they all show.
pub fn scrollbar(rows: usize, height: usize, scroll: usize) -> Option<Range<usize>> {
    let max = rows
        .checked_sub(height)
        .filter(|&max| max > 0 && height > 0)?;
    let len = (height * height / rows).max(1);
    let top = (height - len) * scroll.min(max) / max;
    Some(top..top + len)
}

/// The name of `tool` and what it works on, shortened: the file name of a
/// path, and the size of the diff of an edit.
fn label(tool: &Tool) -> (String, String) {
    let detail = short_detail(&tool.name, &tool.detail);
    let detail = if tool.name == EDIT_TOOL && tool.status == Status::Done {
        format!("{detail} {}", diff_size(&tool.output))
    } else {
        detail
    };
    (tool.name.clone(), detail)
}

/// `name` and `detail` after `branch`, with the mark of `status` at the
/// right end.
fn line(
    branch: &'static str,
    status: Status,
    name: String,
    detail: String,
    width: usize,
    spinner: &str,
) -> Line<'static> {
    let (mark, mark_style) = theme::mark(status, spinner);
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

/// The lines of `plan` at the top of the pane, in `width` columns and at
/// most `height` rows: a header, then the items from the first one left,
/// and a blank line. None once every item is done.
pub fn plan(plan: &[Todo], width: u16, height: usize) -> Vec<Line<'static>> {
    let done = |t: &&Todo| t.status == TodoStatus::Completed;
    let Some(first) = plan.iter().position(|t| !done(&t)) else {
        return Vec::new();
    };
    // The header and the blank line take two rows.
    let room = MAX_PLAN_ITEMS.min(height.saturating_sub(2));
    if room == 0 {
        return Vec::new();
    }
    let count = format!("{}/{}", plan.iter().filter(done).count(), plan.len());
    let header = Line::from(vec![
        Span::styled("Plan ", theme::TOOL),
        Span::styled(count, theme::MUTED),
    ]);
    let start = first.min(plan.len().saturating_sub(room));
    let items = plan[start..].iter().take(room).map(|todo| {
        let (mark, style) = match todo.status {
            TodoStatus::Pending => ("○ ", Style::new()),
            TodoStatus::InProgress => ("◉ ", theme::ACCENT),
            TodoStatus::Completed => ("✓ ", theme::MUTED),
        };
        let text = printable(todo.content.lines().next().unwrap_or_default()).into_owned();
        let text = truncate(&text, usize::from(width).saturating_sub(mark.width()));
        Line::from(vec![
            Span::styled(mark, style),
            Span::styled(text.into_owned(), style),
        ])
    });
    std::iter::once(header)
        .chain(items)
        .chain([Line::default()])
        .collect()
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
