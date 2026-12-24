// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The prompts sent before, kept in `~/.mh/history` as a JSON string per
//! line, so that a prompt of many lines stays one entry.

use std::fs::{File, OpenOptions};
use std::io::{self, BufWriter, Read, Seek, SeekFrom, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use mh_core::private_file::create_dir;

/// Most entries kept.
pub const MAX_HISTORY: usize = 200;

/// Lines of the file past which it is rewritten with the last entries.
const COMPACT_THRESHOLD: usize = MAX_HISTORY * 2;

/// Most bytes read from the end of the file.
const MAX_HISTORY_BYTES: usize = 1 << 20;

/// Longest entry kept.
const MAX_ENTRY_BYTES: usize = 16 << 10;

/// The prompts sent before, oldest first, and the file that keeps them.
#[derive(Debug, Default)]
pub struct History {
    /// The file; `None` keeps the entries in memory only.
    path: Option<PathBuf>,
    entries: Vec<String>,
    /// Lines in the file, to know when to compact it.
    lines: usize,
    /// Whether the file ends in the middle of a line.
    needs_newline: bool,
}

impl History {
    /// The history kept in `path`, if any. A missing file is empty, and
    /// lines that are not a JSON string are skipped.
    pub fn load(path: PathBuf) -> Self {
        let mut history = Self {
            path: Some(path),
            ..Self::default()
        };
        let Some((raw, cut)) = history.path.as_deref().and_then(read_tail) else {
            return history;
        };
        history.needs_newline = !raw.is_empty() && !raw.ends_with(b"\n");
        for line in String::from_utf8_lossy(&raw).lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            history.lines += 1;
            if let Ok(entry) = serde_json::from_str::<String>(line) {
                history.push(entry.trim());
            }
        }
        if cut {
            history.lines = COMPACT_THRESHOLD;
        }
        history
    }

    /// The entries, oldest first.
    pub fn entries(&self) -> &[String] {
        &self.entries
    }

    /// Add `entry` and save it. Blank entries and the last one again are
    /// skipped.
    pub fn record(&mut self, entry: &str) -> io::Result<()> {
        let entry = entry.trim();
        if !self.push(entry) {
            return Ok(());
        }
        let Some(path) = self.path.clone() else {
            return Ok(());
        };
        if self.lines + 1 >= COMPACT_THRESHOLD {
            // What other instances wrote since the file was read stays.
            *self = Self::load(path);
            self.push(entry);
            self.compact()
        } else {
            self.append(entry)
        }
    }

    fn push(&mut self, entry: &str) -> bool {
        if entry.is_empty()
            || entry.len() > MAX_ENTRY_BYTES
            || self.entries.last().is_some_and(|last| last == entry)
        {
            return false;
        }
        if self.entries.len() >= MAX_HISTORY {
            self.entries.remove(0);
        }
        self.entries.push(entry.to_owned());
        true
    }

    fn append(&mut self, entry: &str) -> io::Result<()> {
        let mut writer = self.open(false)?;
        if self.needs_newline {
            writer.write_all(b"\n")?;
        }
        write_entry(&mut writer, entry)?;
        writer.flush()?;
        self.needs_newline = false;
        self.lines += 1;
        Ok(())
    }

    /// Rewrite the file with the entries alone.
    fn compact(&mut self) -> io::Result<()> {
        let mut writer = self.open(true)?;
        for entry in &self.entries {
            write_entry(&mut writer, entry)?;
        }
        writer.flush()?;
        self.lines = self.entries.len();
        self.needs_newline = false;
        Ok(())
    }

    /// The file, for the user only, emptied when `truncate`, else to
    /// append to.
    fn open(&self, truncate: bool) -> io::Result<BufWriter<File>> {
        let path = self.path.as_deref().ok_or(io::ErrorKind::NotFound)?;
        if let Some(parent) = path.parent() {
            create_dir(parent)?;
        }
        let file = OpenOptions::new()
            .create(true)
            .append(!truncate)
            .write(true)
            .truncate(truncate)
            .mode(0o600)
            .open(path)?;
        Ok(BufWriter::new(file))
    }
}

fn write_entry(writer: &mut impl Write, entry: &str) -> io::Result<()> {
    serde_json::to_writer(&mut *writer, entry)?;
    writer.write_all(b"\n")
}

/// The last [`MAX_HISTORY_BYTES`] of the regular file `path`, from the
/// start of a line, and whether the file holds more.
fn read_tail(path: &Path) -> Option<(Vec<u8>, bool)> {
    // Not a FIFO, which would block the open.
    if !path.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let len = file.metadata().ok()?.len();
    let cut = len > MAX_HISTORY_BYTES as u64;
    if cut {
        file.seek(SeekFrom::End(-(MAX_HISTORY_BYTES as i64))).ok()?;
    }
    let mut raw = Vec::new();
    file.take(MAX_HISTORY_BYTES as u64)
        .read_to_end(&mut raw)
        .ok()?;
    if cut && let Some(end) = raw.iter().position(|&b| b == b'\n') {
        raw.drain(..=end);
    }
    Some((raw, cut))
}
