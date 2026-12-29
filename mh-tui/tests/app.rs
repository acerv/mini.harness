// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the screen driven by the mouse and the keys.

use std::collections::HashSet;
use std::time::Duration;

use mh_core::tools::Image;
use mh_core::{Command, SessionSummary, Skill, Thinking, TokenUsage, ToolDetails};
use mh_tui::app::{Action, App, Focus, StatusInfo};
use mh_tui::history::History;
use mh_tui::logo::Info;
use mh_tui::model::{Conversation, Node};
use mh_tui::picker::Picker;
use mh_tui::slash::SlashCommand;
use mh_tui::tree;
use mh_tui::update::Update;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::Position;
use ratatui::style::Color;
use serde_json::json;

const HEIGHT: u16 = 45;

/// Two turns: a failing command of 19 lines, a short edit, two reads and
/// a command of 24 lines; then a command of 20 lines alone.
fn conversation() -> Conversation {
    let mut c = Conversation::default();
    let call = |c: &mut Conversation, id: &str, name: &str, args, content: serde_json::Value| {
        c.apply(Update::ToolCall {
            id: id.to_owned(),
            name: name.to_owned(),
            args,
        });
        c.apply(Update::ToolResult {
            id: id.to_owned(),
            content: content.to_string(),
            details: None,
        });
    };
    let lines = |prefix: &str, n: usize| {
        let lines: Vec<String> = (0..n).map(|i| format!("{prefix} {i}")).collect();
        lines.join("\n")
    };
    c.start("fix the warnings");
    c.apply(Update::Text("Let me check what clippy reports.".to_owned()));
    let clippy = json!({ "output": lines("warning", 18), "exit_code": 1 });
    call(
        &mut c,
        "1",
        "bash",
        json!({ "command": "cargo clippy" }),
        clippy,
    );
    call(
        &mut c,
        "2",
        "edit",
        json!({ "path": "a.rs" }),
        json!({ "replaced": 1 }),
    );
    call(
        &mut c,
        "3",
        "read",
        json!({ "path": "a.rs" }),
        json!({ "content": "a" }),
    );
    call(
        &mut c,
        "4",
        "read",
        json!({ "path": "b.rs" }),
        json!({ "content": "b" }),
    );
    let tests = json!({ "output": lines("test", 24), "exit_code": 0 });
    call(
        &mut c,
        "5",
        "bash",
        json!({ "command": "cargo test" }),
        tests,
    );
    c.apply(Update::Text("Fixed.".to_owned()));
    c.start("now the docs");
    let docs = json!({ "output": lines("doc", 20) });
    call(&mut c, "6", "bash", json!({ "command": "make doc" }), docs);
    c
}

fn status() -> StatusInfo {
    StatusInfo {
        model: "claude-sonnet-4-5".to_owned(),
        thinking: Thinking::Medium,
        context: 18_200,
        compact_at: Some(200_000),
        usage: TokenUsage::default(),
        sandbox: false,
    }
}

struct Screen {
    terminal: Terminal<TestBackend>,
    app: App,
}

impl Screen {
    fn new() -> Self {
        Self::with_width(110)
    }

    fn with_width(width: u16) -> Self {
        let mut screen = Self {
            terminal: Terminal::new(TestBackend::new(width, HEIGHT)).unwrap(),
            app: App::new(conversation(), status(), History::default()),
        };
        screen.draw();
        screen
    }

    fn draw(&mut self) {
        let app = &mut self.app;
        self.terminal.draw(|frame| app.draw(frame)).unwrap();
    }

    fn handle(&mut self, event: Event) -> Action {
        let action = self.app.handle(event);
        self.draw();
        action
    }

    fn mouse(&mut self, kind: MouseEventKind, pos: Position) -> Action {
        self.handle(Event::Mouse(MouseEvent {
            kind,
            column: pos.x,
            row: pos.y,
            modifiers: KeyModifiers::NONE,
        }))
    }

    fn click(&mut self, pos: Position) {
        self.mouse(MouseEventKind::Down(MouseButton::Left), pos);
        self.mouse(MouseEventKind::Up(MouseButton::Left), pos);
    }

    fn key(&mut self, code: KeyCode, modifiers: KeyModifiers) -> Action {
        self.handle(Event::Key(KeyEvent::new(code, modifiers)))
    }

    fn ctrl(&mut self, c: char) -> Action {
        self.key(KeyCode::Char(c), KeyModifiers::CONTROL)
    }

    fn input_clear(&mut self) {
        self.ctrl('c');
    }

    fn typed(&mut self, text: &str) {
        for c in text.chars() {
            self.key(KeyCode::Char(c), KeyModifiers::NONE);
        }
    }

    /// The text on the screen, a line per row.
    fn screen(&self) -> String {
        let buffer = self.terminal.backend().buffer();
        let rows = buffer.content.chunks(usize::from(buffer.area.width));
        let lines: Vec<String> = rows
            .map(|row| row.iter().map(|cell| cell.symbol()).collect())
            .collect();
        lines.join("\n")
    }

    /// The cell where `text` starts on the screen.
    fn at(&self, text: &str) -> (u16, u16) {
        let screen = self.screen();
        let (y, line) = (screen.lines().enumerate())
            .find(|(_, line)| line.contains(text))
            .unwrap();
        let x = line[..line.find(text).unwrap()].chars().count();
        (x as u16, y as u16)
    }

    /// Scroll the transcript to its top.
    fn top(&mut self) {
        self.key(KeyCode::Home, KeyModifiers::CONTROL);
    }

    /// Where the transcript shows the first row whose text has `text`.
    fn find(&self, text: &str) -> Position {
        let left = self.app.left();
        let row = self.app.rows()[self.app.scroll()..]
            .iter()
            .position(|r| r.text().contains(text))
            .unwrap();
        Position::new(left.x + 4, left.y + row as u16)
    }
}

#[test]
fn it_starts_at_the_end() {
    let screen = Screen::new();
    let height = usize::from(screen.app.left().height);
    assert_eq!(screen.app.scroll() + height, screen.app.rows().len());
}

