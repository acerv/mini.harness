// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The files of the project at a point in time, which `/undo` compares
//! them with.
//!
//! The files are only read, never through a symbolic link, and only when
//! they are regular files.

use std::collections::HashMap;
use std::fs::{File, Metadata};
use std::io::{self, Read};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use ignore::WalkBuilder;
use rustix::fs::OFlags;

/// Most files looked at, in the snapshot and in each walk.
pub const MAX_FILES: usize = 50_000;

/// Largest file whose text the snapshot keeps.
pub const MAX_TEXT_BYTES: u64 = 1024 * 1024;

/// Most bytes of text the snapshot keeps in all.
pub const MAX_SNAPSHOT_BYTES: u64 = 64 * 1024 * 1024;

/// Why the text of a file that cannot be read is not known.
const UNREADABLE: &str = "cannot be read";

/// Why the text of a file over [`MAX_TEXT_BYTES`], or over what is left
/// of [`MAX_SNAPSHOT_BYTES`], is not kept.
pub(crate) const TOO_LARGE: &str = "too large to keep";

/// What a file holds, as far as it can be put back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Content {
    Text(Arc<str>),
    /// Not kept, for this reason.
    Opaque(&'static str),
}

/// What tells that a file changed: its size, and when its inode changed,
/// which no program can set back. Its permissions are kept with them, to
/// make the file again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Stamp {
    pub(crate) len: u64,
    pub(crate) ctime: (i64, i64),
    pub(crate) mode: u32,
}

impl Stamp {
    fn of(meta: &Metadata) -> Self {
        Self {
            len: meta.len(),
            ctime: (meta.ctime(), meta.ctime_nsec()),
            mode: meta.mode(),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Entry {
    pub(crate) stamp: Stamp,
    pub(crate) content: Content,
}

/// The files of a folder at a point in time.
pub struct Snapshot {
    pub(crate) root: PathBuf,
    pub(crate) files: HashMap<PathBuf, Entry>,
    /// See [`recent`]: from the start of the snapshot.
    recent: i64,
}

impl Snapshot {
    /// Read the files of `root`, as `git` would list them, but keeping the
    /// hidden ones and the ones not committed: what `.gitignore` leaves
    /// out is not looked at, even outside a git repository.
    pub fn take(root: &Path) -> Self {
        let recent = recent();
        let mut files = HashMap::new();
        let mut budget = MAX_SNAPSHOT_BYTES;
        walk(root, |path, stamp| {
            let entry = if stamp.len > MAX_TEXT_BYTES || stamp.len > budget {
                Entry {
                    stamp,
                    content: Content::Opaque(TOO_LARGE),
                }
            } else {
                let Some((stamp, content)) = read(&root.join(&path)) else {
                    return;
                };
                if let Content::Text(text) = &content {
                    budget -= (text.len() as u64).min(budget);
                }
                Entry { stamp, content }
            };
            files.insert(path, entry);
        });
        Self {
            root: root.to_owned(),
            files,
            recent,
        }
    }

    /// Whether a file still holds what `old` was read with, telling by its
    /// `stamp` now. Not for one changed while the snapshot was taken, whose
    /// text is known: it could have changed again since, in the same tick.
    pub(crate) fn unchanged(&self, old: &Entry, stamp: Stamp) -> bool {
        old.stamp == stamp
            && (old.stamp.ctime.0 < self.recent || matches!(old.content, Content::Opaque(_)))
    }
}

/// The time, in seconds, from which a file whose inode changed may change
/// again in the same tick of the clock, keeping the same stamp.
fn recent() -> i64 {
    let now = SystemTime::now().duration_since(UNIX_EPOCH);
    now.unwrap_or_default().as_secs() as i64 - 1
}

/// Call `f` with the path, relative to `root`, and the stamp of each
/// regular file of `root`, up to [`MAX_FILES`]: returns whether there were
/// more.
pub(crate) fn walk(root: &Path, mut f: impl FnMut(PathBuf, Stamp)) -> bool {
    let walker = WalkBuilder::new(root)
        .hidden(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    let mut count = 0;
    for entry in walker.filter_map(Result::ok) {
        if !entry.file_type().is_some_and(|t| t.is_file()) {
            continue;
        }
        if count == MAX_FILES {
            return true;
        }
        count += 1;
        let (Ok(path), Ok(meta)) = (entry.path().strip_prefix(root), entry.metadata()) else {
            continue;
        };
        f(path.to_owned(), Stamp::of(&meta));
    }
    false
}

/// The stamp and content of the regular file at `path`, `None` when it is
/// gone or is not one. Never follows a symbolic link, nor blocks on a FIFO
/// put in place of the file.
pub(crate) fn read(path: &Path) -> Option<(Stamp, Content)> {
    let file = File::options()
        .read(true)
        .custom_flags((OFlags::NOFOLLOW | OFlags::NONBLOCK).bits() as i32)
        .open(path);
    let mut file = match file {
        Ok(file) => file,
        Err(err) if err.kind() == io::ErrorKind::NotFound => return None,
        // There, but not to read: taken for a missing file, undoing would
        // delete it once it can be read.
        Err(_) => {
            let meta = std::fs::symlink_metadata(path).ok()?;
            return meta
                .is_file()
                .then(|| (Stamp::of(&meta), Content::Opaque(UNREADABLE)));
        }
    };
    let meta = file.metadata().ok()?;
    if !meta.is_file() {
        return None;
    }
    let stamp = Stamp::of(&meta);
    if meta.len() > MAX_TEXT_BYTES {
        return Some((stamp, Content::Opaque(TOO_LARGE)));
    }
    let mut bytes = Vec::with_capacity(meta.len() as usize);
    let content = match file
        .by_ref()
        .take(MAX_TEXT_BYTES + 1)
        .read_to_end(&mut bytes)
    {
        Err(_) => Content::Opaque(UNREADABLE),
        Ok(_) => content_of(&bytes),
    };
    Some((stamp, content))
}

/// What `bytes`, all a file holds, are as far as they can be put back.
fn content_of(bytes: &[u8]) -> Content {
    if bytes.len() as u64 > MAX_TEXT_BYTES {
        return Content::Opaque(TOO_LARGE);
    }
    match std::str::from_utf8(bytes) {
        Ok(text) if !bytes.contains(&0) => Content::Text(text.into()),
        _ => Content::Opaque("binary file"),
    }
}
