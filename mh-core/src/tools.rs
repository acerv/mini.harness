// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The tools offered to the model and the dispatch of its calls.

pub use mh_tools::{
    BASH_TOOL, BashContext, BashTool, Diff, DiffHunk, DiffLine, EDIT_TOOL, Executor, FIND_TOOL,
    GREP_TOOL, Image, LS_TOOL, MAX_IMAGE_BYTES, OutputFiles, PreExec, READ_TOOL, ReadOutput,
    TODO_TOOL, Todo, TodoOutput, TodoStatus, TodoTool, ToolContext, ToolDetails, ToolError,
    WRITE_TOOL, WorkerConfig, count_lines, definitions, diff_lines, error_json, execute,
    execute_streaming, is_read_only, run, run_with, run_worker,
};

use genai::chat::{ToolCall, ToolResponse};
use serde::{Deserialize, Serialize};

use crate::skills::Skill;

pub use crate::ask::{ASK_TOOL, AskOutput, AskTool, Asker, MAX_ASK_OPTIONS, Question};
pub use crate::fetch::{
    FETCH_TIMEOUT, FETCH_TOOL, FetchOutput, FetchTool, MAX_FETCH_BODY_BYTES, MAX_FETCH_BYTES,
};
pub use crate::net::{WebClient, is_public};
pub use crate::search::{
    DUCKDUCKGO_URL, Engine, MAX_SEARCH_RESULTS, SEARCH_TOOL, SearchOutput, SearchResult,
    SearchTool, Searcher,
};
pub use crate::skills::{MAX_SKILL_BYTES, SKILL_TOOL, SkillOutput, SkillTool};
pub use crate::task::{TASK_TOOL, TaskOutput, TaskTool};

/// What the tools the agent runs itself, not `mh_tools`, need.
#[derive(Debug, Clone, Default)]
pub(crate) struct HostTools {
    pub asker: Option<Asker>,
    pub fetcher: Option<WebClient>,
    pub searcher: Option<Searcher>,
    pub skills: Vec<Skill>,
}

impl HostTools {
    /// Run `call` when it is one of these tools.
    pub async fn run(&self, call: &ToolCall) -> Option<ToolResponse> {
        let args = &call.fn_arguments;
        let result = match call.fn_name.as_str() {
            ASK_TOOL => {
                output(async { parse::<AskTool>(args)?.run(self.asker.as_ref()).await }.await)
            }
            FETCH_TOOL => {
                output(async { parse::<FetchTool>(args)?.run(self.fetcher.as_ref()).await }.await)
            }
            SEARCH_TOOL => {
                output(async { parse::<SearchTool>(args)?.run(self.searcher.as_ref()).await }.await)
            }
            SKILL_TOOL if !self.skills.is_empty() => {
                output(parse::<SkillTool>(args).and_then(|tool| tool.run(&self.skills)))
            }
            _ => return None,
        };
        Some(match result {
            Ok(content) => ToolResponse::from_tool_call(call, content),
            Err(err) => error_response(call, &err.message),
        })
    }
}

/// A tool response carrying `message` as `{"error": "..."}`.
pub(crate) fn error_response(call: &ToolCall, message: &str) -> ToolResponse {
    ToolResponse::from_tool_call(call, error_json(message))
}

fn parse<'a, T: Deserialize<'a>>(args: &'a serde_json::Value) -> Result<T, ToolError> {
    T::deserialize(args).map_err(|e| ToolError::new(e.to_string()))
}

fn output(result: Result<impl Serialize, ToolError>) -> Result<String, ToolError> {
    let out = result?;
    serde_json::to_string(&out).map_err(|e| ToolError::new(e.to_string()))
}
