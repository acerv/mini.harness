// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The left pane: the whole conversation, each tool call cropped to its
//! first lines until it is expanded, and the thoughts of the model when
//! asked for.

use std::collections::HashSet;
use std::ops::RangeBounds;
use std::time::Duration;

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use crate::markdown::{self, Hanging};
use crate::model::{Block, Conversation, Node, Output, Status, Step, Thought, Tool};
use crate::text::{Tokens, expand_tabs, wrap_spans};
use crate::theme;

/// Lines of a result shown until it is expanded.
pub const CROP_LINES: usize = 15;

/// Calls of a subagent shown until its task is expanded: the last ones.
pub const CROP_CALLS: usize = 5;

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

/// The rows of `conversation` in `width` columns, with the blocks in
/// `expanded` whole, what the model thought if `thoughts`, its texts
/// rendered through `markdown`, and `spinner` as the mark of what runs.
pub fn rows(
    conversation: &Conversation,
    expanded: &HashSet<Block>,
    thoughts: bool,
    markdown: &mut markdown::Cache,
    width: u16,
    spinner: &str,
) -> Vec<Row> {
    let mut rows = Rows {
        rows: Vec::new(),
        width: usize::from(width),
        expanded,
        markdown,
        spinner,
    };
    for text in &conversation.intro {
        rows.notice(text);
    }
    if !conversation.intro.is_empty() {
        rows.push(Line::default(), None);
    }
    for (turn, t) in conversation.turns.iter().enumerate() {
        rows.prompt(turn, &t.prompt);
        let thoughts = if thoughts { &t.thoughts[..] } else { &[] };
        let mut item = 0;
        for (step, s) in t.steps.iter().enumerate() {
            let block = Block {
                turn,
                step,
                sub: None,
            };
            rows.step(block, s, item, thoughts);
            item += s.items();
        }
        rows.thoughts(thoughts, item.., "", None);
    }
    rows.rows
}

