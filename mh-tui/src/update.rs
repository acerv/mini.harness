// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! What the agent reports, owned, to pass it from the prompt to the UI.

use std::time::Duration;

use mh_core::{Event, TokenUsage, ToolDetails};

/// An [`Event`] the UI shows, owned.
#[derive(Debug, Clone)]
pub enum Update {
    /// The model thinks: the UI tells so, not what.
    Reasoning,
    TextDelta(String),
    Text(String),
    TurnEnd(Option<TokenUsage>),
    /// A turn of a subagent ended: its tokens count, not its context.
    TaskUsage(TokenUsage),
    /// The turn failed for a passing reason and will be asked again.
    Retry {
        attempt: u32,
        delay: Duration,
        reason: String,
    },
    ToolCall {
        id: String,
        name: String,
        args: serde_json::Value,
    },
    ToolOutput(String),
    ToolResult {
        id: String,
        content: String,
        details: Option<ToolDetails>,
    },
    /// A tool call the subagent of the `task` call made.
    TaskCall {
        task: String,
        id: String,
        name: String,
        args: serde_json::Value,
    },
    /// The result of a tool call the subagent of the `task` call made.
    TaskResult {
        task: String,
        id: String,
        content: String,
    },
    Compacting(u64),
    Compacted(usize),
    CompactFailed(String),
    /// The outputs of this many old tool calls were removed.
    Pruned(usize),
    /// The final text of the model was cut at its token limit.
    Truncated,
    /// A message the user queued joined the conversation.
    Steered(String),
}

impl Update {
    /// `event` owned, if the UI shows it.
    pub fn from_event(event: Event<'_>) -> Option<Self> {
        Some(match event {
            Event::Messages(_) | Event::TurnStart => return None,
            Event::ReasoningDelta(_) => Self::Reasoning,
            Event::TextDelta(text) => Self::TextDelta(text.to_owned()),
            Event::Text(text) => Self::Text(text.to_owned()),
            Event::TurnEnd(usage) => Self::TurnEnd(usage.map(TokenUsage::from_genai)),
            Event::TaskUsage(usage) => Self::TaskUsage(TokenUsage::from_genai(usage)),
            Event::Retry {
                attempt,
                delay,
                reason,
            } => Self::Retry {
                attempt,
                delay,
                reason: reason.to_owned(),
            },
            Event::ToolCall(call) => Self::ToolCall {
                id: call.call_id.clone(),
                name: call.fn_name.clone(),
                args: call.fn_arguments.clone(),
            },
            Event::ToolOutput(chunk) => Self::ToolOutput(chunk.to_owned()),
            Event::ToolResult(resp, details) => Self::ToolResult {
                id: resp.call_id.clone(),
                content: resp.content.clone(),
                details: details.cloned(),
            },
            Event::TaskCall { task, call } => Self::TaskCall {
                task: task.to_owned(),
                id: call.call_id.clone(),
                name: call.fn_name.clone(),
                args: call.fn_arguments.clone(),
            },
            Event::TaskResult { task, result } => Self::TaskResult {
                task: task.to_owned(),
                id: result.call_id.clone(),
                content: result.content.clone(),
            },
            Event::Compacting { context_tokens } => Self::Compacting(context_tokens),
            Event::Compacted { before, .. } => Self::Compacted(before),
            Event::CompactFailed(err) => Self::CompactFailed(err.to_owned()),
            Event::Pruned(count) => Self::Pruned(count),
            Event::Truncated => Self::Truncated,
            Event::Steered(text) => Self::Steered(text.to_owned()),
        })
    }
}
