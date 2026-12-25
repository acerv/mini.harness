// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of what the logo tells at start.

use std::path::PathBuf;

use genai::adapter::AdapterKind;
use mh_core::{Command, CredentialSource, Skill};
use mh_tui::logo::{self, Info};

#[test]
fn the_provider_tells_where_its_credentials_come_from() {
    let env = (
        AdapterKind::Anthropic,
        CredentialSource::Env("ANTHROPIC_API_KEY".into()),
    );
    assert_eq!(
        logo::auth("claude", Some(&env)),
        Info::new("anthropic · ANTHROPIC_API_KEY")
    );
    let missing = (AdapterKind::OpenAI, CredentialSource::Missing);
    assert_eq!(
        logo::auth("gpt", Some(&missing)),
        Info::warning("openai · no credentials")
    );
    assert_eq!(
        logo::auth("mystery", None),
        Info::warning("mystery: unknown provider")
    );
}

#[test]
fn the_context_tells_the_agents_files_commands_and_skills() {
    let command = |name: &str| Command {
        name: name.to_owned(),
        description: String::new(),
        template: String::new(),
    };
    let skill = Skill {
        name: "review".to_owned(),
        description: String::new(),
        path: PathBuf::from("/s/review/SKILL.md"),
    };
    assert_eq!(
        logo::context(&[], &[], &[]),
        Info::new("context: no AGENTS.md")
    );
    let agents = [PathBuf::from("/a/AGENTS.md"), PathBuf::from("/b/AGENTS.md")];
    assert_eq!(
        logo::context(&agents, &[command("x"), command("y")], &[skill]),
        Info::new("context: /a/AGENTS.md, /b/AGENTS.md · 2 commands · 1 skill")
    );
}

#[test]
fn no_session_is_told() {
    assert_eq!(logo::session(None, 3), Info::new("sessions off"));
}
