// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The conversation as the UI shows it, built from what the agent reports.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use genai::chat::{ChatMessage, ChatRole, ContentPart};
use mh_cli::{TRUNCATED_NOTICE, printable, pruned_notice, retry_notice};
use mh_core::ToolDetails;
use mh_core::tools::{Diff, FIND_TOOL, GREP_TOOL, LS_TOOL, READ_TOOL, TODO_TOOL, Todo, TodoTool};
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
    /// The calls the subagent of a `task` call made, in order.
    pub calls: Vec<Tool>,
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
            calls: Vec::new(),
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
                '\t' if self.live.len() < MAX_LIVE_LINE_BYTES => {
                    let spaces = TAB_WIDTH - self.live.width() % TAB_WIDTH;
                    let room = MAX_LIVE_LINE_BYTES - self.live.len();
                    self.live.extend(std::iter::repeat_n(' ', spaces.min(room)));
                }
                '\t' => {}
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
        for call in &mut self.calls {
            call.interrupt();
        }
    }
}

/// A piece of a turn.
#[derive(Debug, Clone)]
pub enum Step {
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

    /// How many items of its turn it is: a call each, else one.
    pub fn items(&self) -> usize {
        self.tools().len().max(1)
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

/// What the model thought at a point of a turn.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thought {
    /// The items of the turn before it, which stay as many when calls
    /// become a group.
    pub at: usize,
    pub text: String,
}

/// A prompt and what answered it.
#[derive(Debug, Clone, Default)]
pub struct Turn {
    pub prompt: String,
    pub steps: Vec<Step>,
    /// In order, apart from the steps as they are hidden by default.
    pub thoughts: Vec<Thought>,
}

impl Turn {
    fn items(&self) -> usize {
        self.steps.iter().map(Step::items).sum()
    }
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

/// Where the conversation goes on as a copy of another session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fork {
    /// The first turn of the copy.
    pub turn: usize,
    /// The id of the session copied.
    pub from: String,
}

/// The conversation, and what is under way in it.
#[derive(Debug, Default)]
pub struct Conversation {
    /// What the user should know before the first prompt.
    pub intro: Vec<String>,
    pub turns: Vec<Turn>,
    /// The plan of the last `todo` call that went through.
    pub plan: Vec<Todo>,
    pub fork: Option<Fork>,
    /// Whether the model thinks, before it writes or calls a tool.
    pub thinking: bool,
    /// Whether the last text step is still being written.
    writing: bool,
    /// Whether the model is writing a summary of the conversation, which
    /// is not shown.
    compacting: bool,
}

impl Conversation {
    /// Start a turn for `prompt`.
    pub fn start(&mut self, prompt: &str) {
        self.writing = false;
        self.turns.push(Turn {
            prompt: printable(prompt).into_owned(),
            ..Turn::default()
        });
    }

