// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The colors of the UI: Tokyo Night, its backgrounds included, so that
//! it looks the same whatever the colors of the terminal. The styles are
//! those of the night variant; [`to_day`] turns a drawn screen into the
//! day variant, for light terminals.

use mh_core::Thinking;
use ratatui::buffer::Buffer;
use ratatui::style::{Color, Modifier, Style};

use crate::model::Status;

/// The colors of Tokyo Night, night variant.
mod palette {
    use ratatui::style::Color;

    /// #1a1b26.
    pub const BG: Color = Color::Rgb(26, 27, 38);
    /// #16161e.
    pub const BG_DARK: Color = Color::Rgb(22, 22, 30);
    /// #292e42.
    pub const BG_HIGHLIGHT: Color = Color::Rgb(41, 46, 66);
    /// #283457.
    pub const BG_VISUAL: Color = Color::Rgb(40, 52, 87);
    /// #3d59a1.
    pub const BG_SEARCH: Color = Color::Rgb(61, 89, 161);
    /// #c0caf5.
    pub const FG: Color = Color::Rgb(192, 202, 245);
    /// #a9b1d6.
    pub const FG_DARK: Color = Color::Rgb(169, 177, 214);
    /// #3b4261.
    pub const FG_GUTTER: Color = Color::Rgb(59, 66, 97);
    /// #565f89.
    pub const COMMENT: Color = Color::Rgb(86, 95, 137);
    /// #737aa2.
    pub const DARK5: Color = Color::Rgb(115, 122, 162);
    /// #7aa2f7.
    pub const BLUE: Color = Color::Rgb(122, 162, 247);
    /// #7dcfff.
    pub const CYAN: Color = Color::Rgb(125, 207, 255);
    /// #bb9af7.
    pub const MAGENTA: Color = Color::Rgb(187, 154, 247);
    /// #9d7cd8.
    pub const PURPLE: Color = Color::Rgb(157, 124, 216);
    /// #9ece6a.
    pub const GREEN: Color = Color::Rgb(158, 206, 106);
    /// #f7768e.
    pub const RED: Color = Color::Rgb(247, 118, 142);
    /// #db4b4b.
    pub const RED1: Color = Color::Rgb(219, 75, 75);
    /// #73daca.
    pub const GREEN1: Color = Color::Rgb(115, 218, 202);
    /// #ff9e64.
    pub const ORANGE: Color = Color::Rgb(255, 158, 100);
    /// #e0af68.
    pub const YELLOW: Color = Color::Rgb(224, 175, 104);
    /// #20303b.
    pub const DIFF_ADD: Color = Color::Rgb(32, 48, 59);
    /// #37222c.
    pub const DIFF_DELETE: Color = Color::Rgb(55, 34, 44);
}

use palette::*;

/// The colors of the day variant that replace those of the night one.
const DAY: [(Color, Color); 22] = [
    (BG, Color::from_u32(0xe1e2e7)),
    (BG_DARK, Color::from_u32(0xd0d5e3)),
    (BG_HIGHLIGHT, Color::from_u32(0xc4c8da)),
    (BG_VISUAL, Color::from_u32(0xb7c1e3)),
    (BG_SEARCH, Color::from_u32(0x7890dd)),
    (FG, Color::from_u32(0x3760bf)),
    (FG_DARK, Color::from_u32(0x6172b0)),
    (FG_GUTTER, Color::from_u32(0xa8aecb)),
    (COMMENT, Color::from_u32(0x848cb5)),
    (DARK5, Color::from_u32(0x68709a)),
    (BLUE, Color::from_u32(0x2e7de9)),
    (CYAN, Color::from_u32(0x007197)),
    (MAGENTA, Color::from_u32(0x9854f1)),
    (PURPLE, Color::from_u32(0x7847bd)),
    (GREEN, Color::from_u32(0x587539)),
    (RED, Color::from_u32(0xf52a65)),
    (RED1, Color::from_u32(0xc64343)),
    (GREEN1, Color::from_u32(0x387068)),
    (ORANGE, Color::from_u32(0xb15c00)),
    (YELLOW, Color::from_u32(0x8c6c3e)),
    (DIFF_ADD, Color::from_u32(0xb7ced5)),
    (DIFF_DELETE, Color::from_u32(0xdababe)),
];

/// Turn the colors of the night variant in `buffer` into those of the day
/// variant.
pub fn to_day(buffer: &mut Buffer) {
    let day = |color: Color| {
        let found = DAY.iter().find(|(night, _)| *night == color);
        found.map_or(color, |&(_, day)| day)
    };
    for cell in &mut buffer.content {
        cell.fg = day(cell.fg);
        cell.bg = day(cell.bg);
    }
}

