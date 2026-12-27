// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Text measured in terminal columns.

use std::borrow::Cow;
use std::fmt;
use std::path::Path;

use ratatui::text::Span;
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

/// `spans` cut into rows as [`wrap`] cuts their text, each piece keeping
/// the style of its span.
pub fn wrap_spans(spans: &[Span], width: usize) -> Vec<Vec<Span<'static>>> {
    let text: String = spans.iter().map(|s| s.content.as_ref()).collect();
    wrap(&text, width)
        .into_iter()
        .map(|row| {
            let start = row.as_ptr().addr() - text.as_ptr().addr();
            slice_spans(spans, start, start + row.len())
        })
        .collect()
}

/// The pieces of `spans` between the bytes `from` and `to` of their text.
pub fn slice_spans(spans: &[Span], from: usize, to: usize) -> Vec<Span<'static>> {
    let mut pieces = Vec::new();
    let mut at = 0;
    for span in spans {
        let end = at + span.content.len();
        let (start, stop) = (from.max(at), to.min(end));
        if start < stop {
            let piece = span.content[start - at..stop - at].to_owned();
            pieces.push(Span::styled(piece, span.style));
        }
        at = end;
    }
    pieces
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

/// The first line of `text` in at most `width` columns, ending with `…`
/// when there is more.
pub fn first_line(text: &str, width: usize) -> Cow<'_, str> {
    match text.split_once('\n') {
        Some((line, _)) => Cow::Owned(truncate(&format!("{line} …"), width).into_owned()),
        None => truncate(text, width),
    }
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

/// `text` with its tabs turned into spaces, as the terminal drops them;
/// the stops start again on each line.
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
        } else if ch == '\n' {
            out.push(ch);
            col = 0;
        } else {
            out.push(ch);
            col += char_width(ch);
        }
    }
    Cow::Owned(out)
}

/// A count of tokens, in thousands or millions past them: `12.3K`.
pub struct Tokens(pub u64);

impl fmt::Display for Tokens {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let (tenth_unit, suffix) = if self.0 >= 1_000_000 {
            (100_000, 'M')
        } else if self.0 >= 1_000 {
            (100, 'K')
        } else {
            return write!(f, "{}", self.0);
        };
        let tenths = self.0 / tenth_unit;
        let (whole, frac) = (tenths / 10, tenths % 10);
        if frac == 0 {
            write!(f, "{whole}{suffix}")
        } else {
            write!(f, "{whole}.{frac}{suffix}")
        }
    }
}

/// `path` with `~` for the home folder.
pub fn tilde(path: &Path) -> String {
    let home = std::env::var_os("HOME").filter(|home| !home.is_empty());
    match home.and_then(|home| path.strip_prefix(home).ok()) {
        Some(rest) if rest.as_os_str().is_empty() => "~".to_owned(),
        Some(rest) => format!("~/{}", rest.display()),
        None => path.display().to_string(),
    }
}