struct Rows<'a> {
    rows: Vec<Row>,
    width: usize,
    expanded: &'a HashSet<Block>,
    markdown: &'a mut markdown::Cache,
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
        let line = Hanging {
            prefix,
            hang: " ".repeat(indent),
            body: vec![Span::styled(expand_tabs(text).into_owned(), style)],
            style: line_style,
        };
        self.hanging(&line, block);
    }

    /// The body of `line` after its prefix, in as many rows as it takes:
    /// the rows after the first start with its hang.
    fn hanging(&mut self, line: &Hanging, block: Option<Block>) {
        let indent: usize = line.prefix.iter().map(Span::width).sum();
        let rows = wrap_spans(&line.body, self.width.saturating_sub(indent));
        for (i, row) in rows.into_iter().enumerate() {
            let mut spans = if i == 0 {
                line.prefix.clone()
            } else {
                vec![Span::raw(line.hang.clone())]
            };
            spans.extend(row);
            self.push(Line::from(spans).style(line.style), block);
        }
    }

    fn notice(&mut self, text: &str) {
        for line in text.split('\n') {
            self.wrapped(Vec::new(), line, theme::MUTED, Style::new(), None);
        }
    }

    fn prompt(&mut self, turn: usize, prompt: &str) {
        let start = self.rows.len();
        if !prompt.is_empty() {
            for line in prompt.split('\n') {
                self.wrapped(vec![Span::raw(" ")], line, Style::new(), theme::USER, None);
            }
            self.push(Line::default(), None);
        }
        if let Some(row) = self.rows.get_mut(start) {
            row.node = Some(Node { turn, step: None });
        }
    }

    /// Those of `thoughts` that were at the items `at` of their turn, as
    /// part of `block`.
    fn thoughts(
        &mut self,
        thoughts: &[Thought],
        at: impl RangeBounds<usize>,
        indent: &'static str,
        block: Option<Block>,
    ) {
        let shown = |t: &&Thought| at.contains(&t.at) && !t.text.trim().is_empty();
        for thought in thoughts.iter().filter(shown) {
            for line in thought.text.trim().split('\n') {
                let prefix = vec![Span::raw(indent)];
                self.wrapped(prefix, line, theme::THOUGHT, Style::new(), block);
            }
            if block.is_none() {
                self.push(Line::default(), None);
            }
        }
    }

    /// `step`, whose first item is `item` in its turn, with those of
    /// `thoughts` that led to it.
    fn step(&mut self, block: Block, step: &Step, item: usize, thoughts: &[Thought]) {
        // Those between the calls of a group are there when it expands.
        let whole = matches!(step, Step::Group(_))
            && step.status() != Status::Running
            && self.expanded.contains(&block);
        let before = if whole { 1 } else { step.items() };
        self.thoughts(thoughts, item..item + before, "", None);
        let start = self.rows.len();
        match step {
            Step::Text(text) => {
                let lines = self
                    .markdown
                    .render(block.turn, block.step, text, self.width);
                for line in lines.iter() {
                    self.hanging(line, None);
                }
            }
            Step::Notice(text) => self.notice(text),
            Step::Tool(tool) => self.tool(tool, block, None, ""),
            Step::Group(tools) => {
                let (name, detail) = step.label();
                let elapsed = tools.iter().map(|t| t.elapsed).sum();
                let block = (step.status() != Status::Running).then_some(block);
                self.header(step.status(), &name, &detail, elapsed, "", block);
                if let Some(group) = block.filter(|_| whole) {
                    for (i, tool) in tools.iter().enumerate() {
                        if i > 0 {
                            let at = item + i;
                            self.thoughts(thoughts, at..=at, GROUP_INDENT, block);
                        }
                        let sub = Block {
                            sub: Some(i),
                            ..group
                        };
                        self.tool(tool, sub, Some(group), GROUP_INDENT);
                    }
                }
            }
        }
        if !step.tools().is_empty()
            && let Some(row) = self.rows.get_mut(start)
        {
            row.node = Some(Node {
                turn: block.turn,
                step: Some(block.step),
            });
        }
        self.push(Line::default(), None);
    }

    /// The call of `tool`, the calls of its subagent, and the start of its
    /// result, or all of them when `id` is expanded; the last lines of its
    /// output while it runs. A click on its rows goes to `id` when it can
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
        let hidden = if self.expanded.contains(&id) {
            0
        } else {
            tool.calls.len().saturating_sub(CROP_CALLS)
        };
        if hidden > 0 {
            let text = format!("{indent}{INDENT}… +{hidden} calls");
            self.push(Line::styled(text, theme::MUTED), block);
        }
        for call in &tool.calls[hidden..] {
            let (name, detail) = (&call.name, &call.detail);
            self.header(call.status, name, detail, call.elapsed, INDENT, block);
        }
        let running = tool.status == Status::Running;
        let live = tool.live().map(|line| Output::Text(line.to_owned()));
        let lines: Vec<&Output> = tool.output.iter().chain(&live).collect();
        let shown = if running {
            &lines[lines.len().saturating_sub(CROP_LINES)..]
        } else if self.expanded.contains(&id) {
            &lines[..]
        } else {
            &lines[..lines.len().min(CROP_LINES)]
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
        for (i, line) in shown.iter().enumerate() {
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
        let hidden = lines.len() - shown.len();
        if hidden > 0 && !running {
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
        if status == Status::Interrupted {
            spans.push(Span::styled(" · interrupted", theme::MUTED));
        } else if status != Status::Running && elapsed >= MIN_SHOWN_ELAPSED {
            let text = format!(" · {}", format_elapsed(elapsed));
            spans.push(Span::styled(text, theme::MUTED));
        }
        self.push(Line::from(spans), block);
    }
}

/// Whether the result of `tool`, or the calls of its subagent, have more
/// lines than show until it is expanded.
pub fn expandable(tool: &Tool) -> bool {
    tool.status != Status::Running
        && (tool.output.len() > CROP_LINES || tool.calls.len() > CROP_CALLS)
}

/// How long work ran, the tools it called and the tokens the model wrote,
/// when it ran a second or more: `Worked for 12s · 3 tools · ↓ 1.2K tokens`.
pub fn summary(elapsed: Duration, tools: usize, tokens: u64) -> Option<String> {
    let elapsed = format_elapsed(elapsed);
    if elapsed.is_empty() {
        return None;
    }
    let mut text = format!("Worked for {elapsed}");
    match tools {
        0 => {}
        1 => text.push_str(" · 1 tool"),
        n => text.push_str(&format!(" · {n} tools")),
    }
    if tokens > 0 {
        text.push_str(&format!(" · ↓ {} tokens", Tokens(tokens)));
    }
    Some(text)
}

/// `elapsed` in seconds, or minutes and seconds, empty under a second.
pub fn format_elapsed(elapsed: Duration) -> String {
    match elapsed.as_secs() {
        0 => String::new(),
        secs @ 1..60 => format!("{secs}s"),
        secs => format!("{}m{:02}s", secs / 60, secs % 60),
    }
}
