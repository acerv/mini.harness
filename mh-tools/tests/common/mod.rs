// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

use std::ffi::OsStr;
use std::path::Path;

pub fn p(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

/// Set `$HOME` to `home`, or unset it.
///
/// Call it from one test per binary only: the other tests read the
/// environment through std alone, which locks it.
#[allow(dead_code)] // Not every test binary changes $HOME.
pub fn set_home(home: Option<&OsStr>) {
    // SAFETY: no other thread changes the environment, nor reads it but
    // through std (see above).
    unsafe {
        match home {
            Some(home) => std::env::set_var("HOME", home),
            None => std::env::remove_var("HOME"),
        }
    }
}
