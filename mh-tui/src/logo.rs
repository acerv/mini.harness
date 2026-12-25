// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! What the conversation shows before its first prompt.

use ratatui::text::{Line, Span};

use crate::theme;

/// `mh` in block letters: the `m`, then the `h`, of each row.
const LETTERS: [(&str, &str); 3] = [("█▄ ▄█", "█  █"), ("█ ▀ █", "█▀▀█"), ("█   █", "█  █")];

/// The logo, then the name and the version of `mh`.
pub fn lines() -> Vec<Line<'static>> {
    let logo = LETTERS.iter().map(|&(m, h)| {
        Line::from(vec![
            Span::styled(m, theme::PROMPT),
            Span::raw(" "),
            Span::styled(h, theme::ACCENT),
        ])
    });
    let name = concat!("mini.harness ", env!("CARGO_PKG_VERSION"));
    logo.chain([Line::default(), Line::styled(name, theme::MUTED)])
        .collect()
}
