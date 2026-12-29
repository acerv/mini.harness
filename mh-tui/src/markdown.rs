// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The Markdown the model writes, in lines ready to wrap.

use std::collections::HashMap;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::rc::Rc;

use ratatui::style::Style;
use ratatui::text::Span;
use tui_markdown::{Options, StyleSheet};

use crate::text::{expand_tabs, slice_spans};
use crate::theme;

/// A line of rendered Markdown.
#[derive(Debug)]
pub struct Hanging {
    /// The quote and list markers that start it.
    pub prefix: Vec<Span<'static>>,
    /// What starts its rows after the first: the quote markers of
    /// `prefix`, the rest blank.
    pub hang: String,
    /// What follows `prefix`.
    pub body: Vec<Span<'static>>,
    pub style: Style,
}

/// The texts of the steps rendered at the last draw, so that a draw
/// renders only the ones that changed.
#[derive(Debug, Default)]
pub struct Cache(HashMap<(usize, usize), Rendered>);

#[derive(Debug)]
struct Rendered {
    hash: u64,
    width: usize,
    lines: Rc<[Hanging]>,
}

impl Cache {
    /// `text`, the step `step` of the turn `turn`, rendered as [`render`]
    /// does.
    pub fn render(&mut self, turn: usize, step: usize, text: &str, width: usize) -> Rc<[Hanging]> {
        let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(text);
        if let Some(done) = self.0.get(&(turn, step))
            && done.hash == hash
            && done.width == width
        {
            return Rc::clone(&done.lines);
        }
        let lines: Rc<[Hanging]> = render(text, width).into();
        let done = Rendered {
            hash,
            width,
            lines: Rc::clone(&lines),
        };
        self.0.insert((turn, step), done);
        lines
    }
}

/// `text` rendered, its tables fitted in `width` columns.
pub fn render(text: &str, width: usize) -> Vec<Hanging> {
    let text = expand_tabs(text);
    // The style of code in a line is that of the lines of a block too.
    let code = theme::Markdown.code();
    let options = Options::new(theme::Markdown)
        .table_row_dividers(true)
        .table_width(u16::try_from(width).unwrap_or(u16::MAX));
    tui_markdown::from_str_with_options(text.trim_matches('\n'), &options)
        .lines
        .into_iter()
        .map(|line| {
            let text: String = line.spans.iter().map(|s| s.content.as_ref()).collect();
            let at = prefix_len(&text);
            Hanging {
                prefix: slice_spans(&line.spans, 0, at),
                hang: text[..at]
                    .chars()
                    .map(|c| if c == '>' { c } else { ' ' })
                    .collect(),
                body: slice_spans(&line.spans, at, text.len()),
                style: if line.style == code {
                    theme::CODE_BLOCK
                } else {
                    line.style
                },
            }
        })
        .collect()
}

/// The bytes of `text` its quote and list markers take, with the
/// indentation around them.
fn prefix_len(text: &str) -> usize {
    let rest = text.trim_start_matches(['>', ' ']);
    let quotes = text.len() - rest.len();
    let digits = rest.len() - rest.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let marker = if rest.starts_with("- ") {
        2
    } else if digits > 0 && rest[digits..].starts_with(". ") {
        digits + 2
    } else {
        0
    };
    quotes + marker
}
