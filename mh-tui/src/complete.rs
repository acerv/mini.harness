// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The list under the prompt that completes what is typed: the commands
//! after `/`, the thinking efforts after `/thinking`, and the files a
//! prompt names with `@`.

use std::path::{Path, PathBuf};

use ignore::WalkBuilder;
use mh_core::{Command, Skill, Thinking};
use ratatui::text::Line;
use unicode_width::UnicodeWidthStr;

use crate::footer::choice;
use crate::slash::{COMMANDS, THINKING_LEVELS, is_builtin};

/// Most rows of the list that show.
pub const MAX_COMPLETION_ROWS: usize = 10;

/// Most files of the workspace offered after `@`.
const MAX_FILES: usize = 10_000;

/// Most files matching what follows `@` in the list.
const MAX_FILE_ITEMS: usize = 50;

/// Columns between a label and its description.
const DETAIL_GAP: usize = 2;

/// A choice of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub label: String,
    /// What it does, after the label.
    pub detail: String,
    /// The text of the prompt once it is chosen.
    pub insert: String,
}

#[derive(Debug, Default)]
pub struct Completion {
    /// The text the items were found for.
    last_input: String,
    items: Vec<Item>,
    selected: usize,
    /// Whether the arrows moved in the list since it opened.
    navigated: bool,
    /// Whether Esc closed the list, until the text changes.
    dismissed: bool,
    /// The folder whose files `@` offers.
    root: Option<PathBuf>,
    /// Its files, listed the first time `@` needs them.
    files: Option<Vec<String>>,
    /// The thinking efforts the model takes, when its provider says.
    thinking_levels: Option<Vec<Thinking>>,
    /// The names and descriptions of the custom commands, then of the
    /// skills, `/name` runs.
    custom: Vec<(String, String, &'static str)>,
}

impl Completion {
    /// Offer the files of `root` after `@`.
    pub fn set_root(&mut self, root: PathBuf) {
        self.root = Some(root);
        self.files = None;
    }

    /// Offer `/name` for each of `commands` and `skills`, but for the ones
    /// another command hides.
    pub fn set_custom(&mut self, commands: &[Command], skills: &[Skill]) {
        self.custom.clear();
        let all = (commands.iter().map(|c| (&c.name, &c.description, "[args]")))
            .chain(skills.iter().map(|s| (&s.name, &s.description, "[task]")));
        for (name, description, arg) in all {
            if !is_builtin(name) && !self.is_custom(name) {
                self.custom.push((name.clone(), description.clone(), arg));
            }
        }
    }

    /// Whether `/name` runs a custom command or asks for a skill.
    pub fn is_custom(&self, name: &str) -> bool {
        self.custom.iter().any(|(custom, ..)| custom == name)
    }

    pub fn thinking_levels(&self) -> Option<&[Thinking]> {
        self.thinking_levels.as_deref()
    }

    /// Offer only `levels` after `/thinking`, or every level with `None`.
    pub fn set_thinking_levels(&mut self, levels: Option<Vec<Thinking>>) {
        self.thinking_levels = levels;
    }

    /// Whether the arrows moved in the list since it opened.
    pub fn navigated(&self) -> bool {
        self.navigated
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
        self.navigated = false;
        self.selected = 0;
        self.items.clear();
        if let Some((start, fragment)) = trailing_mention(input) {
            self.complete_file(&input[..start], fragment);
        } else if input.starts_with('/') && !input.contains('\n') {
            self.complete_command(input);
        }
    }

    /// Offer the commands whose name starts with what follows `/` in
    /// `input`, or the thinking efforts after `/thinking`.
    fn complete_command(&mut self, input: &str) {
        let Some((command, rest)) = input.split_once(' ') else {
            let prefix = input[1..].to_ascii_lowercase();
            for spec in COMMANDS
                .iter()
                .filter(|spec| spec.name.starts_with(&prefix))
            {
                let space = if spec.arg.is_some() { " " } else { "" };
                self.items.push(Item {
                    label: spec.label(),
                    detail: spec.description.to_owned(),
                    insert: format!("/{}{space}", spec.name),
                });
            }
            for (name, description, arg) in &self.custom {
                if name.starts_with(&prefix) {
                    self.items.push(Item {
                        label: format!("/{name} {arg}"),
                        detail: description.clone(),
                        insert: format!("/{name} "),
                    });
                }
            }
            return;
        };
        if !command.eq_ignore_ascii_case("/thinking") || rest.contains(char::is_whitespace) {
            return;
        }
        let prefix = rest.to_ascii_lowercase();
        let takes = |level| {
            self.thinking_levels
                .as_ref()
                .is_none_or(|l| l.contains(&level))
        };
        for &(level, detail) in THINKING_LEVELS {
            if takes(level) && level.as_str().starts_with(&prefix) {
                self.items.push(Item {
                    label: format!("/thinking {level}"),
                    detail: detail.to_owned(),
                    insert: format!("/thinking {level}"),
                });
            }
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
                detail: String::new(),
                insert: format!("{before}@{path} "),
            })
            .collect();
    }

    pub fn move_up(&mut self) {
        self.selected = self.selected.saturating_sub(1);
        self.navigated = true;
    }

    pub fn move_down(&mut self) {
        self.selected = (self.selected + 1).min(self.items.len().saturating_sub(1));
        self.navigated = true;
    }

    /// The rows that show in `width` columns, scrolled to the item picked,
    /// the descriptions in a column of their own.
    pub fn lines(&self, width: usize) -> Vec<Line<'static>> {
        let shown = self.rows();
        let scroll = self.selected.saturating_sub(shown.saturating_sub(1));
        let column = self
            .items
            .iter()
            .map(|i| i.label.width())
            .max()
            .unwrap_or(0)
            + DETAIL_GAP;
        let items = self.items.iter().enumerate().skip(scroll).take(shown);
        items
            .map(|(i, item)| {
                let detail = match item.detail.as_str() {
                    "" => String::new(),
                    detail => format!("{}{detail}", " ".repeat(column - item.label.width())),
                };
                choice(&item.label, &detail, i == self.selected, width)
            })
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