#[test]
fn ctrl_home_and_ctrl_end_go_to_the_top_and_the_bottom() {
    let mut screen = Screen::new();
    let bottom = screen.app.scroll();
    assert!(bottom > 0);
    let check = |screen: &mut Screen, modifiers| {
        screen.key(KeyCode::Home, modifiers);
        assert_eq!(screen.app.scroll(), 0);
        screen.key(KeyCode::End, modifiers);
        assert_eq!(screen.app.scroll(), bottom);
    };
    check(&mut screen, KeyModifiers::CONTROL);
    // The conversation needs no Ctrl.
    screen.key(KeyCode::Tab, KeyModifiers::NONE);
    check(&mut screen, KeyModifiers::NONE);
    // While searching.
    screen.ctrl('f');
    check(&mut screen, KeyModifiers::CONTROL);
}

#[test]
fn a_click_anywhere_on_a_long_result_expands_it() {
    let mut screen = Screen::new();
    screen.top();
    let pos = screen.find("warning 2");
    let block = screen.app.block_at(pos).unwrap();
    screen.click(pos);
    assert!(screen.app.expanded().contains(&block));
    let rows = screen.app.rows().iter().filter(|r| r.block == Some(block));
    assert!(!rows.clone().any(|r| r.text().contains("… +")));
    assert_eq!(rows.count(), 1 + 18 + 1);
    // A click does not pick what it expands.
    assert_eq!(screen.app.focus(), Focus::Prompt);

    screen.click(pos);
    assert!(screen.app.expanded().is_empty());
}

#[test]
fn a_click_on_what_shows_whole_expands_nothing() {
    let mut screen = Screen::new();
    screen.top();
    screen.click(screen.find("Let me check"));
    let edit = screen.find("edit a.rs");
    assert_eq!(screen.app.block_at(edit), None);
    screen.click(edit);
    assert!(screen.app.expanded().is_empty());
}

#[test]
fn a_click_in_the_tree_goes_to_the_step() {
    let mut screen = Screen::new();
    let node = Node {
        turn: 0,
        step: Some(2),
    };
    let at = screen
        .app
        .tree_rows()
        .iter()
        .position(|r| r.node == Some(node));
    let tree = screen.app.tree();
    screen.click(Position::new(tree.x + 6, tree.y + at.unwrap() as u16));
    let top = &screen.app.rows()[screen.app.scroll()];
    assert_eq!(top.node, Some(node));
    assert!(top.text().contains("edit a.rs"));
    assert_eq!(screen.app.focus(), Focus::Tree);
}

#[test]
fn a_click_on_the_fold_mark_folds_the_turn() {
    let mut screen = Screen::new();
    let before = screen.app.tree_rows().len();
    let tree = screen.app.tree();
    screen.click(Position::new(tree.x, tree.y));
    // The edit, the group of reads and the two commands.
    assert_eq!(screen.app.tree_rows().len(), before - 4);
}

#[test]
fn a_drag_selects_text() {
    let mut screen = Screen::new();
    screen.top();
    let from = screen.find("Let me check");
    let from = Position::new(screen.app.left().x, from.y);
    screen.mouse(MouseEventKind::Down(MouseButton::Left), from);
    let to = Position::new(from.x + 5, from.y + 2);
    screen.mouse(MouseEventKind::Drag(MouseButton::Left), to);
    assert_eq!(
        screen.app.selected_text(),
        "Let me check what clippy reports.\n\n✗ bash"
    );
    assert!(screen.app.expanded().is_empty());

    // Only the text shows selected, not the blank after it.
    let selected =
        |x, y| screen.terminal.backend().buffer()[(x, y)].bg == Color::from_u32(0x3d59a1);
    let end = from.x + "Let me check what clippy reports.".len() as u16;
    assert!(selected(end - 1, from.y));
    assert!(!selected(end, from.y));
    assert!(!selected(from.x, from.y + 1));
}

#[test]
fn ctrl_c_copies_the_selection_and_clears_it() {
    let mut screen = Screen::new();
    screen.typed("draft");
    screen.app.start_prompt("go");
    screen.draw();
    screen.top();
    let from = Position::new(screen.app.left().x, screen.find("Let me check").y);
    let to = Position::new(from.x + 5, from.y);
    let copy = Action::Copy("Let me".to_owned());
    screen.mouse(MouseEventKind::Down(MouseButton::Left), from);
    screen.mouse(MouseEventKind::Drag(MouseButton::Left), to);
    let up = screen.mouse(MouseEventKind::Up(MouseButton::Left), to);
    assert_eq!(up, copy);
    assert!(!screen.screen().contains("context · copied"));

    // The prompt that runs goes on, and the draft stays.
    assert_eq!(screen.ctrl('c'), copy);
    assert_eq!(screen.app.selected_text(), "");
    assert!(screen.screen().contains("context · copied"));
    assert!(screen.screen().contains("❯ draft"));
    assert_eq!(screen.ctrl('c'), Action::Cancel);
}

#[test]
fn a_message_goes_away() {
    let mut screen = Screen::new();
    screen.app.show_message("done", Duration::from_secs(60));
    screen.draw();
    assert!(screen.screen().contains("context · done"));
    assert!(screen.app.message_left().is_some());
    screen.app.show_message("done", Duration::ZERO);
    screen.draw();
    assert!(!screen.screen().contains("context · done"));
    assert_eq!(screen.app.message_left(), None);
}

#[test]
fn ctrl_o_expands_and_crops_everything() {
    let mut screen = Screen::new();
    let cropped = screen.app.rows().len();
    screen.ctrl('o');
    assert!(screen.app.rows().len() > cropped);
    assert!(!screen.app.rows().iter().any(|r| r.text().contains("… +")));
    screen.ctrl('o');
    assert_eq!(screen.app.rows().len(), cropped);
}

