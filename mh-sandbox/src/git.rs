// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The repository of the project.

use std::fs;
use std::io::{self, ErrorKind};
use std::path::Path;

use crate::{Access, Context, Grants, refused};

/// What the repository in `project` grants, if there is one: commits change
/// `.git`, but its hooks and config, which can run commands out of the
/// sandbox, are read-only.
///
/// Something confined earlier may have written `.git` to have another
/// folder granted: nothing there may lead elsewhere, so the `.git` files of
/// worktrees and submodules are refused.
pub fn grants(project: &Path) -> io::Result<Grants> {
    let git = project.join(".git");
    let mut grants = Grants::new();
    match file_type(&git)? {
        None => return Ok(grants),
        Some(kind) if kind.is_dir() => {}
        Some(_) => return Err(refused(&git, "is not a folder: a worktree or a submodule?")),
    }

    let hooks = git.join("hooks");
    if file_type(&hooks)?.is_none() {
        fs::create_dir(&hooks).context(hooks.display())?;
    }
    if !file_type(&hooks)?.is_some_and(|kind| kind.is_dir()) {
        return Err(refused(&hooks, "is not a folder"));
    }
    grants.insert(hooks, Access::Read);

    for (name, required) in [("config", true), ("config.worktree", false)] {
        let config = git.join(name);
        match file_type(&config)? {
            Some(kind) if kind.is_file() => {
                grants.insert(config, Access::Read);
            }
            None if !required => {}
            _ => return Err(refused(&config, "is not a file")),
        }
    }
    // A mount of its own, .git can not be replaced.
    grants.insert(git, Access::Write);
    Ok(grants)
}

/// The type of `path` itself, not of what a symlink leads to.
fn file_type(path: &Path) -> io::Result<Option<fs::FileType>> {
    match path.symlink_metadata() {
        Ok(metadata) => Ok(Some(metadata.file_type())),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(err).context(path.display()),
    }
}
