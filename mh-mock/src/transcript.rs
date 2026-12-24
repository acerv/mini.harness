// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The left pane: the whole session, each tool call cropped to its first
//! lines until it is expanded.

use std::collections::HashSet;
use std::time::Duration;

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::session::{Block, Node, Output, Status, Step, Tool, Turn};
use crate::text::wrap;
use crate::theme;

/// Lines of a result shown until it is expanded.
pub const CROP_LINES: usize = 15;

/// What joins the first line of a result to its call, and the indent of
/// the others.
const JOINT: &str = "  ⎿ ";
const INDENT: &str = "    ";

/// What a group indents its tool calls by.
const GROUP_INDENT: &str = "  ";

/// Shortest run of a tool that shows how long it took.
const MIN_SHOWN_ELAPSED: Duration = Duration::from_secs(1);

/// A row of the pane.
#[derive(Debug)]
pub struct Row {
    pub line: Line<'static>,
    /// The block a click on it expands or crops, if it can.
    pub block: Option<Block>,
    /// The node of the tree that starts here.
    pub node: Option<Node>,
}

impl Row {
    /// Its text, without styles.
    pub fn text(&self) -> String {
        self.line.spans.iter().map(|s| s.content.as_ref()).collect()
    }
}

/// The rows of `session` in `width` columns, with the blocks in
/// `expanded` whole, and `spinner` as the mark of the calls that run.
pub fn rows(session: &[Turn], expanded: &HashSet<Block>, width: u16, spinner: &str) -> Vec<Row> {
    let mut rows = Rows {
        rows: Vec::new(),
        width: usize::from(width),
        expanded,
        spinner,
    };
    for (turn, t) in session.iter().enumerate() {
        rows.prompt(turn, &t.prompt);
        for (step, s) in t.steps.iter().enumerate() {
            rows.step(
                Block {
                    turn,
                    step,
                    sub: None,
                },
                s,
            );
        }
    }
    rows.rows
}

struct Rows<'a> {
    rows: Vec<Row>,
    width: usize,
    expanded: &'a HashSet<Block>,
    spinner: &'a str,
}

