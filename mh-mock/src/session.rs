// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! What a session is made of, as the UI shows it.

use std::time::Duration;

/// How a tool call ended, if it did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Status {
    Running,
    Done,
    Failed,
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
    pub name: String,
    /// What it works on: a path, a command, a pattern.
    pub detail: String,
    pub status: Status,
    pub elapsed: Duration,
    pub output: Vec<Output>,
}

impl Tool {
    /// The call while it runs: no output yet.
    pub fn running(&self) -> Self {
        Self {
            status: Status::Running,
            elapsed: Duration::ZERO,
            output: Vec::new(),
            ..self.clone()
        }
    }
}

/// A piece of a turn.
#[derive(Debug, Clone)]
pub enum Step {
    /// The model thought for this long.
    Thought(Duration),
    /// Text of the model.
    Text(String),
    Tool(Tool),
    /// Tool calls of one kind in a row, shown as one.
    Group(Vec<Tool>),
}

impl Step {
    /// The tool calls it holds.
    pub fn tools(&self) -> &[Tool] {
        match self {
            Step::Tool(tool) => std::slice::from_ref(tool),
            Step::Group(tools) => tools,
            Step::Thought(_) | Step::Text(_) => &[],
        }
    }

    /// The step while it runs, if it is a tool call or a group of them.
    pub fn running(&self) -> Option<Self> {
        match self {
            Step::Tool(tool) => Some(Step::Tool(tool.running())),
            Step::Group(tools) => Some(Step::Group(tools.iter().map(Tool::running).collect())),
            Step::Thought(_) | Step::Text(_) => None,
        }
    }

    /// How its tool calls ended: failed if one failed, running if one
    /// runs.
    pub fn status(&self) -> Status {
        let tools = self.tools();
        if tools.iter().any(|t| t.status == Status::Failed) {
            Status::Failed
        } else if tools.iter().any(|t| t.status == Status::Running) {
            Status::Running
        } else {
            Status::Done
        }
    }

    /// The name and what it works on, or the summary of a group.
    pub fn label(&self) -> (String, String) {
        match self {
            Step::Tool(tool) => (tool.name.clone(), tool.detail.clone()),
            Step::Group(tools) => {
                let name = tools.first().map_or("", |t| t.name.as_str());
                let (verb, one, many) = match name {
                    "read" => ("read", "file", "files"),
                    "ls" => ("listed", "directory", "directories"),
                    _ => ("searched", "pattern", "patterns"),
                };
                let what = if tools.len() == 1 { one } else { many };
                (verb.to_owned(), format!("{} {what}", tools.len()))
            }
            Step::Thought(_) | Step::Text(_) => (String::new(), String::new()),
        }
    }
}

/// A prompt and what answered it.
#[derive(Debug, Clone, Default)]
pub struct Turn {
    pub prompt: String,
    pub steps: Vec<Step>,
}

/// A tool call, or a group of them, that expands: its turn, its step, and
/// its place in the group.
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

/// Every block of `session`, in order.
pub fn blocks(session: &[Turn]) -> impl Iterator<Item = Block> + '_ {
    session.iter().enumerate().flat_map(|(turn, t)| {
        t.steps.iter().enumerate().flat_map(move |(step, s)| {
            let head = matches!(s, Step::Tool(_) | Step::Group(_)).then_some(Block {
                turn,
                step,
                sub: None,
            });
            let subs = match s {
                Step::Group(tools) => 0..tools.len(),
                _ => 0..0,
            };
            head.into_iter().chain(subs.map(move |i| Block {
                turn,
                step,
                sub: Some(i),
            }))
        })
    })
}
