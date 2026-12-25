// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The logo of `mh`, and what it tells next to it at start: the version,
//! the provider of the model, the context and the session.

use std::path::PathBuf;

use genai::adapter::AdapterKind;
use mh_cli::Session;
use mh_core::{AGENTS_FILE, Command, CredentialSource, Skill, provider_name};
use ratatui::text::{Line, Span};
use unicode_width::UnicodeWidthStr;

use crate::text::tilde;
use crate::theme;

/// `mh` in block letters: the `m`, then the `h`, of each row.
const LETTERS: [(&str, &str); 3] = [("█▄ ▄█", "█  █"), ("█ ▀ █", "█▀▀█"), ("█   █", "█  █")];

/// Columns between the logo and what it tells.
const GAP: usize = 3;

/// A line next to the logo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    pub text: String,
    /// Shown as a warning, as missing credentials.
    pub warn: bool,
}

impl Info {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            warn: false,
        }
    }

    pub fn warning(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            warn: true,
        }
    }
}

/// The logo with the version of `mh` and `info` next to it.
pub fn lines(info: &[Info]) -> Vec<Line<'static>> {
    let version = Info::new(concat!("mini.harness v", env!("CARGO_PKG_VERSION")));
    let info: Vec<&Info> = std::iter::once(&version).chain(info).collect();
    let width = LETTERS[0].0.width() + 1 + LETTERS[0].1.width();
    (0..LETTERS.len().max(info.len()))
        .map(|row| {
            let mut spans = match LETTERS.get(row) {
                Some(&(m, h)) => vec![
                    Span::styled(m, theme::PROMPT),
                    Span::raw(" "),
                    Span::styled(h, theme::ACCENT),
                    Span::raw(" ".repeat(GAP)),
                ],
                None => vec![Span::raw(" ".repeat(width + GAP))],
            };
            if let Some(info) = info.get(row) {
                let style = if info.warn {
                    theme::LOGO_WARN
                } else {
                    theme::MUTED
                };
                spans.push(Span::styled(info.text.clone(), style));
            }
            Line::from(spans)
        })
        .collect()
}

/// The provider of `model` and where its credentials come from.
pub fn auth(model: &str, credential: Option<&(AdapterKind, CredentialSource)>) -> Info {
    match credential {
        Some((kind, source)) => {
            let text = format!("{} · {source}", provider_name(*kind));
            if *source == CredentialSource::Missing {
                Info::warning(text)
            } else {
                Info::new(text)
            }
        }
        None => Info::warning(format!("{model}: unknown provider")),
    }
}

/// The `AGENTS.md` files of the system prompt, and how many `commands`
/// and `skills` there are.
pub fn context(agents: &[PathBuf], commands: &[Command], skills: &[Skill]) -> Info {
    let mut text = if agents.is_empty() {
        format!("context: no {AGENTS_FILE}")
    } else {
        let paths: Vec<String> = agents.iter().map(|path| tilde(path)).collect();
        format!("context: {}", paths.join(", "))
    };
    for (count, what) in [(commands.len(), "command"), (skills.len(), "skill")] {
        match count {
            0 => {}
            1 => text.push_str(&format!(" · 1 {what}")),
            n => text.push_str(&format!(" · {n} {what}s")),
        }
    }
    Info::new(text)
}

/// The `session` the conversation goes on in, with its `messages`.
pub fn session(session: Option<&Session>, messages: usize) -> Info {
    Info::new(match session {
        None => "sessions off".to_owned(),
        Some(session) if messages > 0 => format!(
            "continued session {} · {messages} messages",
            session.short_id()
        ),
        Some(_) => "new session".to_owned(),
    })
}