#[test]
fn ctrl_o_shows_and_hides_the_thoughts() {
    // With no call to expand.
    let mut screen = Screen {
        terminal: Terminal::new(TestBackend::new(110, HEIGHT)).unwrap(),
        app: App::new(Conversation::default(), status(), History::default()),
    };
    screen.app.start_prompt("go");
    screen.app.apply(Update::Reasoning("Which way?".to_owned()));
    screen.app.apply(Update::Text("Left.".to_owned()));
    screen.draw();
    assert!(!screen.screen().contains("Which way?"));
    screen.ctrl('o');
    assert!(screen.screen().contains("Which way?"));
    screen.ctrl('o');
    assert!(!screen.screen().contains("Which way?"));
}

#[test]
fn the_keys_pick_and_expand_a_call() {
    let mut screen = Screen::new();
    screen.key(KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(screen.app.focus(), Focus::Transcript);
    screen.key(KeyCode::Up, KeyModifiers::NONE);
    screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(screen.app.expanded().len(), 1);
}

#[test]
fn the_tree_goes_down_to_the_bottom() {
    let screen = Screen::new();
    let tree = screen.app.tree();
    // The footer takes 4 rows under the transcript; the tree keeps one
    // blank row at the bottom.
    assert_eq!(screen.app.left().bottom() + 4, HEIGHT);
    assert_eq!(tree.bottom() + 1, HEIGHT);
    assert!(screen.app.prompt_area().right() <= tree.left());
    let border = usize::from(tree.x - 2);
    assert!(
        screen
            .screen()
            .lines()
            .all(|row| row.chars().nth(border) == Some('│'))
    );
}

#[test]
fn the_footer_tells_the_model_and_the_context() {
    let mut screen = Screen::new();
    let idle = screen.screen();
    assert!(idle.contains("❯ Type a message…"));
    assert!(idle.contains("claude-sonnet-4-5 ∿∿─── medium · 18.2K/200K context"));

    let usage = TokenUsage {
        input: 150_000,
        output: 10,
        cached: 20_000,
    };
    screen.app.apply(Update::TurnEnd(Some(usage)));
    screen.draw();
    assert!(screen.screen().contains("· 170K/200K context"));
}

#[test]
fn the_footer_tells_the_sandbox() {
    let mut screen = Screen::new();
    assert!(!screen.screen().contains("sandbox"));

    screen.app.status_mut().sandbox = true;
    screen.draw();
    assert!(screen.screen().contains("18.2K/200K context · sandbox"));

    // Another conversation runs its tools there too.
    screen.app.reset(Conversation::default());
    screen.draw();
    assert!(screen.screen().contains("context · sandbox"));
}

#[test]
fn the_effort_is_a_wave_from_white_to_red() {
    let mut screen = Screen::new();
    let efforts = [
        (Thinking::Off, "───── off", 0x3b4261),
        (Thinking::Low, "∿──── low", 0xc0caf5),
        (Thinking::Medium, "∿∿─── medium", 0xe0af68),
        (Thinking::High, "∿∿∿── high", 0xff9e64),
        (Thinking::XHigh, "∿∿∿∿─ xhigh", 0xf7768e),
        (Thinking::Max, "∿∿∿∿∿ max", 0xdb4b4b),
    ];
    for (thinking, wave, color) in efforts {
        screen.app.status_mut().thinking = thinking;
        screen.draw();
        let at = screen.at(&format!("claude-sonnet-4-5 {wave}"));
        let first = (at.0 + "claude-sonnet-4-5 ".len() as u16, at.1);
        let fg = screen.terminal.backend().buffer()[first].fg;
        assert_eq!(fg, Color::from_u32(color), "{wave}");
    }

    // The effort of the provider is unknown.
    screen.app.status_mut().thinking = Thinking::Default;
    screen.draw();
    assert!(screen.screen().contains("claude-sonnet-4-5 default"));
}

#[test]
fn a_prompt_sends_the_text_typed() {
    let mut screen = Screen::new();
    screen.typed("hi there");
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(action, Action::Submit("hi there".to_owned()));
    assert!(screen.screen().contains("❯ Type a message…"));
}

#[test]
fn while_busy_messages_wait_and_esc_stops() {
    let mut screen = Screen::new();
    screen.app.start_prompt("go");
    screen.draw();
    assert!(screen.screen().contains("Working…"));
    assert!(screen.screen().contains("esc to cancel"));

    screen.typed("and this");
    let Action::Submit(text) = screen.key(KeyCode::Enter, KeyModifiers::NONE) else {
        panic!("not sent");
    };
    screen.app.queue(text);
    screen.draw();
    assert!(screen.screen().contains("↳ and this"));

    assert_eq!(screen.key(KeyCode::Esc, KeyModifiers::NONE), Action::Cancel);
    assert_eq!(screen.ctrl('c'), Action::Cancel);
    screen.app.end_prompt(None);
    screen.app.restore_queued(vec!["and this".to_owned()]);
    screen.draw();
    assert!(!screen.screen().contains("↳"));
    assert!(screen.screen().contains("❯ and this"));
}

#[test]
fn the_title_tells_what_the_agent_does() {
    let mut screen = Screen::new();
    assert_eq!(screen.app.title(), "mh");
    screen.app.start_prompt("go");
    assert_eq!(screen.app.title(), "mh: Working");
    screen.app.apply(Update::Reasoning("hm".to_owned()));
    assert_eq!(screen.app.title(), "mh: Thinking");
    screen.draw();
    assert_eq!(screen.screen().matches("Thinking").count(), 1);
    screen.app.apply(Update::TextDelta("Hi".to_owned()));
    assert_eq!(screen.app.title(), "mh: Working");
    screen.app.ask("Allow bash?", &["Yes".to_owned()]);
    assert_eq!(screen.app.title(), "mh: Question");
    screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(screen.app.title(), "mh: Working");
    screen.app.end_prompt(Some(Ok(())));
    assert_eq!(screen.app.title(), "mh");
}

#[test]
fn the_bell_rings_when_a_long_prompt_needs_the_user() {
    let mut app = App::new(conversation(), status(), History::default());
    let long = Duration::from_secs(10);
    let run = |app: &mut App, elapsed, outcome| {
        app.start_prompt("go");
        app.set_elapsed(elapsed);
        app.end_prompt(outcome);
        app.take_bell()
    };

    // Off unless asked for.
    assert_eq!(run(&mut app, long, Some(Ok(()))), None);

    app.set_notify(true);
    assert_eq!(run(&mut app, Duration::ZERO, Some(Ok(()))), None);
    assert_eq!(run(&mut app, long, Some(Ok(()))), Some("Prompt done"));
    assert_eq!(app.take_bell(), None);
    let failed = Some(Err("boom".to_owned()));
    assert_eq!(run(&mut app, long, failed), Some("Prompt failed"));
    // Stopped by the user, who is there.
    assert_eq!(run(&mut app, long, None), None);

    app.start_prompt("go");
    app.set_elapsed(long);
    app.ask("Proceed?", &[]);
    assert_eq!(app.take_bell(), Some("Question waiting"));
}

#[test]
fn the_light_theme_draws_with_the_day_colors() {
    let mut screen = Screen::new();
    let bg = |screen: &Screen, x, y| screen.terminal.backend().buffer()[(x, y)].bg;
    let tree = screen.app.tree();
    assert_eq!(bg(&screen, 0, 0), Color::from_u32(0x1a1b26));
    assert_eq!(bg(&screen, tree.x, tree.y), Color::from_u32(0x16161e));
    screen.app.set_light(true);
    screen.draw();
    assert_eq!(bg(&screen, 0, 0), Color::from_u32(0xe1e2e7));
    assert_eq!(bg(&screen, tree.x, tree.y), Color::from_u32(0xd0d5e3));

    // Light theme and notifications survive switching conversations.
    screen.app.set_notify(true);
    screen.app.reset(Conversation::default());
    screen.draw();
    assert_eq!(bg(&screen, 0, 0), Color::from_u32(0xe1e2e7));
    screen.app.start_prompt("go");
    screen.app.set_elapsed(Duration::from_secs(10));
    screen.app.end_prompt(Some(Ok(())));
    assert_eq!(screen.app.take_bell(), Some("Prompt done"));
}

#[test]
fn the_light_theme_turns_every_color_of_markdown() {
    const MARKDOWN: &str = "# 1\n## 2\n### 3\n#### 4\n##### 5\n###### 6\n\n\
        `code` [link](url) $x$ <b>\n\n$$y$$\n\n- item\n\n```\nblock\n```\n\n\
        | a |\n|---|\n| b |\n\n> quote\n\n> [!NOTE]\n> a\n\n> [!TIP]\n> b\n\n\
        > [!IMPORTANT]\n> c\n\n> [!WARNING]\n> d\n\n> [!CAUTION]\n> e";
    let mut conversation = Conversation::default();
    conversation.start("go");
    conversation.apply(Update::Text(MARKDOWN.to_owned()));
    let mut app = App::new(conversation, status(), History::default());
    let mut terminal = Terminal::new(TestBackend::new(120, 100)).unwrap();
    let mut colors = |light| {
        app.set_light(light);
        terminal.draw(|frame| app.draw(frame)).unwrap();
        let cells = terminal.backend().buffer().content.iter();
        cells
            .flat_map(|cell| [cell.fg, cell.bg])
            .collect::<HashSet<_>>()
    };
    let night = colors(false);
    assert!(night.contains(&Color::from_u32(0x9d7cd8)));
    // The cell that a wide character covers has no color of its own.
    let kept: Vec<_> = night.intersection(&colors(true)).copied().collect();
    assert_eq!(kept, [Color::Reset]);
}

#[test]
fn ctrl_f_searches_the_conversation() {
    let mut screen = Screen::new();
    screen.typed("draft");
    screen.ctrl('f');
    assert!(screen.screen().contains("❯ Search the conversation…"));
    assert!(screen.screen().contains("── search ─"));

    // Ignoring case, the last match first.
    screen.typed("CLIPPY");
    let rows = screen.app.rows().iter().map(|r| r.text().to_lowercase());
    let n = rows
        .map(|text| text.matches("clippy").count())
        .sum::<usize>();
    assert!(n >= 2);
    assert!(screen.screen().contains(&format!("{n}/{n}")));
    let (x, y) = screen.at("cargo clippy");
    let found = screen.terminal.backend().buffer()[(x + 6, y)].bg;
    assert_eq!(found, Color::Rgb(255, 158, 100));

    // Up and Enter go up, Down goes down, round the ends.
    screen.key(KeyCode::Up, KeyModifiers::NONE);
    assert!(screen.screen().contains(&format!("{}/{n}", n - 1)));
    screen.key(KeyCode::Down, KeyModifiers::NONE);
    screen.key(KeyCode::Down, KeyModifiers::NONE);
    assert!(screen.screen().contains(&format!("1/{n}")));
    screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert!(screen.screen().contains(&format!("{n}/{n}")));

    screen.typed("zzz");
    assert!(screen.screen().contains("no match"));
    screen.key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(screen.screen().contains("❯ draft"));
    assert!(!screen.screen().contains("no match"));

    // Pasting while search is open fills the search, not the hidden prompt.
    screen.ctrl('f');
    screen.handle(Event::Paste("clippy\n".to_owned()));
    assert!(screen.screen().contains(&format!("{n}/{n}")));
    screen.key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(screen.screen().contains("❯ draft"));
    assert!(!screen.screen().contains("❯ draftclippy"));
}

#[test]
fn a_queued_message_leaves_the_queue_when_it_joins() {
    let mut screen = Screen::new();
    screen.app.start_prompt("go");
    screen.app.queue("more".to_owned());
    screen.app.apply(Update::Steered("more".to_owned()));
    assert!(screen.app.queued().is_empty());
    assert_eq!(
        screen.app.conversation().turns.last().unwrap().prompt,
        "more"
    );
}

#[test]
fn ctrl_c_clears_the_prompt_and_ctrl_d_quits() {
    let mut screen = Screen::new();
    screen.typed("draft");
    assert_eq!(screen.ctrl('d'), Action::None);
    assert_eq!(screen.ctrl('c'), Action::None);
    assert!(screen.screen().contains("❯ Type a message…"));
    assert_eq!(screen.ctrl('c'), Action::None);
    assert_eq!(screen.ctrl('d'), Action::Quit);
}

#[test]
fn a_paste_goes_in_the_prompt() {
    let mut screen = Screen::new();
    screen.handle(Event::Paste("one\r\ntwo".to_owned()));
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(action, Action::Submit("one\ntwo".to_owned()));
}

#[test]
fn the_prompt_grows_with_its_lines() {
    let mut screen = Screen::new();
    let height = screen.app.left().height;
    screen.typed("one");
    screen.key(KeyCode::Enter, KeyModifiers::SHIFT);
    screen.typed("two");
    assert_eq!(screen.app.left().height, height - 1);
    assert!(screen.screen().contains("❯ one"));
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(action, Action::Submit("one\ntwo".to_owned()));
    assert_eq!(screen.app.left().height, height);
}

#[test]
fn up_brings_back_the_prompts_sent() {
    let mut screen = Screen::new();
    screen.typed("first");
    screen.key(KeyCode::Enter, KeyModifiers::NONE);
    screen.typed("draft");
    screen.key(KeyCode::Up, KeyModifiers::NONE);
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(action, Action::Submit("first".to_owned()));
}

#[test]
fn a_question_takes_the_prompt_until_answered() {
    let mut screen = Screen::new();
    screen.app.start_prompt("go");
    screen.typed("draft");
    let options = ["Yes", "Always in this session", "No"].map(str::to_owned);
    screen.app.ask("Allow bash?\ncommand: ls", &options);
    screen.draw();
    let shown = screen.screen();
    assert!(shown.contains("? Allow bash?"));
    assert!(shown.contains("  command: ls"));
    assert!(shown.contains("❯ Yes"));
    assert!(shown.contains("Pick an answer"));

    screen.key(KeyCode::Down, KeyModifiers::NONE);
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(action, Action::Answer("Always in this session".to_owned()));
    assert!(screen.screen().contains("❯ draft"));

    screen.app.ask("Which one?", &options);
    screen.typed("neither");
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(action, Action::Answer("neither".to_owned()));
}

#[test]
fn shift_tab_turns_plan_mode_on_and_off_while_idle() {
    let mut screen = Screen::new();
    screen.key(KeyCode::BackTab, KeyModifiers::SHIFT);
    assert!(screen.app.plan());
    let shown = screen.screen();
    assert!(shown.contains("── plan ──"));
    assert!(shown.contains("❯ Describe what to plan…"));

    screen.app.start_prompt("go");
    screen.key(KeyCode::BackTab, KeyModifiers::SHIFT);
    assert!(screen.app.plan());
    screen.app.end_prompt(Some(Ok(())));
    screen.key(KeyCode::BackTab, KeyModifiers::SHIFT);
    assert!(!screen.app.plan());
    assert!(!screen.screen().contains(" plan "));
}

#[test]
fn a_line_after_a_bang_is_a_command_once_idle() {
    let mut screen = Screen::new();
    screen.typed("! ls -a");
    assert!(screen.screen().contains("── shell ──"));
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(action, Action::Shell("ls -a".to_owned()));

    screen.app.start_prompt("go");
    screen.typed("!ls");
    assert_eq!(screen.key(KeyCode::Enter, KeyModifiers::NONE), Action::None);
    assert!(screen.screen().contains("❯ !ls"));
}

#[test]
fn an_at_word_completes_the_files() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    for file in ["src/main.rs", "src/lib.rs", "README.md"] {
        std::fs::write(dir.path().join(file), "").unwrap();
    }
    let mut screen = Screen::new();
    screen.app.complete_files_in(dir.path().to_owned());
    screen.typed("look at @rs");
    let shown = screen.screen();
    assert!(shown.contains("❯ @src/lib.rs"));
    assert!(shown.contains("  @src/main.rs"));
    assert!(!shown.contains("@README.md"));

    screen.key(KeyCode::Down, KeyModifiers::NONE);
    screen.key(KeyCode::Tab, KeyModifiers::NONE);
    assert!(screen.screen().contains("❯ look at @src/main.rs"));
    assert!(!screen.screen().contains("@src/lib.rs"));

    // Enter takes the item picked, then sends.
    screen.typed("and @READ");
    assert_eq!(screen.key(KeyCode::Enter, KeyModifiers::NONE), Action::None);
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    let sent = "look at @src/main.rs and @README.md";
    assert_eq!(action, Action::Submit(sent.to_owned() + " "));

    // Esc closes the list.
    screen.typed("@main");
    screen.key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(!screen.screen().contains("@src/main.rs"));
}

