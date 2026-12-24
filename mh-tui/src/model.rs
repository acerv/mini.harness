// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The conversation as the UI shows it, built from what the agent reports.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use genai::chat::{ChatMessage, ChatRole, ContentPart};
use mh_cli::{TRUNCATED_NOTICE, printable, pruned_notice, retry_notice};
use mh_core::ToolDetails;
use mh_core::tools::{Diff, FIND_TOOL, GREP_TOOL, LS_TOOL, READ_TOOL};
use serde_json::Value;
use unicode_width::UnicodeWidthStr;

use crate::text::TAB_WIDTH;
use crate::tool_view;
use crate::update::Update;

/// Most lines of live output a running call keeps: the last ones.
const MAX_LIVE_LINES: usize = 64;

/// Most bytes kept of a line of live output.
const MAX_LIVE_LINE_BYTES: usize = 1024;

/// The tools whose calls in a row show as one, with how the group tells
/// their count: a verb, then what one and more calls worked on.
const GROUPED_TOOLS: [(&[&str], &str, &str, &str); 3] = [
    (&[READ_TOOL], "read", "file", "files"),
    (&[GREP_TOOL, FIND_TOOL], "searched", "pattern", "patterns"),
    (&[LS_TOOL], "listed", "directory", "directories"),
];

/// How a tool call ended, if it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Running,
    Done,
    Failed,
    /// It never ended: the prompt was stopped meanwhile.
    Interrupted,
}

/// A line of what a tool returned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Output {
    Text(String),
    /// A line of a diff: its number, `+`, `-` or ` `, and its text.
    Diff(usize, char, String),
}

/// A tool call and what it returned.
#[derive(Debug, Clone)]
pub struct Tool {
    pub id: String,
    pub name: String,
    /// What it works on: a path, a command, a pattern.
    pub detail: String,
    pub status: Status,
    /// When it started, while it runs.
    started: Option<Instant>,
    /// How long it ran, once it ended.
    pub elapsed: Duration,
    /// Its result, or the last lines of its output while it runs.
    pub output: Vec<Output>,
    /// The line of live output being written.
    live: String,
}

impl Tool {
    fn new(id: String, name: String, args: &Value) -> Self {
        Self {
            detail: tool_view::detail(&name, args),
            id,
            name,
            status: Status::Running,
            started: Some(Instant::now()),
            elapsed: Duration::ZERO,
            output: Vec::new(),
            live: String::new(),
        }
    }

    fn groups(&self) -> bool {
        self.status != Status::Failed
            && GROUPED_TOOLS
                .iter()
                .any(|(tools, ..)| tools.contains(&self.name.as_str()))
    }

    /// Add a chunk of live output: a `\r` starts its line again, as a
    /// progress bar does, and other control characters go.
    fn push_live(&mut self, chunk: &str) {
        for ch in chunk.chars() {
            match ch {
                '\n' => {
                    let line = std::mem::take(&mut self.live);
                    self.output.push(Output::Text(line));
                    if self.output.len() > MAX_LIVE_LINES {
                        self.output.remove(0);
                    }
                }
                '\r' => self.live.clear(),
                '\t' => {
                    let spaces = TAB_WIDTH - self.live.width() % TAB_WIDTH;
                    self.live.extend(std::iter::repeat_n(' ', spaces));
                }
                _ if ch.is_control() => {}
                _ if self.live.len() < MAX_LIVE_LINE_BYTES => self.live.push(ch),
                _ => {}
            }
        }
    }

    /// The live line being written, while the call runs.
    pub fn live(&self) -> Option<&str> {
        (self.status == Status::Running && !self.live.is_empty()).then_some(self.live.as_str())
    }

    fn finish(&mut self, content: &str, details: Option<&ToolDetails>) {
        (self.status, self.output) = tool_view::result(content, details);
        self.elapsed = self.started.take().map_or(Duration::ZERO, |t| t.elapsed());
        self.live.clear();
    }

    fn interrupt(&mut self) {
        if self.status == Status::Running {
            self.status = Status::Interrupted;
            self.started = None;
            self.live.clear();
        }
    }
}

/// A piece of a turn.
#[derive(Debug, Clone)]
pub enum Step {
    /// What the model thought, and for how long, once it is done.
    Thought {
        text: String,
        elapsed: Option<Duration>,
    },
    /// Text of the model.
    Text(String),
    Tool(Tool),
    /// Tool calls that only look around, in a row, shown as one.
    Group(Vec<Tool>),
    /// What happened meanwhile: a retry, a compaction.
    Notice(String),
}

impl Step {
    /// The tool calls it holds.
    pub fn tools(&self) -> &[Tool] {
        match self {
            Step::Tool(tool) => std::slice::from_ref(tool),
            Step::Group(tools) => tools,
            _ => &[],
        }
    }

