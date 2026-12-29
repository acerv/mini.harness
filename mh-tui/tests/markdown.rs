// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the Markdown the model writes.

use std::rc::Rc;

use mh_tui::markdown::{Cache, Hanging, render};
use ratatui::style::{Color, Style};
use ratatui::text::Span;

fn text(spans: &[Span]) -> String {
    spans.iter().map(|s| s.content.as_ref()).collect()
}

/// Each line as its prefix, its hang and its body.
fn lines(markdown: &str) -> Vec<(String, String, String)> {
    render(markdown, 40)
        .iter()
        .map(
            |Hanging {
                 prefix, hang, body, ..
             }| (text(prefix), hang.clone(), text(body)),
        )
        .collect()
}

fn line(prefix: &str, hang: &str, body: &str) -> (String, String, String) {
    (prefix.to_owned(), hang.to_owned(), body.to_owned())
}

#[test]
fn list_items_hang_after_their_marker() {
    assert_eq!(
        lines("- one\n  1. two"),
        [line("- ", "  ", "one"), line("    1. ", "       ", "two")]
    );
}

#[test]
fn quotes_keep_their_marker_on_each_row() {
    assert_eq!(lines("> said"), [line("> ", "> ", "said")]);
}

#[test]
fn emphasis_is_styled_not_marked() {
    let lines = render("some **bold** text", 40);
    assert_eq!(text(&lines[0].body), "some bold text");
    assert!(lines[0].body.iter().any(|s| s.content == "bold"));
}

#[test]
fn code_keeps_its_fences_and_loses_its_tabs() {
    assert_eq!(
        lines("```c\nint f() {\n\treturn 0;\n}\n```"),
        [
            line("", "", "```c"),
            line("", "", "int f() {"),
            line("    ", "    ", "return 0;"),
            line("", "", "}"),
            line("", "", "```"),
        ]
    );
}

#[test]
fn code_in_a_line_stands_out_from_a_block() {
    let lines = render("run `ls`\n\n```\nls\n```", 40);
    let inline = lines[0].body.iter().find(|s| s.content == "ls").unwrap();
    assert_eq!(inline.style.fg, Some(Color::from_u32(0x7aa2f7)));
    assert_eq!(inline.style.bg, Some(Color::from_u32(0x414868)));

    let block = lines.iter().find(|l| text(&l.body) == "ls").unwrap();
    assert_eq!(block.style, Style::new().fg(Color::from_u32(0x9ece6a)));
}

#[test]
fn the_cache_renders_only_what_changed() {
    let mut cache = Cache::default();
    let first = cache.render(0, 1, "Hel", 40);
    assert!(Rc::ptr_eq(&first, &cache.render(0, 1, "Hel", 40)));
    assert_eq!(text(&cache.render(0, 1, "Hello", 40)[0].body), "Hello");
    let narrow = cache.render(0, 1, "Hello", 20);
    assert!(!Rc::ptr_eq(&narrow, &cache.render(0, 1, "Hello", 40)));
}

#[test]
fn tables_fit_the_width() {
    let row = format!("| {} | b |", "word ".repeat(20));
    let table = format!("| a | b |\n|---|---|\n{row}");
    for line in render(&table, 40) {
        assert!(text(&line.body).chars().count() <= 40);
    }
}