#[test]
fn a_pasted_image_goes_with_the_prompt_that_names_it() {
    let mut screen = Screen::new();
    assert_eq!(screen.ctrl('v'), Action::PasteImage);
    let png = Image::from_bytes(b"\x89PNG\r\n\x1a\n").unwrap();
    screen.typed("see ");
    screen.app.paste_image(png.clone());
    screen.app.paste_image(png);
    screen.draw();
    assert!(screen.screen().contains("❯ see [Image #1][Image #2]"));
    for _ in 0.."[Image #2]".len() {
        screen.key(KeyCode::Backspace, KeyModifiers::NONE);
    }
    let Action::Submit(text) = screen.key(KeyCode::Enter, KeyModifiers::NONE) else {
        panic!("not sent");
    };
    let images = screen.app.take_images(&text);
    let names: Vec<&str> = images.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["[Image #1]"]);

    screen.app.start_prompt("go");
    assert_eq!(screen.ctrl('v'), Action::None);
}

#[test]
fn a_slash_completes_the_commands_and_their_arguments() {
    let mut screen = Screen::new();
    screen.typed("/th");
    let shown = screen.screen();
    assert!(shown.contains("❯ /thinking [level]  show or set the thinking effort"));

    screen.key(KeyCode::Tab, KeyModifiers::NONE);
    assert!(screen.screen().contains("/thinking xhigh"));
    screen.typed("h");
    assert!(screen.screen().contains("❯ /thinking high"));
    assert!(!screen.screen().contains("/thinking xhigh"));
    // Enter completes, then sends.
    assert_eq!(screen.key(KeyCode::Enter, KeyModifiers::NONE), Action::None);
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    let high = SlashCommand::Thinking(Some("high".to_owned()));
    assert_eq!(action, Action::Slash(high));

    // A command typed whole is sent as it is.
    screen.typed("/thinking ");
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(action, Action::Slash(SlashCommand::Thinking(None)));

    // Only the efforts the model takes are offered.
    screen
        .app
        .set_thinking_levels(Some(vec![Thinking::Off, Thinking::High]));
    screen.typed("/thinking ");
    let shown = screen.screen();
    assert!(shown.contains("/thinking off") && shown.contains("/thinking high"));
    assert!(!shown.contains("/thinking low"));
}