    fn tools_mut(&mut self) -> &mut [Tool] {
        match self {
            Step::Tool(tool) => std::slice::from_mut(tool),
            Step::Group(tools) => tools,
            _ => &mut [],
        }
    }

    /// How its tool calls ended: failed if one failed, running if one
    /// runs.
    pub fn status(&self) -> Status {
        let tools = self.tools();
        let any = |status| tools.iter().any(|t| t.status == status);
        if any(Status::Failed) {
            Status::Failed
        } else if any(Status::Running) {
            Status::Running
        } else if any(Status::Interrupted) {
            Status::Interrupted
        } else {
            Status::Done
        }
    }

    /// The name and what it works on, or what a group did, by tool:
    /// `read 2 files, searched 1 pattern`.
    pub fn label(&self) -> (String, String) {
        match self {
            Step::Tool(tool) => (tool.name.clone(), tool.detail.clone()),
            Step::Group(tools) => {
                let parts: Vec<String> = GROUPED_TOOLS
                    .iter()
                    .filter_map(|(names, verb, one, many)| {
                        let n = tools
                            .iter()
                            .filter(|t| names.contains(&t.name.as_str()))
                            .count();
                        let what = if n == 1 { one } else { many };
                        (n > 0).then(|| format!("{verb} {n} {what}"))
                    })
                    .collect();
                let text = parts.join(", ");
                match text.split_once(' ') {
                    Some((verb, rest)) => (verb.to_owned(), rest.to_owned()),
                    None => (text, String::new()),
                }
            }
            _ => (String::new(), String::new()),
        }
    }
}

/// A prompt and what answered it.
#[derive(Debug, Clone, Default)]
pub struct Turn {
    pub prompt: String,
    pub steps: Vec<Step>,
}

/// A step that expands: its turn, its step, and its place in a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Block {
    pub turn: usize,
    pub step: usize,
    pub sub: Option<usize>,
}

/// What the tree shows: a turn, or one of its steps.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Node {
    pub turn: usize,
    pub step: Option<usize>,
}

/// The conversation, and what is under way in it.
#[derive(Debug, Default)]
pub struct Conversation {
    /// What the user should know before the first prompt.
    pub intro: Vec<String>,
    pub turns: Vec<Turn>,
    /// When the model started thinking, while it does.
    thinking: Option<Instant>,
    /// Whether the last text step is still being written.
    writing: bool,
    /// Whether the model is writing a summary of the conversation, which
    /// is not shown.
    compacting: bool,
}

impl Conversation {
    /// Start a turn for `prompt`.
    pub fn start(&mut self, prompt: &str) {
        self.end_thought();
        self.writing = false;
        self.turns.push(Turn {
            prompt: printable(prompt).into_owned(),
            steps: Vec::new(),
        });
    }

    /// Add a notice to the last turn, or before the first one.
    pub fn notice(&mut self, text: &str) {
        let text = printable(text).into_owned();
        match self.turns.last_mut() {
            Some(turn) => turn.steps.push(Step::Notice(text)),
            None => self.intro.push(text),
        }
    }

    fn steps(&mut self) -> &mut Vec<Step> {
        if self.turns.is_empty() {
            self.turns.push(Turn::default());
        }
        let turn = self.turns.len() - 1;
        &mut self.turns[turn].steps
    }

    fn end_thought(&mut self) {
        let Some(started) = self.thinking.take() else {
            return;
        };
        let thought = self.turns.last_mut().and_then(|t| {
            t.steps
                .iter_mut()
                .rev()
                .find(|s| matches!(s, Step::Thought { elapsed: None, .. }))
        });
        if let Some(Step::Thought { elapsed, .. }) = thought {
            *elapsed = Some(started.elapsed());
        }
    }

