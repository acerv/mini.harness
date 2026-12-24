// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Text measured in terminal columns.

use std::borrow::Cow;

use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

fn char_width(ch: char) -> usize {
    ch.width().unwrap_or(0)
}

/// `text` cut into rows of at most `width` columns, at the last space
/// when there is one past the indentation, anywhere otherwise.
pub fn wrap(text: &str, width: usize) -> Vec<&str> {
    let width = width.max(1);
    let mut rows = Vec::new();
    let mut start = 0;
    let mut cols = 0;
    for (i, ch) in text.char_indices() {
        let w = char_width(ch);
        while cols + w > width && i > start {
            let row = &text[start..i];
            let indent = row.len() - row.trim_start().len();
            match row.rfind(' ').filter(|&p| p > indent) {
                Some(p) => {
                    rows.push(&row[..p]);
                    start += p + 1;
                }
                None => {
                    rows.push(row);
                    start = i;
                }
            }
            cols = text[start..i].width();
        }
        cols += w;
    }
    rows.push(&text[start..]);
    rows
}

/// `text` in at most `width` columns, ending with `…` when cut.
pub fn truncate(text: &str, width: usize) -> Cow<'_, str> {
    if text.width() <= width {
        return Cow::Borrowed(text);
    }
    let mut out = String::new();
    let mut cols = 0;
    for ch in text.chars() {
        let w = char_width(ch);
        if cols + w + 1 > width {
            break;
        }
        out.push(ch);
        cols += w;
    }
    if width > 0 {
        out.push('…');
    }
    Cow::Owned(out)
}

/// The part of `text` between the columns `from` and `to`: a character
/// counts when it starts in it.
pub fn slice_cols(text: &str, from: usize, to: usize) -> &str {
    let mut cols = 0;
    let mut start = text.len();
    let mut end = text.len();
    for (i, ch) in text.char_indices() {
        if cols >= from && start == text.len() {
            start = i;
        }
        if cols >= to {
            end = i;
            break;
        }
        cols += char_width(ch);
    }
    &text[start.min(end)..end]
}

/// Columns between the tab stops of tool output.
pub const TAB_WIDTH: usize = 4;

/// `text` with its tabs turned into spaces, as the terminal drops them.
pub fn expand_tabs(text: &str) -> Cow<'_, str> {
    if !text.contains('\t') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len() + TAB_WIDTH);
    let mut col = 0;
    for ch in text.chars() {
        if ch == '\t' {
            let spaces = TAB_WIDTH - col % TAB_WIDTH;
            out.extend(std::iter::repeat_n(' ', spaces));
            col += spaces;
        } else {
            out.push(ch);
            col += char_width(ch);
        }
    }
    Cow::Owned(out)
}