#[test]
fn a_command_of_the_history_does_not_hold_the_arrows() {
    let mut screen = Screen::new();
    for text in ["first", "/model", "last"] {
        screen.typed(text);
        screen.key(KeyCode::Enter, KeyModifiers::NONE);
    }
    let shows = |screen: &Screen, text: &str| screen.screen().contains(&format!("❯ {text} "));
    let list = "/model [name]";
    for (key, text) in [
        (KeyCode::Up, "last"),
        (KeyCode::Up, "/model"),
        (KeyCode::Up, "first"),
        (KeyCode::Down, "/model"),
        (KeyCode::Down, "last"),
        (KeyCode::Up, "/model"),
    ] {
        screen.key(key, KeyModifiers::NONE);
        assert!(shows(&screen, text), "{text}");
        assert!(!screen.screen().contains(list));
    }

    // Editing it completes it again.
    screen.key(KeyCode::Backspace, KeyModifiers::NONE);
    assert!(screen.screen().contains(list));
}

#[test]
fn a_slash_completes_the_custom_commands_and_the_skills() {
    let mut screen = Screen::new();
    let command = Command {
        name: "review".to_owned(),
        description: "Review a change".to_owned(),
        template: "Review $ARGUMENTS".to_owned(),
    };
    let skills = ["release-notes", "new", "review"].map(|name| Skill {
        name: name.to_owned(),
        description: format!("the {name} skill"),
        path: name.into(),
    });
    screen.app.complete_custom(&[command], &skills);
    screen.typed("/re");
    let shown = screen.screen();
    assert!(shown.contains("/review [args]") && shown.contains("Review a change"));
    assert!(shown.contains("/release-notes [task]"));
    // Hidden by a command of mh or a custom command.
    assert!(!shown.contains("the review skill"));
    screen.input_clear();
    screen.typed("/new");
    assert!(!screen.screen().contains("the new skill"));
    screen.input_clear();

    screen.typed("/rev");
    screen.key(KeyCode::Enter, KeyModifiers::NONE);
    screen.typed("it");
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(action, Action::Submit("/review it".to_owned()));
}

