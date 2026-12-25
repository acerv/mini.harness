// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the commands typed after `/`.

use mh_tui::slash::{COMMANDS, SlashCommand, help_text, is_builtin, parse};

#[test]
fn a_command_takes_what_follows_it() {
    let model = SlashCommand::Model(Some("deepseek-chat".to_owned()));
    assert_eq!(parse("  /model   deepseek-chat "), Some(Ok(model)));
    assert_eq!(parse("/Thinking"), Some(Ok(SlashCommand::Thinking(None))));
    let focus = SlashCommand::Compact(Some("the tests\nand docs".to_owned()));
    assert_eq!(parse("/compact the tests\nand docs"), Some(Ok(focus)));
    // What a command does not take is left out.
    assert_eq!(parse("/new please"), Some(Ok(SlashCommand::New)));
}

#[test]
fn another_name_is_not_a_command_of_mh() {
    assert_eq!(parse("/review the diff"), Some(Err("review".to_owned())));
    assert!(!is_builtin("review"));
    assert!(is_builtin("undo"));
}

#[test]
fn a_path_or_a_plain_prompt_is_no_command() {
    assert_eq!(parse("/etc/passwd is world readable"), None);
    assert_eq!(parse("/"), None);
    assert_eq!(parse("fix /model"), None);
}

#[test]
fn the_help_names_every_command() {
    let help = help_text();
    for spec in COMMANDS {
        assert!(help.contains(&spec.label()), "{}", spec.name);
    }
}
