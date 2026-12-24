// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Agent core of the mini.harness coding agent.
//!
//! An [`Agent`] talks to a model and runs the tool calls it makes,
//! reporting its progress as [`Event`]s; [`tools`] holds the tools it
//! offers and their dispatch.

mod agent;
mod ask;
mod auth;
mod bundled;
mod commands;
mod error;
mod event;
pub mod export;
mod fetch;
mod front_matter;
mod hash;
mod hosts;
mod mention;
mod models;
mod net;
pub mod oauth;
mod permissions;
pub mod private_file;
mod prompt;
mod retry;
mod schema;
mod search;
mod session;
mod skills;
mod task;
pub mod tools;

pub use agent::{Agent, DEFAULT_AUTO_COMPACT_TOKENS, Error, Steering, Thinking};
pub use auth::{AuthConfig, CredentialSource, ProviderAuth};
pub use bundled::{BUNDLED_SKILLS, Installed, install_skills, outdated_skills};
pub use commands::{
    ARGUMENTS, Command, Commands, MAX_COMMAND_BYTES, MAX_COMMANDS, expand_command, find_commands,
};
pub use event::Event;
pub use models::{
    ModelInfo, ModelList, discover_models, discover_models_with_timeout, is_chat_model,
    provider_name, thinking_levels,
};
pub use permissions::{Permission, Permissions};
pub use prompt::{
    AGENTS_FILE, MAX_AGENTS_BYTES, find_agents_files, project_agents_file, remember, system_prompt,
};
pub use retry::RetryPolicy;
pub use schema::OutputSchema;
pub use session::{
    MAX_SESSION_BYTES, SessionData, SessionEntry, SessionMeta, SessionStore, SessionSummary,
    SessionWriter, TokenUsage,
};
pub use skills::{MAX_SKILLS, SKILL_FILE, Skill, Skills, find_skills};
pub use tools::ToolDetails;