    /// Show `update`.
    pub fn apply(&mut self, update: Update) {
        match update {
            Update::ReasoningDelta(_) | Update::TextDelta(_) | Update::Text(_)
                if self.compacting => {}
            Update::ReasoningDelta(text) => {
                let text = printable(&text).into_owned();
                if self.thinking.is_some()
                    && let Some(Step::Thought { text: all, .. }) = self.steps().last_mut()
                {
                    all.push_str(&text);
                } else {
                    self.writing = false;
                    self.thinking = Some(Instant::now());
                    self.steps().push(Step::Thought {
                        text,
                        elapsed: None,
                    });
                }
            }
            Update::TextDelta(text) => {
                self.end_thought();
                let text = printable(&text).into_owned();
                if self.writing
                    && let Some(Step::Text(all)) = self.steps().last_mut()
                {
                    all.push_str(&text);
                } else {
                    self.writing = true;
                    self.steps().push(Step::Text(text));
                }
            }
            Update::Text(text) => {
                self.end_thought();
                let text = printable(&text).into_owned();
                if self.writing
                    && let Some(Step::Text(all)) = self.steps().last_mut()
                {
                    *all = text;
                } else if !text.trim().is_empty() {
                    self.steps().push(Step::Text(text));
                }
                self.writing = false;
            }
            Update::TurnEnd(_) => {
                self.end_thought();
                self.writing = false;
                self.compacting = false;
            }
            Update::TaskUsage(_) => {}
            Update::Retry {
                attempt,
                delay,
                reason,
            } => {
                // What the failed attempt wrote is not part of the turn.
                if std::mem::take(&mut self.writing) {
                    self.steps().pop();
                }
                self.end_thought();
                self.notice(&retry_notice(attempt, delay, &reason));
            }
            Update::ToolCall { id, name, args } => {
                self.end_thought();
                self.writing = false;
                let tool = Tool::new(id, name, &args);
                let steps = self.steps();
                match steps.last_mut() {
                    Some(Step::Group(tools)) if tool.groups() => tools.push(tool),
                    Some(last @ Step::Tool(_)) if tool.groups() && last.tools()[0].groups() => {
                        let Step::Tool(first) = std::mem::replace(last, Step::Group(Vec::new()))
                        else {
                            unreachable!("matched as a tool");
                        };
                        *last = Step::Group(vec![first, tool]);
                    }
                    _ => steps.push(Step::Tool(tool)),
                }
            }
            Update::ToolOutput(chunk) => {
                if let Some(tool) = self.running().into_iter().last() {
                    tool.push_live(&chunk);
                }
            }
            Update::ToolResult {
                id,
                content,
                details,
            } => {
                if let Some(tool) = self.running().into_iter().find(|t| t.id == id) {
                    tool.finish(&content, details.as_ref());
                }
            }
            Update::Compacting(tokens) => {
                self.compacting = true;
                self.notice(&format!("auto-compacting ({tokens} tokens)…"));
            }
            Update::Compacted(before) => {
                self.compacting = false;
                self.notice(&format!("compacted {before} messages"));
            }
            Update::CompactFailed(err) => {
                self.compacting = false;
                self.notice(&format!("auto-compact failed: {err}"));
            }
            Update::Pruned(count) => self.notice(&pruned_notice(count)),
            Update::Truncated => self.notice(TRUNCATED_NOTICE),
            Update::Steered(text) => self.start(&text),
        }
    }

    /// The calls of the last turn that still run, in order.
    fn running(&mut self) -> Vec<&mut Tool> {
        let Some(turn) = self.turns.last_mut() else {
            return Vec::new();
        };
        turn.steps
            .iter_mut()
            .flat_map(Step::tools_mut)
            .filter(|t| t.status == Status::Running)
            .collect()
    }

    /// Mark what was under way as stopped.
    pub fn interrupt(&mut self) {
        self.end_thought();
        self.writing = false;
        self.compacting = false;
        for tool in self.running() {
            tool.interrupt();
        }
    }

    /// Show the conversation `messages` held before, with the changes its
    /// `edit` calls made, by call id.
    pub fn restore(&mut self, messages: &[ChatMessage], diffs: &HashMap<String, Diff>) {
        for msg in messages {
            match msg.role {
                // What the user typed, without the files and notes added.
                ChatRole::User => {
                    if let Some(text) = msg.content.first_text() {
                        self.start(text);
                    }
                }
                ChatRole::Assistant => {
                    for part in msg.content.parts() {
                        match part {
                            ContentPart::Text(text) if !text.trim().is_empty() => {
                                self.apply(Update::Text(text.clone()));
                            }
                            ContentPart::ToolCall(call) => self.apply(Update::ToolCall {
                                id: call.call_id.clone(),
                                name: call.fn_name.clone(),
                                args: call.fn_arguments.clone(),
                            }),
                            _ => {}
                        }
                    }
                }
                ChatRole::Tool => {
                    for resp in msg.content.tool_responses() {
                        let details = diffs.get(&resp.call_id).cloned().map(ToolDetails::Edit);
                        self.apply(Update::ToolResult {
                            id: resp.call_id.clone(),
                            content: resp.content.clone(),
                            details,
                        });
                    }
                }
                ChatRole::System => {}
            }
        }
        self.interrupt();
    }
}

/// Every block of `turns`, in order: the calls and groups of calls, and
/// the thoughts.
pub fn blocks(turns: &[Turn]) -> impl Iterator<Item = Block> + '_ {
    turns.iter().enumerate().flat_map(|(turn, t)| {
        t.steps.iter().enumerate().flat_map(move |(step, s)| {
            let block = move |sub| Block { turn, step, sub };
            let head = matches!(s, Step::Tool(_) | Step::Group(_) | Step::Thought { .. })
                .then(|| block(None));
            let subs = match s {
                Step::Group(tools) => 0..tools.len(),
                _ => 0..0,
            };
            head.into_iter().chain(subs.map(move |i| block(Some(i))))
        })
    })
}