impl Rows<'_> {
    fn push(&mut self, line: Line<'static>, block: Option<Block>) {
        self.rows.push(Row {
            line,
            block,
            node: None,
        });
    }

    /// `text` after `prefix`, in as many rows as it takes: the rows after
    /// the first are indented as wide as `prefix`.
    fn wrapped(
        &mut self,
        prefix: Vec<Span<'static>>,
        text: &str,
        style: Style,
        line_style: Style,
        block: Option<Block>,
    ) {
        let indent: usize = prefix.iter().map(Span::width).sum();
        let mut prefix = Some(prefix);
        for row in wrap(text, self.width.saturating_sub(indent)) {
            let mut spans = prefix
                .take()
                .unwrap_or_else(|| vec![Span::raw(" ".repeat(indent))]);
            spans.push(Span::styled(row.to_owned(), style));
            self.push(Line::from(spans).style(line_style), block);
        }
    }

    fn prompt(&mut self, turn: usize, prompt: &str) {
        let start = self.rows.len();
        for line in prompt.split('\n') {
            self.wrapped(vec![Span::raw(" ")], line, Style::new(), theme::USER, None);
        }
        self.rows[start].node = Some(Node { turn, step: None });
        self.push(Line::default(), None);
    }

    fn step(&mut self, block: Block, step: &Step) {
        let start = self.rows.len();
        match step {
            Step::Thought(elapsed) => {
                let text = match format_elapsed(*elapsed) {
                    secs if secs.is_empty() => "∴ Thought".to_owned(),
                    secs => format!("∴ Thought for {secs}"),
                };
                self.push(Line::styled(text, theme::THOUGHT), None);
            }
            Step::Text(text) => {
                for line in text.split('\n') {
                    self.wrapped(Vec::new(), line, Style::new(), Style::new(), None);
                }
            }
            Step::Tool(tool) => self.tool(tool, block, None, ""),
            Step::Group(tools) => {
                let (name, detail) = step.label();
                let elapsed = tools.iter().map(|t| t.elapsed).sum();
                self.header(step.status(), &name, &detail, elapsed, "", Some(block));
                if self.expanded.contains(&block) {
                    for (i, tool) in tools.iter().enumerate() {
                        let sub = Block {
                            sub: Some(i),
                            ..block
                        };
                        self.tool(tool, sub, Some(block), GROUP_INDENT);
                    }
                }
            }
        }
        if !step.tools().is_empty() {
            self.rows[start].node = Some(Node {
                turn: block.turn,
                step: Some(block.step),
            });
        }
        self.push(Line::default(), None);
    }

    /// The call of `tool` and the start of its result, or all of it when
    /// `id` is expanded. A click on its rows goes to `id` when it can
    /// expand, else to the group it is in, if any.
    fn tool(&mut self, tool: &Tool, id: Block, group: Option<Block>, indent: &'static str) {
        let block = if expandable(tool) { Some(id) } else { group };
        self.header(
            tool.status,
            &tool.name,
            &tool.detail,
            tool.elapsed,
            indent,
            block,
        );
        let shown = if self.expanded.contains(&id) {
            tool.output.len()
        } else {
            tool.output.len().min(CROP_LINES)
        };
        let number_width = tool
            .output
            .iter()
            .filter_map(|line| match line {
                Output::Diff(n, ..) => Some(n.to_string().len()),
                Output::Text(_) => None,
            })
            .max()
            .unwrap_or(0);
        for (i, line) in tool.output[..shown].iter().enumerate() {
            let joint = if i == 0 { JOINT } else { INDENT };
            let mut prefix = vec![Span::styled(format!("{indent}{joint}"), theme::MUTED)];
            match line {
                Output::Text(text) => {
                    self.wrapped(prefix, text, theme::OUTPUT, Style::new(), block);
                }
                Output::Diff(number, sign, text) => {
                    let (style, line_style) = match sign {
                        '+' => (theme::ADD, theme::ADD_LINE),
                        '-' => (theme::REMOVE, theme::REMOVE_LINE),
                        _ => (theme::MUTED, Style::new()),
                    };
                    prefix.push(Span::styled(
                        format!("{number:>number_width$} "),
                        theme::MUTED,
                    ));
                    prefix.push(Span::styled(sign.to_string(), style));
                    self.wrapped(prefix, text, Style::new(), line_style, block);
                }
            }
        }
        let hidden = tool.output.len() - shown;
        if hidden > 0 {
            let text = format!("{indent}{INDENT}… +{hidden} lines");
            self.push(Line::styled(text, theme::MUTED), block);
        }
    }

    /// The mark of how a call ended, its name, what it works on, and how
    /// long it took, in one row.
    fn header(
        &mut self,
        status: Status,
        name: &str,
        detail: &str,
        elapsed: Duration,
        indent: &'static str,
        block: Option<Block>,
    ) {
        let (mark, style) = theme::mark(status, self.spinner);
        let mut spans = vec![
            Span::raw(indent),
            Span::styled(mark, style),
            Span::raw(" "),
            Span::styled(name.to_owned(), theme::TOOL),
            Span::raw(" "),
            Span::styled(detail.to_owned(), theme::TOOL_ARG),
        ];
        if status != Status::Running && elapsed >= MIN_SHOWN_ELAPSED {
            let text = format!(" · {}", format_elapsed(elapsed));
            spans.push(Span::styled(text, theme::MUTED));
        }
        self.push(Line::from(spans), block);
    }
}

/// Whether the result of `tool` has more lines than show until it is
/// expanded.
pub fn expandable(tool: &Tool) -> bool {
    tool.output.len() > CROP_LINES
}

/// `elapsed` in seconds, or minutes and seconds, empty under a second.
fn format_elapsed(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        0 => String::new(),
        secs @ 1..60 => format!("{secs}s"),
        secs => format!("{}m{:02}s", secs / 60, secs % 60),
    }
}
