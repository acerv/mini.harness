// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The commands of the terminal UI, typed after `/`.

use std::fmt::Write;

use mh_core::Thinking;

/// A command of the terminal UI, with its argument when it takes one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlashCommand {
    Model(Option<String>),
    Thinking(Option<String>),
    Resume(Option<String>),
    New,
    Fork,
    Compact(Option<String>),
    Retry,
    Undo,
    Copy,
    Export(Option<String>),
    Remember(Option<String>),
    Status,
    Help,
    Quit,
}

/// What the help and the completion list tell of a command.
pub struct Spec {
    pub name: &'static str,
    /// What it takes, as the help shows it.
    pub arg: Option<&'static str>,
    pub description: &'static str,
    make: fn(Option<String>) -> SlashCommand,
}

impl Spec {
    /// Its name, then what it takes.
    pub fn label(&self) -> String {
        match self.arg {
            Some(arg) => format!("/{} {arg}", self.name),
            None => format!("/{}", self.name),
        }
    }
}

pub const COMMANDS: &[Spec] = &[
    Spec {
        name: "model",
        arg: Some("[name]"),
        description: "pick or switch the model",
        make: SlashCommand::Model,
    },
    Spec {
        name: "thinking",
        arg: Some("[level]"),
        description: "show or set the thinking effort",
        make: SlashCommand::Thinking,
    },
    Spec {
        name: "resume",
        arg: Some("[id]"),
        description: "pick or resume a saved session",
        make: SlashCommand::Resume,
    },
    Spec {
        name: "new",
        arg: None,
        description: "start a new session",
        make: |_| SlashCommand::New,
    },
    Spec {
        name: "fork",
        arg: None,
        description: "go on in a copy of this session",
        make: |_| SlashCommand::Fork,
    },
    Spec {
        name: "compact",
        arg: Some("[focus]"),
        description: "sum up the conversation to save tokens",
        make: SlashCommand::Compact,
    },
    Spec {
        name: "retry",
        arg: None,
        description: "send the last prompt again",
        make: |_| SlashCommand::Retry,
    },
    Spec {
        name: "undo",
        arg: None,
        description: "put the files back and drop the last prompt",
        make: |_| SlashCommand::Undo,
    },
    Spec {
        name: "copy",
        arg: None,
        description: "copy the last answer to the clipboard",
        make: |_| SlashCommand::Copy,
    },
    Spec {
        name: "export",
        arg: Some("[path]"),
        description: "write the conversation as Markdown",
        make: SlashCommand::Export,
    },
    Spec {
        name: "remember",
        arg: Some("<text>"),
        description: "add an instruction to AGENTS.md (--global: yours)",
        make: SlashCommand::Remember,
    },
    Spec {
        name: "status",
        arg: None,
        description: "show the model, the session and the tokens used",
        make: |_| SlashCommand::Status,
    },
    Spec {
        name: "help",
        arg: None,
        description: "show the commands and the keys",
        make: |_| SlashCommand::Help,
    },
    Spec {
        name: "quit",
        arg: None,
        description: "leave mh",
        make: |_| SlashCommand::Quit,
    },
];

/// What each thinking effort does, for the completion list.
pub const THINKING_LEVELS: &[(Thinking, &str)] = &[
    (Thinking::Default, "leave the default of the provider"),
    (Thinking::Off, "no reasoning"),
    (Thinking::Low, "light reasoning"),
    (Thinking::Medium, "balanced reasoning"),
    (Thinking::High, "deep reasoning"),
    (Thinking::XHigh, "extra-deep reasoning"),
    (Thinking::Max, "the most reasoning"),
];

/// Whether `/name` is a command of the terminal UI, which a custom
/// command or a skill cannot replace.
pub fn is_builtin(name: &str) -> bool {
    COMMANDS.iter().any(|spec| spec.name == name)
}

/// The command `text` names, or `Err` with the name of a command it does
/// not know. `None` when it is no command: it does not start with `/`
/// and a name, as a path does.
pub fn parse(text: &str) -> Option<Result<SlashCommand, String>> {
    let text = text.trim();
    let rest = text.strip_prefix('/')?;
    let (name, arg) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
    let named = |c: char| c.is_ascii_alphanumeric() || c == '-';
    if name.is_empty() || !name.chars().all(named) {
        return None;
    }
    let arg = Some(arg.trim())
        .filter(|arg| !arg.is_empty())
        .map(str::to_owned);
    Some(
        match COMMANDS
            .iter()
            .find(|spec| spec.name.eq_ignore_ascii_case(name))
        {
            Some(spec) => Ok((spec.make)(arg)),
            None => Err(name.to_owned()),
        },
    )
}

/// The commands and the keys, built from [`COMMANDS`] so that the two
/// lists agree.
pub fn help_text() -> String {
    let mut out = String::from("Commands:\n");
    let usages = COMMANDS.iter().map(|spec| (spec.label(), spec.description));
    let others = [
        ("/<command> [args]", "run a custom command"),
        ("/<skill> [task]", "use a skill"),
        ("!<command>", "run a shell command"),
        ("@<path>", "attach a file to the prompt"),
    ];
    for (usage, description) in usages.chain(others.map(|(u, d)| (u.to_owned(), d))) {
        let _ = writeln!(out, "  {usage:<20}{description}");
    }
    out.push_str(
        "\nKeys:\n\
         \x20 Enter               send the prompt, queued while busy\n\
         \x20 Shift/Alt-Enter     new line (also Ctrl-J)\n\
         \x20 Up/Down             the prompts sent before\n\
         \x20 Tab                 complete, or go to the next pane\n\
         \x20 Shift-Tab           plan mode on or off\n\
         \x20 Ctrl-V              paste an image\n\
         \x20 Ctrl-O              show or hide the thoughts and whole results\n\
         \x20 Ctrl-F              search the conversation\n\
         \x20 PageUp/PageDown     scroll\n\
         \x20 Ctrl-Home/End       scroll to the top or the bottom\n\
         \x20 Esc                 stop the prompt\n\
         \x20 Ctrl-C              copy the selection, stop the prompt, or clear it\n\
         \x20 Ctrl-D              quit",
    );
    out
}