#[test]
fn an_unknown_command_stays_in_the_prompt() {
    let mut screen = Screen::new();
    screen.typed("/nope");
    assert_eq!(screen.key(KeyCode::Enter, KeyModifiers::NONE), Action::None);
    let shown = screen.screen();
    assert!(shown.contains("unknown command: /nope (try /help)"));
    assert!(shown.contains("❯ /nope"));
}

#[test]
fn commands_wait_for_the_prompt_to_end() {
    let mut screen = Screen::new();
    screen.app.start_prompt("go");
    screen.typed("/new");
    assert_eq!(screen.key(KeyCode::Enter, KeyModifiers::NONE), Action::None);
    screen.app.end_prompt(Some(Ok(())));
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    assert_eq!(action, Action::Slash(SlashCommand::New));
}

#[test]
fn a_picker_filters_and_runs_the_entry_picked() {
    let mut screen = Screen::new();
    let session = |id: &str, prompt: &str| SessionSummary {
        id: id.to_owned(),
        path: format!("{id}.jsonl").into(),
        model: "deepseek-chat".to_owned(),
        created_at: 0,
        updated_at: 0,
        message_count: 2,
        first_prompt: Some(prompt.to_owned()),
        forked_from: None,
    };
    let sessions = vec![
        session("20260101-1", "fix the tests"),
        session("20260102-2", "write docs"),
    ];
    screen.typed("draft");
    screen
        .app
        .pick(Picker::sessions(sessions, Some("20260101-1")));
    screen.draw();
    let shown = screen.screen();
    assert!(shown.contains("Resume a session"));
    assert!(shown.contains("❯ fix the tests · "));
    assert!(shown.contains("2 messages · deepseek-chat (current)"));

    screen.typed("docs");
    let shown = screen.screen();
    assert!(!shown.contains("fix the tests") && shown.contains("❯ write docs"));
    let action = screen.key(KeyCode::Enter, KeyModifiers::NONE);
    let resume = SlashCommand::Resume(Some("20260102-2".to_owned()));
    assert_eq!(action, Action::Slash(resume));
    // What was typed in the prompt waits there.
    assert!(screen.screen().contains("❯ draft"));

    screen.app.pick(Picker::sessions(Vec::new(), None));
    screen.draw();
    assert!(screen.screen().contains("no session matches"));
    screen.key(KeyCode::Esc, KeyModifiers::NONE);
    assert!(!screen.screen().contains("Resume a session"));
}

#[test]
fn esc_closes_a_question_of_the_ui() {
    let mut screen = Screen::new();
    screen
        .app
        .ask("Undo?", &["Undo".to_owned(), "Cancel".to_owned()]);
    assert_eq!(screen.key(KeyCode::Esc, KeyModifiers::NONE), Action::Cancel);
    assert!(!screen.screen().contains("Undo?"));
}

#[test]
fn another_conversation_keeps_the_prompt() {
    let mut screen = Screen::new();
    screen.typed("draft");
    screen.app.reset(Conversation::default());
    screen.draw();
    let shown = screen.screen();
    assert!(shown.contains("❯ draft"));
    assert!(!shown.contains("fix the warnings"));
}

