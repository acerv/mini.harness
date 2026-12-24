// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Text shown to the user.

use std::borrow::Cow;
use std::time::Duration;

/// Characters of a line [`summary`] keeps.
const SUMMARY_LEN: usize = 120;

/// The line telling the user the final text of the model is not whole.
pub const TRUNCATED_NOTICE: &str = "[reply cut at the token limit of the model]";

/// The line telling the user a failed model request is retried.
pub fn retry_notice(attempt: u32, delay: Duration, reason: &str) -> String {
    format!("[{reason} · retry {attempt} in {delay:.0?}]")
}

/// The line telling the user old tool outputs were dropped to fit the
/// context window.
pub fn pruned_notice(count: usize) -> String {
    format!("[request too large: removed {count} old tool outputs]")
}

/// First line of `text`, cut to [`SUMMARY_LEN`] characters.
pub fn summary(text: &str) -> String {
    let line = text.lines().next().unwrap_or_default();
    match line.char_indices().nth(SUMMARY_LEN) {
        Some((end, _)) => format!("{}…", &line[..end]),
        None => line.to_owned(),
    }
}

/// `text` without control characters but newlines and tabs, to print it
/// as it is: text from the model or from commands could otherwise send
/// escape sequences to the terminal, such as one that sets the clipboard.
pub fn printable(text: &str) -> Cow<'_, str> {
    let control = |c: char| c.is_control() && c != '\n' && c != '\t';
    if text.contains(control) {
        Cow::Owned(text.chars().filter(|&c| !control(c)).collect())
    } else {
        Cow::Borrowed(text)
    }
}
