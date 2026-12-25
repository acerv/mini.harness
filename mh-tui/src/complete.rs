// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The list under the prompt that completes what is typed: the files a
//! prompt names with `@`.

use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use ratatui::text::Line;

use crate::footer::choice;

/// Most rows of the list that show.
pub const MAX_COMPLETION_ROWS: usize = 10;

/// Most files of the workspace offered after `@`.
const MAX_FILES: usize = 10_000;

/// Most files matching what follows `@` in the list.
const MAX_FILE_ITEMS: usize = 50;

/// A choice of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    /// The text of the prompt once it is chosen.
    pub insert: String,
}

#[derive(Debug, Default)]
pub struct Completion {
    /// The text the items were found for.
    last_input: String,
    items: Vec<Item>,
    selected: usize,
    /// Whether Esc closed the list, until the text changes.
    dismissed: bool,
    /// The folder whose files `@` offers.
    root: Option<PathBuf>,
    /// Its files, listed the first time `@` needs them.
    files: Option<Vec<String>>,
}

impl Completion {
    /// A list that offers the files of `root` after `@`.
    pub fn new(root: PathBuf) -> Self {
        Self {
            root: Some(root),
            ..Self::default()
        }
    }

    pub fn is_open(&self) -> bool {
        !self.dismissed && !self.items.is_empty()
    }

    pub fn rows(&self) -> usize {
        if self.is_open() {
            self.items.len().min(MAX_COMPLETION_ROWS)
        } else {
            0
        }
    }

    pub fn selected(&self) -> Option<&Item> {
        self.is_open()
            .then(|| self.items.get(self.selected))
            .flatten()
    }

    pub fn dismiss(&mut self) {
        self.dismissed = true;
    }

    /// List the files again the next time `@` needs them, as commands may
    /// have changed them.
    pub fn forget_files(&mut self) {
        self.files = None;
    }

    /// Find the items for `input`, the text of the prompt, when it changed.
    pub fn update(&mut self, input: &str) {
        if input == self.last_input {
            return;
        }
        self.last_input.clear();
        self.last_input.push_str(input);
        self.dismissed = false;
        self.selected = 0;
        self.items.clear();
        if let Some((start, fragment)) = trailing_mention(input) {
            self.complete_file(&input[..start], fragment);
        }
    }

    /// Offer the files whose path holds `fragment`, the ones whose name
    /// starts with it first, to follow `before` and `@`.
    fn complete_file(&mut self, before: &str, fragment: &str) {
        let Some(root) = &self.root else {
            return;
        };
        let files = self.files.get_or_insert_with(|| list_files(root));
        let fragment = fragment.to_lowercase();
        let mut matches: Vec<(bool, &String)> = files
            .iter()
            .filter_map(|path| {
                let lower = path.to_lowercase();
                lower.contains(&fragment).then(|| {
                    let name = lower.rsplit('/').next().unwrap_or(&lower);
                    (!name.starts_with(&fragment), path)
                })
            })
            .collect();
        matches.sort_by_key(|&(other, path)| (other, path.len()));
        self.items = matches
            .into_iter()
            .take(MAX_FILE_ITEMS)
            .map(|(_, path)| Item {
                label: format!("@{path}"),
                insert: format!("{before}@{path} "),
            })
            .collect();
    }

    pub fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    pub fn move_down(&mut self) {
        self.selected = (self.selected + 1).min(self.items.len().saturating_sub(1));
    }

    /// The rows that show in `width` columns, scrolled to the item picked.
    pub fn lines(&self, width: usize) -> Vec<Line<'static>> {
        let shown = self.rows();
        let scroll = self.selected.saturating_sub(shown.saturating_sub(1));
        let items = self.items.iter().enumerate().skip(scroll).take(shown);
        items
            .map(|(i, item)| choice(&item.label, i == self.selected, width))
            .collect()
    }
}

/// Where the `@` word `input` ends with starts, and what follows `@`.
fn trailing_mention(input: &str) -> Option<(usize, &str)> {
    let word = input.rsplit(char::is_whitespace).next()?;
    let start = input.len() - word.len();
    word.strip_prefix('@').map(|fragment| (start, fragment))
}

/// The files below `root`, relative to it, without the ones git or a
/// hidden name leaves out.
fn list_files(root: &Path) -> Vec<String> {
    WalkBuilder::new(root)
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.file_type().is_some_and(|t| t.is_file()))
        .filter_map(|entry| {
            let path = entry.path().strip_prefix(root).ok()?;
            path.to_str().map(str::to_owned)
        })
        .take(MAX_FILES)
        .collect()
}
