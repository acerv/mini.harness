// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Where the tool calls run.

use genai::chat::{ToolCall, ToolResponse};

use crate::{ToolContext, ToolDetails, ToolError, WorkerClient, WorkerConfig, execute_streaming};

/// Runs tool calls in this process or in a worker.
#[derive(Debug)]
pub enum Executor {
    Local(ToolContext),
    Worker(WorkerClient),
}

impl Default for Executor {
    fn default() -> Self {
        Self::Local(ToolContext::default())
    }
}

impl Executor {
    /// Start a worker, and wait until it is ready.
    pub fn worker(config: WorkerConfig) -> Result<Self, ToolError> {
        WorkerClient::start(config).map(Self::Worker)
    }

    /// Run a tool call, streaming its cleaned live output via `on_output`.
    /// Calls may run at the same time; dropping one stops it.
    pub async fn execute(
        &self,
        call: &ToolCall,
        on_output: impl FnMut(&str),
    ) -> (ToolResponse, Option<ToolDetails>) {
        match self {
            Self::Local(ctx) => execute_streaming(call, ctx, on_output).await,
            Self::Worker(worker) => worker.execute(call, on_output).await,
        }
    }
}
