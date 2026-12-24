// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of text measured in columns.

use mh_mock::text::{slice_cols, truncate, wrap};

#[test]
fn wrap_breaks_at_spaces() {
    assert_eq!(wrap("one two three", 8), ["one two", "three"]);
}

#[test]
fn wrap_keeps_short_text() {
    assert_eq!(wrap("short", 10), ["short"]);
    assert_eq!(wrap("", 10), [""]);
}

#[test]
fn wrap_cuts_long_words() {
    assert_eq!(wrap("abcdefghij", 4), ["abcd", "efgh", "ij"]);
}

#[test]
fn wrap_keeps_the_indentation() {
    assert_eq!(
        wrap("    --> src/main.rs", 10),
        ["    -->", "src/main.r", "s"]
    );
}

#[test]
fn wrap_counts_wide_characters() {
    assert_eq!(wrap("日本語の", 5), ["日本", "語の"]);
}

#[test]
fn truncate_marks_the_cut() {
    assert_eq!(truncate("hello world", 8), "hello w…");
    assert_eq!(truncate("hello", 8), "hello");
    assert_eq!(truncate("日本語", 4), "日…");
}

#[test]
fn slice_cols_takes_the_columns() {
    assert_eq!(slice_cols("hello world", 6, 11), "world");
    assert_eq!(slice_cols("hello", 2, 100), "llo");
    assert_eq!(slice_cols("hello", 10, 20), "");
    assert_eq!(slice_cols("日本語", 2, 4), "本");
}