    /// The turns from now on are of a copy of the session `from`.
    pub fn fork(&mut self, from: &str) {
        self.fork = Some(Fork {
            turn: self.turns.len(),
            from: from.to_owned(),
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

    /// The last turn, started if there is none.
    fn turn(&mut self) -> &mut Turn {
        if self.turns.is_empty() {
            self.turns.push(Turn::default());
        }
        let turn = self.turns.len() - 1;
        &mut self.turns[turn]
    }

    fn steps(&mut self) -> &mut Vec<Step> {
        &mut self.turn().steps
    }

    /// Show `update`.
    pub fn apply(&mut self, update: Update) {
        let thinking = !self.compacting && matches!(update, Update::Reasoning(_));
        let thought = std::mem::replace(&mut self.thinking, thinking);
        match update {
            Update::Reasoning(_) | Update::TextDelta(_) | Update::Text(_) if self.compacting => {}
            Update::Reasoning(text) => {
                let text = printable(&text);
                let turn = self.turn();
                match turn.thoughts.last_mut() {
                    Some(last) if thought => last.text.push_str(&text),
                    _ => turn.thoughts.push(Thought {
                        at: turn.items(),
                        text: text.into_owned(),
                    }),
                }
            }
            Update::TextDelta(text) => {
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
                self.writing = false;
                self.compacting = false;
            }
            Update::TaskUsage(_) => {}
            Update::Retry {
                attempt,
                delay,
                reason,
            } => {
                // What the failed attempt thought and wrote is not part
                // of the turn.
                if std::mem::take(&mut self.writing) {
                    self.steps().pop();
                }
                let turn = self.turn();
                let items = turn.items();
                turn.thoughts.retain(|t| t.at < items);
                self.notice(&retry_notice(attempt, delay, &reason));
            }
            Update::ToolCall { id, name, args } => {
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
                let Some(tool) = self.running_call(&id) else {
                    return;
                };
                tool.finish(&content, details.as_ref());
                if let (Status::Done, Some(ToolDetails::Todo(plan))) = (tool.status, details) {
                    self.plan = plan;
                }
            }
            Update::TaskCall {
                task,
                id,
                name,
                args,
            } => {
                if let Some(task) = self.running_call(&task) {
                    task.calls.push(Tool::new(id, name, &args));
                }
            }
            Update::TaskResult { task, id, content } => {
                let calls = self.running_call(&task).map(|t| &mut t.calls);
                let running = |c: &&mut Tool| c.id == id && c.status == Status::Running;
                if let Some(call) = calls.into_iter().flatten().find(running) {
                    call.finish(&content, None);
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

    /// The call `id` of the last turn, while it runs.
    fn running_call(&mut self, id: &str) -> Option<&mut Tool> {
        self.running().into_iter().find(|t| t.id == id)
    }

    /// Mark what was under way as stopped.
    pub fn interrupt(&mut self) {
        self.thinking = false;
        self.writing = false;
        self.compacting = false;
        for tool in self.running() {
            tool.interrupt();
        }
    }

    /// Show the conversation `messages` held before, with the changes its
    /// `edit` calls made, by call id, and the session it is a copy of with
    /// the messages copied, if `fork`.
    pub fn restore(
        &mut self,
        messages: &[ChatMessage],
        diffs: &HashMap<String, Diff>,
        fork: Option<(&str, usize)>,
    ) {
        let mark_fork = |conversation: &mut Self, at| match fork {
            Some((from, copied)) if copied == at => conversation.fork(from),
            _ => {}
        };
        // The plans of the `todo` calls, by call id.
        let mut plans = HashMap::new();
        for (i, msg) in messages.iter().enumerate() {
            mark_fork(self, i);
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
                            ContentPart::ReasoningContent(text) => {
                                // Each is a thought of its own.
                                self.thinking = false;
                                self.apply(Update::Reasoning(text.clone()));
                            }
                            ContentPart::Text(text) if !text.trim().is_empty() => {
                                self.apply(Update::Text(text.clone()));
                            }
                            ContentPart::ToolCall(call) => {
                                if call.fn_name == TODO_TOOL
                                    && let Ok(todo) = serde_json::from_value::<TodoTool>(
                                        call.fn_arguments.clone(),
                                    )
                                {
                                    plans.insert(call.call_id.clone(), todo.todos);
                                }
                                self.apply(Update::ToolCall {
                                    id: call.call_id.clone(),
                                    name: call.fn_name.clone(),
                                    args: call.fn_arguments.clone(),
                                });
                            }
                            _ => {}
                        }
                    }
                }
                ChatRole::Tool => {
                    for resp in msg.content.tool_responses() {
                        let id = &resp.call_id;
                        let details = (diffs.get(id).cloned().map(ToolDetails::Edit))
                            .or_else(|| plans.remove(id).map(ToolDetails::Todo));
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
        mark_fork(self, messages.len());
        self.interrupt();
    }
}

/// Every block of `turns`, in order: the calls and groups of calls.
pub fn blocks(turns: &[Turn]) -> impl Iterator<Item = Block> + '_ {
    turns.iter().enumerate().flat_map(|(turn, t)| {
        t.steps.iter().enumerate().flat_map(move |(step, s)| {
            let block = move |sub| Block { turn, step, sub };
            let head = matches!(s, Step::Tool(_) | Step::Group(_)).then(|| block(None));
            let subs = match s {
                Step::Group(tools) => 0..tools.len(),
                _ => 0..0,
            };
            head.into_iter().chain(subs.map(move |i| block(Some(i))))
        })
    })
}