#[test]
fn the_plan_stays_over_the_tree_and_the_keys_step_over_subagents() {
    let mut screen = Screen::new();
    let todos = json!([
        { "content": "fix the docs", "status": "in_progress" },
        { "content": "release", "status": "pending" },
    ]);
    screen.app.start_prompt("go on");
    screen.app.apply(Update::ToolCall {
        id: "p".to_owned(),
        name: "todo".to_owned(),
        args: json!({ "todos": todos }),
    });
    screen.app.apply(Update::ToolResult {
        id: "p".to_owned(),
        content: r#"{"count":2}"#.to_owned(),
        details: Some(ToolDetails::Todo(serde_json::from_value(todos).unwrap())),
    });
    screen.app.apply(Update::ToolCall {
        id: "t".to_owned(),
        name: "task".to_owned(),
        args: json!({ "prompt": "look" }),
    });
    for id in ["r1", "r2"] {
        screen.app.apply(Update::TaskCall {
            task: "t".to_owned(),
            id: id.to_owned(),
            name: "read".to_owned(),
            args: json!({ "path": "a.rs" }),
        });
    }
    screen.app.apply(Update::ToolCall {
        id: "b".to_owned(),
        name: "bash".to_owned(),
        args: json!({ "command": "make" }),
    });
    screen.app.end_prompt(Some(Ok(())));
    screen.draw();

    // The plan takes the top of the pane; the tree goes under it.
    let tree = screen.app.tree();
    let text = screen.screen();
    let lines: Vec<&str> = text.lines().collect();
    let at = |row: u16| lines[usize::from(row)];
    assert!(at(tree.y - 4).contains("Plan 0/2"), "{text}");
    assert!(at(tree.y - 3).contains("◉ fix the docs"));
    assert!(at(tree.y).contains("▾ 1 fix the warnings"));

    // The calls of the task are not stops of the keys.
    let step = |step| {
        Some(Node {
            turn: 2,
            step: Some(step),
        })
    };
    let picked = |screen: &Screen| -> Vec<Option<Node>> {
        let buffer = screen.terminal.backend().buffer();
        let idle = buffer[(tree.x, tree.bottom() - 1)].bg;
        let rows = screen.app.tree_rows().iter().enumerate();
        let picked = rows.filter(|&(i, _)| buffer[(tree.x, tree.y + i as u16)].bg != idle);
        picked.map(|(_, r)| r.node).collect()
    };
    let row = screen
        .app
        .tree_rows()
        .iter()
        .position(|r| r.node == step(1));
    screen.click(Position::new(tree.x + 6, tree.y + row.unwrap() as u16));
    // Back in the tree, from the prompt, the task stays picked.
    screen.key(KeyCode::Esc, KeyModifiers::NONE);
    screen.key(KeyCode::Tab, KeyModifiers::NONE);
    screen.key(KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(picked(&screen), [step(1); 3]);
    screen.key(KeyCode::Down, KeyModifiers::NONE);
    assert_eq!(picked(&screen), [step(2)]);
    screen.key(KeyCode::Up, KeyModifiers::NONE);
    screen.key(KeyCode::Up, KeyModifiers::NONE);
    assert_eq!(picked(&screen), [step(0)]);
}

#[test]
fn the_tree_follows_the_new_calls_until_scrolled_up() {
    let mut screen = Screen::new();
    let call = |screen: &mut Screen, i: usize| {
        screen.app.apply(Update::ToolCall {
            id: format!("c{i}"),
            name: "bash".to_owned(),
            args: json!({ "command": format!("echo {i}") }),
        });
        screen.draw();
    };
    let tree = screen.app.tree();
    let bar = |screen: &Screen| -> Vec<u16> {
        let buffer = screen.terminal.backend().buffer();
        (tree.top()..tree.bottom())
            .filter(|&y| buffer[(tree.right(), y)].symbol() == "┃")
            .collect()
    };
    let last_row = |screen: &Screen| {
        let buffer = screen.terminal.backend().buffer();
        let row = (tree.left()..tree.right()).map(|x| buffer[(x, tree.bottom() - 1)].symbol());
        row.collect::<String>()
    };
    assert!(bar(&screen).is_empty());

    screen.app.start_prompt("many calls");
    for i in 0..60 {
        call(&mut screen, i);
    }
    // At the end, with the thumb at the bottom.
    assert!(last_row(&screen).contains("echo 59"), "{}", screen.screen());
    let thumb = bar(&screen);
    assert_eq!(thumb.last(), Some(&(tree.bottom() - 1)));
    assert!(thumb.len() < usize::from(tree.height));

    // Scrolled up, it stays as new calls come.
    let inside = Position::new(tree.x + 4, tree.y + 4);
    screen.mouse(MouseEventKind::ScrollUp, inside);
    call(&mut screen, 60);
    assert!(!last_row(&screen).contains("echo 60"));
    assert!(bar(&screen).last() < Some(&(tree.bottom() - 1)));

    // Down to the end, it follows again.
    screen.mouse(MouseEventKind::ScrollDown, inside);
    screen.mouse(MouseEventKind::ScrollDown, inside);
    call(&mut screen, 61);
    assert!(last_row(&screen).contains("echo 61"));
}

#[test]
fn a_narrow_terminal_hides_the_tree() {
    let mut screen = Screen::new();
    screen.key(KeyCode::Tab, KeyModifiers::NONE);
    screen.key(KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(screen.app.focus(), Focus::Tree);

    // Narrower, the conversation takes the whole width.
    let width = tree::MIN_SCREEN_WIDTH - 1;
    screen.terminal.backend_mut().resize(width, HEIGHT);
    screen.draw();
    assert!(screen.app.tree().is_empty());
    assert!(screen.app.tree_rows().is_empty());
    assert_eq!(screen.app.left().width, width - 2);
    assert!(!screen.screen().contains('│'));
    assert!(screen.screen().contains("make doc"));
    // The keys skip it.
    assert_eq!(screen.app.focus(), Focus::Prompt);
    screen.key(KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(screen.app.focus(), Focus::Transcript);
    screen.key(KeyCode::Tab, KeyModifiers::NONE);
    assert_eq!(screen.app.focus(), Focus::Prompt);

    // Wide enough, it comes back.
    let mut screen = Screen::with_width(tree::MIN_SCREEN_WIDTH);
    assert!(!screen.app.tree().is_empty());
    screen.draw();
    assert!(screen.screen().contains("▾ 1 fix the warnings"));
}

#[test]
fn the_logo_tells_the_version_the_provider_the_context_and_the_session() {
    let mut screen = Screen::new();
    screen.app = App::new(Conversation::default(), status(), History::default());
    screen.app.notice("warning: x");
    screen.app.set_info(vec![
        Info::warning("openai · no credentials"),
        Info::new("context: no AGENTS.md"),
        Info::new("new session"),
    ]);
    screen.draw();
    let text = screen.screen();
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines[0].contains("warning: x"));
    // A block in the middle: the logo, with what it tells next to it.
    let at = lines.iter().position(|l| l.contains("█▄ ▄█")).unwrap();
    let row = |i: usize| lines[at + i].split('│').next().unwrap().trim();
    assert_eq!(
        row(0),
        format!("█▄ ▄█ █  █   mini.harness v{}", env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(row(1), "█ ▀ █ █▀▀█   openai · no credentials");
    assert_eq!(row(2), "█   █ █  █   context: no AGENTS.md");
    assert_eq!(row(3), "new session");
    assert!(at > 10, "{text}");
    assert!(text.contains("History empty"));

    // Then the conversation goes under it.
    screen.app.start_prompt("hello");
    screen.draw();
    let rows: Vec<String> = screen.app.rows().iter().map(|r| r.text()).collect();
    assert!(rows[0].starts_with("█▄ ▄█ █  █   mini.harness"), "{rows:?}");
    assert_eq!(rows[3].trim(), "new session");
    assert!(rows[5].contains("warning: x"));
    assert!(!screen.screen().contains("History empty"));
}

#[test]
fn the_activity_and_the_end_of_a_prompt_tell_the_work() {
    let mut screen = Screen::new();
    screen.app.start_prompt("go");
    let usage = TokenUsage {
        input: 100,
        output: 1_500,
        cached: 0,
    };
    screen.app.apply(Update::TurnEnd(Some(usage)));
    screen.draw();
    assert!(
        screen.screen().contains("Working… · ↓ 1.5K tokens"),
        "{}",
        screen.screen()
    );

    // Under a second, done says nothing; failed and stopped do.
    screen.app.end_prompt(Some(Ok(())));
    screen.draw();
    assert!(!screen.screen().contains("Worked for"));
    screen.app.start_prompt("again");
    screen.app.end_prompt(Some(Err("boom".to_owned())));
    screen.app.start_prompt("and again");
    screen.app.end_prompt(None);
    screen.draw();
    let text = screen.screen();
    assert!(
        text.contains("error: boom") && text.contains("stopped"),
        "{text}"
    );
}

#[test]
fn status_tells_the_model_the_session_and_the_tokens() {
    let mut info = status();
    assert_eq!(
        info.text(true, None, 1),
        "model:   claude-sonnet-4-5 (medium)\n\
         mode:    plan\n\
         session: off · 1 message\n\
         context: 18.2K tokens\n\
         tokens:  0"
    );
    info.context = 0;
    info.usage = TokenUsage {
        input: 3_000,
        output: 250,
        cached: 9_000,
    };
    assert_eq!(
        info.text(false, Some("20261225-103000"), 4),
        "model:   claude-sonnet-4-5 (medium)\n\
         session: 20261225-103000 · 4 messages\n\
         tokens:  3K input · 9K cached (75% hit) · 250 output"
    );
}

#[test]
fn the_conversation_has_a_scrollbar_too() {
    let mut screen = Screen::new();
    let left = screen.app.left();
    let bar = |screen: &Screen| -> Vec<u16> {
        let buffer = screen.terminal.backend().buffer();
        (left.top()..left.bottom())
            .filter(|&y| buffer[(left.right(), y)].symbol() == "┃")
            .collect()
    };
    // At the end, then at the top.
    assert!(screen.app.rows().len() > usize::from(left.height));
    assert_eq!(bar(&screen).last(), Some(&(left.bottom() - 1)));
    screen.top();
    assert_eq!(bar(&screen).first(), Some(&left.top()));
    assert!(bar(&screen).len() < usize::from(left.height));

    // None when it all shows.
    screen.app = App::new(Conversation::default(), status(), History::default());
    screen.draw();
    assert!(bar(&screen).is_empty());
}

#[test]
fn mouse_drag_on_narrow_terminal_does_not_panic() {
    let mut screen = Screen::with_width(2);
    screen.mouse(MouseEventKind::Drag(MouseButton::Left), Position::new(0, 0));
}

#[test]
fn queued_message_on_narrow_terminal_does_not_panic() {
    for width in 0..=3 {
        let mut screen = Screen::with_width(width);
        screen.app.start_prompt("go");
        screen.app.queue("follow up".to_owned());
        screen.draw();
    }
}

#[test]
fn scrolled_multiline_prompt_does_not_overwrite_footer_rule() {
    let mut screen = Screen::new();
    let lines: Vec<String> = (1..=10).map(|i| format!("line-{i:02}")).collect();
    screen.handle(Event::Paste(lines.join("\n")));
    // Scroll cursor back to the first line so rows 9..=10 sit past the 8-row editor.
    for _ in 0..10 {
        screen.key(KeyCode::Up, KeyModifiers::NONE);
    }
    let rendered = screen.screen();
    assert!(rendered.contains("line-01"), "{rendered}");
    assert!(rendered.contains("line-08"), "{rendered}");
    assert!(!rendered.contains("line-09"), "{rendered}");
    assert!(!rendered.contains("line-10"), "{rendered}");
    assert!(rendered.contains("claude-sonnet-4-5"), "{rendered}");
}
