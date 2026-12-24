// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the prompts kept across runs.

use std::io::Write;
use std::os::unix::fs::PermissionsExt;

use mh_tui::history::{History, MAX_HISTORY};

#[test]
fn prompts_come_back_whole_and_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("mh").join("history");

    let mut history = History::load(path.clone());
    assert!(history.entries().is_empty());
    assert!(!path.exists());

    history.record("   ").unwrap();
    assert!(!path.exists());
    history.record("first prompt").unwrap();
    history.record(" first prompt ").unwrap();
    history.record("line one\nline two").unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o600);

    assert_eq!(
        History::load(path).entries(),
        ["first prompt", "line one\nline two"]
    );
}

#[test]
fn a_line_cut_by_a_crash_is_skipped() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history");
    History::load(path.clone()).record("before").unwrap();
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    file.write_all(b"\"cut").unwrap();

    let mut history = History::load(path.clone());
    assert_eq!(history.entries(), ["before"]);
    history.record("after").unwrap();
    assert_eq!(History::load(path).entries(), ["before", "after"]);
}

#[test]
fn the_file_is_compacted_to_the_last_entries() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history");
    let mut history = History::load(path.clone());
    for i in 0..(MAX_HISTORY * 2 + 5) {
        history.record(&format!("cmd-{i}")).unwrap();
    }
    let lines = std::fs::read_to_string(&path).unwrap().lines().count();
    assert!(lines <= MAX_HISTORY + 10, "{lines} lines");
    let entries = History::load(path.clone()).entries().to_vec();
    assert_eq!(entries.len(), MAX_HISTORY);
    let last = format!("cmd-{}", MAX_HISTORY * 2 + 4);
    assert_eq!(entries.last(), Some(&last));

    // A prompt too long is not kept.
    history.record(&"x".repeat(32 << 10)).unwrap();
    assert_eq!(History::load(path).entries(), entries);
}

#[test]
fn compaction_keeps_the_prompts_of_another_instance() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("history");
    let (mut one, mut other) = (History::load(path.clone()), History::load(path.clone()));
    for i in 0..(MAX_HISTORY * 2 - 1) {
        one.record(&format!("cmd-{i}")).unwrap();
    }
    other.record("from the other").unwrap();
    // Rewrites the file.
    one.record("last").unwrap();

    let history = History::load(path);
    let entries = history.entries();
    assert_eq!(entries.len(), MAX_HISTORY);
    assert_eq!(entries[MAX_HISTORY - 2..], ["from the other", "last"]);
    assert_eq!(one.entries(), entries);
}

#[test]
fn without_a_file_prompts_stay_in_memory() {
    let mut history = History::default();
    history.record("hi").unwrap();
    assert_eq!(history.entries(), ["hi"]);
}