/// The base of the transcript and the footer.
pub const BASE: Style = Style::new().fg(FG).bg(BG);
/// The base of the tree, darker, as a side bar.
pub const SIDEBAR: Style = Style::new().fg(FG_DARK).bg(BG_DARK);

pub const ACCENT: Style = Style::new().fg(CYAN);
pub const PROMPT: Style = Style::new().fg(BLUE).add_modifier(Modifier::BOLD);
pub const USER: Style = Style::new()
    .fg(FG)
    .bg(BG_VISUAL)
    .add_modifier(Modifier::BOLD);
pub const MUTED: Style = Style::new().fg(COMMENT);
/// Tool output: dim, but readable.
pub const OUTPUT: Style = Style::new().fg(DARK5);
/// What the model thinks.
pub const THOUGHT: Style = MUTED.add_modifier(Modifier::ITALIC);
pub const TOOL: Style = Style::new().fg(BLUE).add_modifier(Modifier::BOLD);
pub const TOOL_ARG: Style = Style::new().fg(FG_DARK);
pub const SUCCESS: Style = Style::new().fg(GREEN1);
pub const FAILURE: Style = Style::new().fg(ORANGE).add_modifier(Modifier::BOLD);
pub const WARN: Style = Style::new().fg(YELLOW);
/// A warning next to the logo, as missing credentials.
pub const LOGO_WARN: Style = Style::new().fg(PURPLE);
pub const BORDER_IDLE: Style = Style::new().fg(FG_GUTTER);
pub const BORDER_BUSY: Style = Style::new().fg(BLUE);
pub const PLAN: Style = Style::new().fg(MAGENTA);
pub const ADD: Style = Style::new().fg(GREEN1);
pub const REMOVE: Style = Style::new().fg(RED);
pub const ADD_LINE: Style = Style::new().bg(DIFF_ADD);
pub const REMOVE_LINE: Style = Style::new().bg(DIFF_DELETE);
pub const SELECTION: Style = Style::new().bg(BG_SEARCH);
/// Text the search found, and the match gone to.
pub const MATCH: Style = Style::new().fg(FG).bg(BG_SEARCH);
pub const FOUND: Style = Style::new().fg(BG_DARK).bg(ORANGE);

/// The background of the block under the mouse.
pub const HOVER: Color = BG_HIGHLIGHT;
/// The background of the block picked with the keys or in the tree.
pub const PICKED: Color = BG_VISUAL;

/// The styles of Markdown.
#[derive(Clone, Copy, Debug, Default)]
pub struct Markdown;

impl tui_markdown::StyleSheet for Markdown {
    fn heading(&self, level: u8) -> Style {
        let style = Style::new().add_modifier(Modifier::BOLD);
        match level {
            1 | 2 => style.fg(BLUE),
            3 => style.fg(CYAN),
            _ => style.fg(MAGENTA),
        }
    }

    fn code(&self) -> Style {
        Style::new().fg(GREEN)
    }

    fn link(&self) -> Style {
        Style::new().fg(BLUE).add_modifier(Modifier::UNDERLINED)
    }

    fn blockquote(&self) -> Style {
        THOUGHT
    }

    fn heading_meta(&self) -> Style {
        MUTED
    }

    fn metadata_block(&self) -> Style {
        MUTED
    }

    fn html(&self) -> Style {
        MUTED
    }

    fn table_header(&self) -> Style {
        Style::new().fg(BLUE).add_modifier(Modifier::BOLD)
    }

    fn table_border(&self) -> Style {
        BORDER_IDLE
    }

    fn list_marker(&self) -> Style {
        Style::new().fg(ORANGE)
    }
}

/// The style of the wave of `thinking`, from white for the least effort to
/// red for the most.
pub fn effort(thinking: Thinking) -> Style {
    match thinking {
        Thinking::Default | Thinking::Off => BORDER_IDLE,
        Thinking::Low => Style::new().fg(FG),
        Thinking::Medium => Style::new().fg(YELLOW),
        Thinking::High => Style::new().fg(ORANGE),
        Thinking::XHigh => Style::new().fg(RED),
        Thinking::Max => Style::new().fg(RED1),
    }
}

/// The mark of a tool call that has `status`, with its style: `spinner`
/// while it runs.
pub fn mark(status: Status, spinner: &str) -> (String, Style) {
    match status {
        Status::Running => (spinner.to_owned(), ACCENT),
        Status::Done => ("✓".to_owned(), SUCCESS),
        Status::Failed => ("✗".to_owned(), FAILURE),
        Status::Interrupted => ("✗".to_owned(), MUTED),
    }
}
