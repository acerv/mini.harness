// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! What the screen shows, and how it answers the mouse and the keys.

use std::collections::HashSet;
use std::ops::Range;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use mh_core::tools::Image;
use mh_core::{Command, Skill, Thinking, TokenUsage};
use ratatui::Frame;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Color;
use ratatui::text::Line;
use unicode_width::UnicodeWidthStr;

use crate::ask::Ask;
use crate::complete::Completion;
use crate::footer::{self, Activity, Footer, SPINNER};
use crate::history::History;
use crate::input::Input;
use crate::logo::{self, Info};
use crate::markdown;
use crate::model::{Block, Conversation, Node, Status, blocks};
use crate::picker::{Outcome, Picker};
use crate::search::Search;
use crate::slash::{self, SlashCommand};
use crate::text::{Tokens, slice_cols};
use crate::theme;
use crate::transcript::{self, Row};
use crate::tree::{self, TreeRow};
use crate::update::Update;

const SPINNER_FRAME: Duration = Duration::from_millis(80);

/// Rows a turn of the mouse wheel scrolls.
const WHEEL_ROWS: usize = 3;

/// The terminal title when idle, and the start of it when busy.
const TITLE: &str = "mh";

/// How long a prompt runs before its end, or a question, rings the bell.
const LONG_PROMPT: Duration = Duration::from_secs(10);

/// How long the message telling of a copy shows.
const COPIED_TIME: Duration = Duration::from_millis(1500);

/// What the user asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    None,
    /// Send this message.
    Submit(String),
    /// Run this shell command, typed after `!`.
    Shell(String),
    /// Run this command, typed after `/` or picked in a list.
    Slash(SlashCommand),
    /// Paste the image of the clipboard in the prompt.
    PasteImage,
    /// Copy this text to the clipboard.
    Copy(String),
    /// Answer the question of the agent with this.
    Answer(String),
    /// Stop the prompt that runs.
    Cancel,
    Quit,
}

/// Where the keys go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    Prompt,
    Transcript,
    Tree,
}

impl Focus {
    fn next(self) -> Self {
        match self {
            Focus::Prompt => Focus::Transcript,
            Focus::Transcript => Focus::Tree,
            Focus::Tree => Focus::Prompt,
        }
    }
}

/// A place in the transcript: a row and a column.
pub type Cell = (usize, usize);

/// Where the transcript scrolls at the next draw, once its rows are known.
#[derive(Debug, Clone, Copy)]
enum Pending {
    /// The node goes to the top.
    Top(Node),
    /// The first row of the block shows.
    Reveal(Block),
    /// The row shows.
    Row(usize),
}

/// The model, its effort, the size of the conversation and the sandbox,
/// for the status line.
#[derive(Debug, Clone)]
pub struct StatusInfo {
    pub model: String,
    pub thinking: Thinking,
    /// Tokens the last request sent, or 0 when unknown.
    pub context: u64,
    /// The size the conversation is compacted at.
    pub compact_at: Option<u64>,
    /// Tokens used since the start.
    pub usage: TokenUsage,
    /// Whether the tools run in the sandbox.
    pub sandbox: bool,
}

impl StatusInfo {
    /// What `/status` tells: the model, plan mode when `plan`, the
    /// `session` and its `messages`, the context and the tokens used.
    pub fn text(&self, plan: bool, session: Option<&str>, messages: usize) -> String {
        let (model, thinking, usage) = (&self.model, self.thinking, self.usage);
        let mut text = format!("model:   {model} ({thinking})");
        if plan {
            text.push_str("\nmode:    plan");
        }
        let session = session.unwrap_or("off");
        let unit = if messages == 1 { "message" } else { "messages" };
        text.push_str(&format!("\nsession: {session} · {messages} {unit}"));
        if self.context > 0 {
            text.push_str(&format!("\ncontext: {} tokens", Tokens(self.context)));
        }
        if usage.is_empty() {
            text.push_str("\ntokens:  0");
            return text;
        }
        let (input, cached) = (Tokens(usage.input), Tokens(usage.cached));
        text.push_str(&format!("\ntokens:  {input} input · {cached} cached"));
        let prompt = u128::from(usage.prompt());
        let hit = (u128::from(usage.cached) * 100 + prompt / 2).checked_div(prompt);
        if let Some(hit) = hit {
            text.push_str(&format!(" ({hit}% hit)"));
        }
        text.push_str(&format!(" · {} output", Tokens(usage.output)));
        text
    }
}

pub struct App {
    conversation: Conversation,
    status: StatusInfo,
    expanded: HashSet<Block>,
    /// Whether what the model thought shows.
    thoughts: bool,
    /// Turns whose steps the tree hides.
    folded: HashSet<usize>,
    focus: Focus,
    input: Input,
    history: History,
    /// The question of the agent waiting for an answer.
    ask: Option<Ask>,
    /// The list the user picks a session or a model in.
    picker: Option<Picker>,
    /// Whether the next prompts are planned only.
    plan: bool,
    completion: Completion,
    /// The images pasted in the prompt, with the words naming them there.
    images: Vec<(String, Image)>,
    /// Messages sent while the agent works, until they join.
    queued: Vec<String>,
    /// When the prompt that runs started.
    busy: Option<Instant>,
    /// The tool calls the prompt made, and the tokens the model wrote.
    prompt_tools: usize,
    prompt_output: u64,
    scroll: usize,
    /// Whether the transcript stays at its end as it grows.
    follow: bool,
    pending: Option<Pending>,
    tree_scroll: usize,
    /// Whether the tree stays at its end as it grows.
    tree_follow: bool,
    /// Whether the tree scrolls to the node picked at the next draw.
    tree_reveal: bool,
    /// The node the tree keys move from.
    tree_pick: Node,
    /// The block the transcript keys move from.
    pick: Option<Block>,
    hover: Option<Block>,
    /// The node last gone to from the tree, until the transcript scrolls.
    jumped: Option<Node>,
    /// Where a drag started, and where it is.
    drag: Option<(Cell, Cell)>,
    selection: Option<(Cell, Cell)>,
    /// What the status line tells after the context, and until when.
    message: Option<(&'static str, Instant)>,
    started: Instant,
    folder: String,
    /// What the last draw showed, for the mouse.
    left: Rect,
    tree: Rect,
    input_area: Rect,
    rows: Vec<Row>,
    tree_rows: Vec<TreeRow>,
    markdown: markdown::Cache,
    /// What the logo tells next to it, until another conversation shows.
    info: Vec<Info>,
    /// Whether to ring the bell when a long prompt ends or asks.
    notify: bool,
    /// Why the bell is due, until the next draw rings it.
    bell: Option<&'static str>,
    /// The search in the conversation, while open.
    search: Option<Search>,
    /// Whether the colors are those of a light terminal.
    light: bool,
}

impl App {
    /// The screen of `conversation`, with `history` for the prompt.
    pub fn new(conversation: Conversation, status: StatusInfo, history: History) -> Self {
        Self {
            conversation,
            status,
            expanded: HashSet::new(),
            thoughts: false,
            folded: HashSet::new(),
            focus: Focus::Prompt,
            input: Input::default(),
            history,
            ask: None,
            picker: None,
            plan: false,
            completion: Completion::default(),
            images: Vec::new(),
            queued: Vec::new(),
            busy: None,
            prompt_tools: 0,
            prompt_output: 0,
            scroll: 0,
            follow: true,
            pending: None,
            tree_scroll: 0,
            tree_follow: true,
            tree_reveal: false,
            tree_pick: Node {
                turn: 0,
                step: None,
            },
            pick: None,
            hover: None,
            jumped: None,
            drag: None,
            selection: None,
            message: None,
            started: Instant::now(),
            folder: footer::folder(),
            left: Rect::default(),
            tree: Rect::default(),
            input_area: Rect::default(),
            rows: Vec::new(),
            tree_rows: Vec::new(),
            markdown: markdown::Cache::default(),
            info: Vec::new(),
            notify: false,
            bell: None,
            search: None,
            light: false,
        }
    }

    pub fn conversation(&self) -> &Conversation {
        &self.conversation
    }

    pub fn status(&self) -> &StatusInfo {
        &self.status
    }

    pub fn status_mut(&mut self) -> &mut StatusInfo {
        &mut self.status
    }

    /// Show `conversation` instead, from its start, with the prompt and
    /// what completes it as they are.
    pub fn reset(&mut self, conversation: Conversation) {
        let history = std::mem::take(&mut self.history);
        let fresh = Self::new(conversation, self.status.clone(), history);
        let old = std::mem::replace(self, fresh);
        self.input = old.input;
        self.plan = old.plan;
        self.completion = old.completion;
        self.images = old.images;
        self.started = old.started;
        self.notify = old.notify;
        self.light = old.light;
    }

    pub fn expanded(&self) -> &HashSet<Block> {
        &self.expanded
    }

    /// Whether the agent only plans, changing nothing.
    pub fn plan(&self) -> bool {
        self.plan
    }

    pub fn focus(&self) -> Focus {
        self.focus
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }

    pub fn queued(&self) -> &[String] {
        &self.queued
    }

    /// The rows of the transcript at the last draw.
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// The rows of the tree at the last draw.
    pub fn tree_rows(&self) -> &[TreeRow] {
        &self.tree_rows
    }

    /// The area of the transcript at the last draw.
    pub fn left(&self) -> Rect {
        self.left
    }

    /// The area of the prompt at the last draw.
    pub fn prompt_area(&self) -> Rect {
        self.input_area
    }

    /// The area of the tree at the last draw.
    pub fn tree(&self) -> Rect {
        self.tree
    }

    /// A prompt for `text` starts.
    pub fn start_prompt(&mut self, text: &str) {
        self.conversation.start(text);
        // Its commands may change them.
        self.completion.forget_files();
        self.start_work();
    }

    /// Work that Esc stops starts.
    pub fn start_work(&mut self) {
        self.busy = Some(Instant::now());
        (self.prompt_tools, self.prompt_output) = (0, 0);
        self.follow = true;
        self.tree_follow = true;
    }

    /// The work that ran ended with `outcome`: done, failed with an
    /// error, or `None` when stopped.
    pub fn end_prompt(&mut self, outcome: Option<Result<(), String>>) {
        self.conversation.interrupt();
        self.ask = None;
        match outcome {
            Some(Ok(())) => {
                self.ring_if_long("Prompt done");
                self.summary();
            }
            Some(Err(error)) => {
                self.ring_if_long("Prompt failed");
                self.notice(&format!("error: {error}"));
            }
            None => self.notice("stopped"),
        }
        self.busy = None;
    }

    /// Make the work that runs look started `elapsed` ago, for tests.
    pub fn set_elapsed(&mut self, elapsed: Duration) {
        if self.busy.is_some() {
            self.busy = Instant::now().checked_sub(elapsed);
        }
    }

    /// Ring the bell when a long prompt ends or asks a question.
    pub fn set_notify(&mut self, notify: bool) {
        self.notify = notify;
    }

    /// Draw with the colors of a light terminal.
    pub fn set_light(&mut self, light: bool) {
        self.light = light;
    }

    /// Why the bell is due, if it is, clearing it.
    pub fn take_bell(&mut self) -> Option<&'static str> {
        self.bell.take()
    }

    /// Make the bell due for `reason` when the work has run for long, as
    /// the user may have stopped watching it.
    fn ring_if_long(&mut self, reason: &'static str) {
        let long = self.busy.is_some_and(|t| t.elapsed() >= LONG_PROMPT);
        if self.notify && long {
            self.bell = Some(reason);
        }
    }

    /// Tell how long the work ran, the tools it called and the tokens the
    /// model wrote.
    fn summary(&mut self) {
        let elapsed = self
            .busy
            .map_or(Duration::ZERO, |started| started.elapsed());
        if let Some(text) = transcript::summary(elapsed, self.prompt_tools, self.prompt_output) {
            self.notice(&text);
        }
    }

    /// Complete the files of `root` after `@` in the prompt.
    pub fn complete_files_in(&mut self, root: PathBuf) {
        self.completion.set_root(root);
    }

    /// Complete `/name` with the custom `commands` and the `skills`.
    pub fn complete_custom(&mut self, commands: &[Command], skills: &[Skill]) {
        self.completion.set_custom(commands, skills);
    }

    /// The thinking efforts the model takes, when its provider says.
    pub fn thinking_levels(&self) -> Option<&[Thinking]> {
        self.completion.thinking_levels()
    }

    pub fn set_thinking_levels(&mut self, levels: Option<Vec<Thinking>>) {
        self.completion.set_thinking_levels(levels);
    }

    /// Let the user pick in `picker`.
    pub fn pick(&mut self, picker: Picker) {
        self.search = None;
        self.picker = Some(picker);
        self.focus = Focus::Prompt;
    }

    /// Tell `info` next to the logo.
    pub fn set_info(&mut self, info: Vec<Info>) {
        self.info = info;
    }

    /// Put `image` in the prompt, as a word naming it.
    pub fn paste_image(&mut self, image: Image) {
        let name = format!("[Image #{}]", self.images.len() + 1);
        self.input.paste(&name);
        self.images.push((name, image));
    }

    /// Take the pasted images, with their names, that the prompt `text`
    /// still names.
    pub fn take_images(&mut self, text: &str) -> Vec<(String, Image)> {
        let mut images = std::mem::take(&mut self.images);
        images.retain(|(name, _)| text.contains(name.as_str()));
        images
    }

    /// The agent asks `text`, suggesting the answers `options`.
    pub fn ask(&mut self, text: &str, options: &[String]) {
        self.ask = Some(Ask::new(text, options));
        self.search = None;
        self.focus = Focus::Prompt;
        self.follow = true;
        self.ring_if_long("Question waiting");
    }

    /// `text` waits for the agent, which takes it in its next turn.
    pub fn queue(&mut self, text: String) {
        self.queued.push(text);
    }

    /// Put the messages that did not join back in the editor.
    pub fn restore_queued(&mut self, texts: Vec<String>) {
        self.queued.clear();
        if texts.is_empty() {
            return;
        }
        let mut all = texts.join("\n\n");
        if !self.input.is_empty() {
            all.push_str("\n\n");
            all.push_str(self.input.text());
        }
        self.input.set_text(&all);
    }

    pub fn notice(&mut self, text: &str) {
        self.conversation.notice(text);
    }

    /// Tell `text` in the status line for `time`.
    pub fn show_message(&mut self, text: &'static str, time: Duration) {
        self.message = Some((text, Instant::now() + time));
    }

    /// How long the message still shows, if there is one.
    pub fn message_left(&self) -> Option<Duration> {
        let (_, until) = self.message?;
        Some(until.saturating_duration_since(Instant::now()))
    }

    /// The turns from now on are of a copy of the session `from`.
    pub fn fork(&mut self, from: &str) {
        self.conversation.fork(from);
    }

    /// Show what the agent reports.
    pub fn apply(&mut self, update: Update) {
        match &update {
            Update::TurnEnd(Some(usage)) => {
                self.status.usage += *usage;
                self.status.context = usage.prompt();
                self.prompt_output += usage.output;
            }
            Update::TaskUsage(usage) => {
                self.status.usage += *usage;
                self.prompt_output += usage.output;
            }
            Update::ToolCall { .. } => self.prompt_tools += 1,
            Update::Compacted(_) => self.status.context = 0,
            Update::Steered(text) => {
                if let Some(i) = self.queued.iter().position(|q| q == text) {
                    self.queued.remove(i);
                }
            }
            _ => {}
        }
        self.conversation.apply(update);
    }

    /// The frame of the spinner, from the time the UI started.
    fn spinner_frame(&self) -> usize {
        let frame = self.started.elapsed().as_millis() / SPINNER_FRAME.as_millis();
        frame as usize % SPINNER.len()
    }

    /// What the agent does, while a prompt runs.
    fn activity(&self) -> Option<Activity> {
        let started = self.busy?;
        let steps = self.conversation.turns.last().map(|t| t.steps.as_slice());
        let running = steps
            .unwrap_or_default()
            .iter()
            .any(|s| s.status() == Status::Running);
        let label = if self.conversation.thinking {
            "Thinking"
        } else if running {
            "Running"
        } else {
            "Working"
        };
        Some(Activity {
            label,
            elapsed: started.elapsed(),
            tokens: self.prompt_output,
        })
    }

    /// The terminal title: what the agent does, as the activity tells.
    pub fn title(&self) -> String {
        let activity = match self.activity() {
            _ if self.ask.is_some() => "Question",
            Some(activity) => activity.label,
            None => return TITLE.to_owned(),
        };
        format!("{TITLE}: {activity}")
    }

    /// The footer as it shows now.
    fn footer(&self) -> Footer<'_> {
        Footer {
            input: &self.input,
            ask: self.ask.as_ref(),
            picker: self.picker.as_ref(),
            completion: &self.completion,
            search: self.search.as_ref(),
            plan: self.plan,
            activity: self.activity(),
            queued: &self.queued,
            frame: self.spinner_frame(),
            cursor: self.focus == Focus::Prompt,
            model: &self.status.model,
            thinking: self.status.thinking,
            context: self.status.context,
            compact_at: self.status.compact_at,
            sandbox: self.status.sandbox,
            folder: &self.folder,
            message: self.message.map(|(text, _)| text),
        }
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        use Constraint::{Fill, Length};
        if self.message_left() == Some(Duration::ZERO) {
            self.message = None;
        }
        // A narrow terminal leaves the whole width to the conversation.
        let wide = frame.area().width >= tree::MIN_SCREEN_WIDTH;
        let side = if wide { tree::WIDTH } else { 0 };
        let [main, side] = Layout::horizontal([Fill(1), Length(side)]).areas(frame.area());
        frame.buffer_mut().set_style(main, theme::BASE);
        let main = main.inner(Margin::new(1, 0));
        let footer_height = self.footer().height(main.width);
        let [left, bottom] = Layout::vertical([Fill(1), Length(footer_height)]).areas(main);
        self.left = left;
        self.tree = if wide {
            self.draw_side(frame, side)
        } else {
            if self.focus == Focus::Tree {
                self.focus = Focus::Prompt;
            }
            Rect::default()
        };

        let spinner = SPINNER[self.spinner_frame()];
        self.rows = transcript::rows(
            &self.conversation,
            &self.expanded,
            self.thoughts,
            &mut self.markdown,
            left.width,
            spinner,
        );
        // A conversation shown again starts under the logo.
        if !self.conversation.turns.is_empty() {
            let logo = logo::lines(&self.info).into_iter().chain([Line::default()]);
            let logo = logo.map(|line| Row {
                line,
                block: None,
                node: None,
            });
            self.rows.splice(0..0, logo);
        }
        if let Some(row) = self.search.as_mut().and_then(|s| s.update(&self.rows)) {
            self.pending = Some(Pending::Row(row));
        }
        self.tree_rows = if wide {
            tree::rows(&self.conversation, &self.folded, self.tree.width, spinner)
        } else {
            Vec::new()
        };
        self.settle_scroll();

        self.draw_transcript(frame);
        self.draw_tree(frame);
        // Last, as it tells what the search found.
        self.input_area = self.footer().render(frame, bottom);
        if self.light {
            theme::to_day(frame.buffer_mut());
        }
    }

    /// The side bar in `side`: its border, the plan at its top, and the
    /// area of the tree under it, returned.
    fn draw_side(&self, frame: &mut Frame, side: Rect) -> Rect {
        use Constraint::{Fill, Length};
        frame.buffer_mut().set_style(side, theme::SIDEBAR);
        let [border, side] = Layout::horizontal([Length(1), Fill(1)]).areas(side);
        for y in border.top()..border.bottom() {
            let cell = &mut frame.buffer_mut()[(border.x, y)];
            cell.set_symbol("│").set_style(theme::BORDER_IDLE);
        }
        let tree = side.inner(Margin::new(1, 1));
        // The plan stays at the top, over at most half of the pane.
        let plan = tree::plan(
            &self.conversation.plan,
            tree.width,
            usize::from(tree.height / 2),
        );
        let [plan_area, tree] = Layout::vertical([Length(plan.len() as u16), Fill(1)]).areas(tree);
        for (y, line) in (plan_area.top()..).zip(plan) {
            frame.render_widget(line, Rect::new(plan_area.x, y, plan_area.width, 1));
        }
        tree
    }

    fn max_scroll(&self) -> usize {
        self.rows
            .len()
            .saturating_sub(usize::from(self.left.height))
    }

    /// Scroll as the last keys and clicks asked, or to the end when
    /// following.
    fn settle_scroll(&mut self) {
        let height = usize::from(self.left.height);
        let first = |f: &dyn Fn(&Row) -> bool| self.rows.iter().position(f);
        let reveal = |row: usize| {
            if row < self.scroll {
                row
            } else if row >= self.scroll + height {
                row + 1 - height
            } else {
                self.scroll
            }
        };
        let target = match self.pending.take() {
            Some(Pending::Top(node)) => first(&|r| r.node == Some(node)),
            Some(Pending::Reveal(block)) => first(&|r| r.block == Some(block)).map(reveal),
            Some(Pending::Row(row)) => Some(reveal(row)),
            None => None,
        };
        if let Some(row) = target.filter(|&row| row != self.scroll) {
            self.scroll = row;
            self.follow = false;
        }
        let max = self.max_scroll();
        if self.follow {
            self.scroll = max;
        }
        self.scroll = self.scroll.min(max);
    }

    fn draw_transcript(&self, frame: &mut Frame) {
        let area = self.left;
        let end = self.rows.len().min(self.scroll + usize::from(area.height));
        draw_scrollbar(frame, area, self.rows.len(), self.scroll);
        if self.conversation.turns.is_empty() {
            // Under the notices, if any.
            let shown = (end - self.scroll) as u16;
            let below = Rect {
                y: area.y + shown,
                height: area.height - shown,
                ..area
            };
            draw_centered(frame, below, logo::lines(&self.info));
        }
        for (y, row) in (area.top()..).zip(&self.rows[self.scroll..end]) {
            let mut line = row.line.clone();
            if let Some(bg) = row.block.and_then(|b| self.background(b)) {
                line.style.bg = line.style.bg.or(Some(bg));
            }
            frame.render_widget(
                line,
                Rect {
                    y,
                    height: 1,
                    ..area
                },
            );
        }
        if let Some(search) = &self.search {
            let shown = self.scroll..end;
            for m in search.matches().iter().filter(|m| shown.contains(&m.row)) {
                let cells = Rect {
                    x: area.x + m.cols.start as u16,
                    y: area.y + (m.row - self.scroll) as u16,
                    width: m.cols.len() as u16,
                    height: 1,
                };
                let style = if search.is_current(m) {
                    theme::FOUND
                } else {
                    theme::MATCH
                };
                frame
                    .buffer_mut()
                    .set_style(cells.intersection(area), style);
            }
        }
        let selected = self.selected_cols().into_iter();
        for (row, cols) in selected.filter(|(row, _)| (self.scroll..end).contains(row)) {
            let cells = Rect {
                x: area.x + cols.start as u16,
                y: area.y + (row - self.scroll) as u16,
                width: cols.len() as u16,
                height: 1,
            };
            frame
                .buffer_mut()
                .set_style(cells.intersection(area), theme::SELECTION);
        }
    }

    /// The background of the rows of `block`: picked, gone to from the
    /// tree, or under the mouse.
    fn background(&self, block: Block) -> Option<Color> {
        let jumped = self
            .jumped
            .is_some_and(|n| n.turn == block.turn && n.step == Some(block.step));
        if jumped || (self.focus == Focus::Transcript && self.pick == Some(block)) {
            Some(theme::PICKED)
        } else if self.hover == Some(block) {
            Some(theme::HOVER)
        } else {
            None
        }
    }

    fn max_tree_scroll(&self) -> usize {
        (self.tree_rows.len()).saturating_sub(usize::from(self.tree.height))
    }

    /// Scroll the tree to the node picked with the keys, or to its end
    /// when following.
    fn settle_tree_scroll(&mut self) {
        let height = usize::from(self.tree.height);
        let max = self.max_tree_scroll();
        let pick = self.tree_row(self.tree_pick);
        if let Some(pick) = pick.filter(|_| std::mem::take(&mut self.tree_reveal)) {
            if pick < self.tree_scroll {
                self.tree_scroll = pick;
            } else if pick >= self.tree_scroll + height {
                self.tree_scroll = pick + 1 - height;
            }
            self.tree_follow = self.tree_scroll >= max;
        }
        if self.tree_follow {
            self.tree_scroll = max;
        }
        self.tree_scroll = self.tree_scroll.min(max);
    }

    fn draw_tree(&mut self, frame: &mut Frame) {
        self.settle_tree_scroll();
        let area = self.tree;
        let height = usize::from(area.height);
        if self.tree_rows.is_empty() {
            let empty = Line::styled(tree::EMPTY, theme::MUTED);
            draw_centered(frame, area, vec![empty]);
        }
        draw_scrollbar(frame, area, self.tree_rows.len(), self.tree_scroll);
        let end = self.tree_rows.len().min(self.tree_scroll + height);
        for (y, row) in (area.top()..).zip(&self.tree_rows[self.tree_scroll..end]) {
            let mut line = row.line.clone();
            let picked = self.focus == Focus::Tree && row.node == Some(self.tree_pick);
            if picked || row.node.is_some_and(|n| self.jumped == Some(n)) {
                line.style.bg = Some(theme::PICKED);
            }
            frame.render_widget(
                line,
                Rect {
                    y,
                    height: 1,
                    ..area
                },
            );
        }
    }

    pub fn handle(&mut self, event: Event) -> Action {
        let action = self.event(event);
        self.completion.update(self.input.text());
        // The arrows go on in the history, not in a list over it.
        if self.input.in_history() {
            self.completion.dismiss();
        }
        action
    }

    fn event(&mut self, event: Event) -> Action {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.key(key),
            Event::Mouse(mouse) => self.mouse(mouse),
            Event::Paste(text) => {
                if let Some(picker) = &mut self.picker {
                    picker.paste(&text);
                } else if let Some(search) = &mut self.search {
                    search.paste(&text);
                } else if self.focus == Focus::Prompt {
                    match &mut self.ask {
                        Some(ask) => ask.answer.paste(&text),
                        None => self.input.paste(&text),
                    };
                }
                Action::None
            }
            _ => Action::None,
        }
    }

    fn key(&mut self, key: KeyEvent) -> Action {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        // Before all that Ctrl-C stops, clears or closes.
        if ctrl
            && key.code == KeyCode::Char('c')
            && let Some(text) = self.take_selection()
        {
            self.show_message("copied", COPIED_TIME);
            return Action::Copy(text);
        }
        if let Some(picker) = &mut self.picker {
            return match picker.key(key) {
                Some(Outcome::Run(command)) => {
                    self.picker = None;
                    Action::Slash(command)
                }
                Some(Outcome::Close) => {
                    self.picker = None;
                    Action::None
                }
                None => Action::None,
            };
        }
        if let Some(action) = self.search_key(key) {
            return action;
        }
        if self.focus == Focus::Prompt && self.ask.is_none() && self.completion_key(key) {
            return Action::None;
        }
        let page = usize::from(self.left.height.saturating_sub(2)).max(1);
        match key.code {
            KeyCode::Char('c') if ctrl && self.busy.is_some() => return Action::Cancel,
            KeyCode::Char('c') if ctrl => {
                self.input.clear();
                self.images.clear();
            }
            KeyCode::Char('v') if ctrl && self.focus == Focus::Prompt && self.ask.is_none() => {
                if self.busy.is_none() {
                    return Action::PasteImage;
                }
                self.notice("images can be pasted once the prompt ends");
            }
            KeyCode::Char('d') if ctrl && self.input.is_empty() => return Action::Quit,
            KeyCode::Char('o') if ctrl => self.toggle_all(),
            KeyCode::Char('f') if ctrl && self.ask.is_none() => {
                self.search = Some(Search::default());
                self.focus = Focus::Prompt;
            }
            KeyCode::Tab => {
                self.focus = self.focus.next();
                // A hidden tree takes no keys.
                if self.focus == Focus::Tree && self.tree.is_empty() {
                    self.focus = Focus::Prompt;
                } else if self.focus == Focus::Tree {
                    self.pick_in_view();
                }
            }
            KeyCode::BackTab if self.busy.is_none() => self.plan = !self.plan,
            KeyCode::Esc if self.busy.is_some() => return Action::Cancel,
            // A question of the UI, not of the agent, which waits.
            KeyCode::Esc if self.ask.is_some() => {
                self.ask = None;
                return Action::Cancel;
            }
            KeyCode::Esc => {
                self.selection = None;
                self.jumped = None;
                self.focus = Focus::Prompt;
            }
            KeyCode::PageUp => self.scroll_up(page),
            KeyCode::PageDown => self.scroll_down(page),
            KeyCode::Home if ctrl || self.focus == Focus::Transcript => {
                self.scroll_up(self.scroll);
            }
            KeyCode::End if ctrl || self.focus == Focus::Transcript => {
                self.scroll_down(self.max_scroll());
            }
            code => match self.focus {
                Focus::Prompt => return self.prompt_key(key),
                Focus::Transcript => self.transcript_key(code),
                Focus::Tree => self.tree_key(code),
            },
        }
        Action::None
    }

    /// Search with `key`, while searching. Esc closes the search, and so
    /// does Ctrl-C unless it stops the prompt; Ctrl-O and the keys that
    /// scroll go through.
    fn search_key(&mut self, key: KeyEvent) -> Option<Action> {
        let search = self.search.as_mut()?;
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Char('c') if ctrl && self.busy.is_some() => return None,
            KeyCode::Char('o') if ctrl => return None,
            KeyCode::PageUp | KeyCode::PageDown => return None,
            KeyCode::Home | KeyCode::End if ctrl => return None,
            KeyCode::Esc => self.search = None,
            KeyCode::Char('c') if ctrl => self.search = None,
            _ => search.key(key),
        }
        Some(Action::None)
    }

    /// Pick with `key` in the completion list, if open. Returns whether
    /// it did.
    fn completion_key(&mut self, key: KeyEvent) -> bool {
        if !self.completion.is_open() {
            return false;
        }
        let ctrl = key.modifiers == KeyModifiers::CONTROL;
        let plain = key.modifiers.is_empty();
        match key.code {
            KeyCode::Esc if plain => self.completion.dismiss(),
            KeyCode::Up if plain => self.completion.move_up(),
            KeyCode::Char('p') if ctrl => self.completion.move_up(),
            KeyCode::Down if plain => self.completion.move_down(),
            KeyCode::Char('n') if ctrl => self.completion.move_down(),
            KeyCode::Tab | KeyCode::Enter if plain => {
                let Some(item) = self.completion.selected() else {
                    return false;
                };
                // Enter sends a command typed whole, unless another is picked.
                let typed = self.input.text().trim();
                let whole = typed.eq_ignore_ascii_case(item.insert.trim())
                    || (!typed.contains(' ') && matches!(slash::parse(typed), Some(Ok(_))));
                if key.code == KeyCode::Enter && whole && !self.completion.navigated() {
                    return false;
                }
                self.input.set_text(&item.insert);
            }
            _ => return false,
        }
        true
    }

    /// Edit the prompt with `key`, or send it on Enter.
    fn prompt_key(&mut self, key: KeyEvent) -> Action {
        if let Some(ask) = &mut self.ask {
            let Some(answer) = ask.key(key) else {
                return Action::None;
            };
            self.ask = None;
            return Action::Answer(answer);
        }
        if key.code != KeyCode::Enter || !key.modifiers.is_empty() {
            self.input.handle_key(key, self.history.entries());
            return Action::None;
        }
        let text = self.input.text().trim();
        let shell = text
            .strip_prefix('!')
            .map(|command| command.trim().to_owned());
        let command = slash::parse(text);
        // Commands wait for the prompt that runs to end.
        let busy = self.busy.is_some() && (shell.is_some() || command.is_some());
        if text.is_empty() || busy || shell.as_deref() == Some("") {
            return Action::None;
        }
        if let Some(Err(name)) = &command
            && !self.completion.is_custom(name)
        {
            self.notice(&format!("unknown command: /{name} (try /help)"));
            return Action::None;
        }
        let text = self.input.take();
        if let Err(err) = self.history.record(&text) {
            self.notice(&format!(
                "warning: could not save the prompt history: {err}"
            ));
        }
        self.follow = true;
        match (shell, command) {
            (Some(shell), _) => Action::Shell(shell),
            (_, Some(Ok(command))) => Action::Slash(command),
            _ => Action::Submit(text),
        }
    }

    fn transcript_key(&mut self, code: KeyCode) {
        match code {
            KeyCode::Up | KeyCode::Down => {
                let mut shown: Vec<Block> = self.rows.iter().filter_map(|r| r.block).collect();
                shown.dedup();
                let at = self.pick.and_then(|p| shown.iter().position(|&b| b == p));
                let next = match (code, at) {
                    (KeyCode::Up, Some(i)) => i.saturating_sub(1),
                    (KeyCode::Up, None) => shown.len().saturating_sub(1),
                    (_, Some(i)) => (i + 1).min(shown.len().saturating_sub(1)),
                    (_, None) => 0,
                };
                if let Some(&block) = shown.get(next) {
                    self.pick = Some(block);
                    self.pending = Some(Pending::Reveal(block));
                }
            }
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(block) = self.pick {
                    self.toggle(block);
                }
            }
            _ => {}
        }
    }

    /// The first row of the tree that goes to `node`.
    fn tree_row(&self, node: Node) -> Option<usize> {
        self.tree_rows.iter().position(|r| r.node == Some(node))
    }

    fn tree_key(&mut self, code: KeyCode) {
        let pick = self.tree_pick;
        let at = self.tree_row(pick).unwrap_or(0);
        let (before, after) = self.tree_rows.split_at(at);
        let next = match code {
            KeyCode::Up => before.iter().rev().find_map(|r| r.node),
            KeyCode::Down => after.iter().filter_map(|r| r.node).find(|&n| n != pick),
            KeyCode::Enter => return self.jump(pick),
            KeyCode::Char(' ') => return self.fold(pick.turn),
            _ => return,
        };
        if let Some(node) = next {
            self.tree_pick = node;
            self.tree_reveal = true;
        }
    }

    /// Pick the last node the tree shows, unless the one picked shows.
    fn pick_in_view(&mut self) {
        let height = usize::from(self.tree.height);
        let end = self.tree_rows.len().min(self.tree_scroll + height);
        let shown = &self.tree_rows[self.tree_scroll.min(end)..end];
        if !shown.iter().any(|r| r.node == Some(self.tree_pick))
            && let Some(node) = shown.iter().rev().find_map(|r| r.node)
        {
            self.tree_pick = node;
        }
    }

    fn mouse(&mut self, mouse: MouseEvent) -> Action {
        let pos = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Moved => self.hover = self.block_at(pos),
            MouseEventKind::ScrollUp if self.tree.contains(pos) => {
                self.tree_scroll = self.tree_scroll.saturating_sub(WHEEL_ROWS);
                self.tree_follow = false;
            }
            MouseEventKind::ScrollDown if self.tree.contains(pos) => {
                let max = self.max_tree_scroll();
                self.tree_scroll = (self.tree_scroll + WHEEL_ROWS).min(max);
                self.tree_follow = self.tree_scroll == max;
            }
            MouseEventKind::ScrollUp => self.scroll_up(WHEEL_ROWS),
            MouseEventKind::ScrollDown => self.scroll_down(WHEEL_ROWS),
            MouseEventKind::Down(MouseButton::Left) => {
                self.selection = None;
                if self.left.contains(pos)
                    && let Some(cell) = self.cell_at(pos)
                {
                    self.drag = Some((cell, cell));
                } else if self.tree.contains(pos) {
                    self.click_tree(pos);
                } else if self.input_area.contains(pos) {
                    self.focus = Focus::Prompt;
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                if let Some(cell) = self.cell_at(pos)
                    && let Some((_, to)) = &mut self.drag
                {
                    *to = cell;
                }
            }
            MouseEventKind::Up(MouseButton::Left) => match self.drag.take() {
                Some((from, to)) if from == to => self.click_transcript(from.0),
                Some(drag) => {
                    self.selection = Some(drag);
                    return Action::Copy(self.selected_text());
                }
                None => {}
            },
            _ => {}
        }
        Action::None
    }

    /// The block of the transcript row at `pos`.
    pub fn block_at(&self, pos: Position) -> Option<Block> {
        if !self.left.contains(pos) {
            return None;
        }
        let row = self.scroll + usize::from(pos.y - self.left.y);
        self.rows.get(row).and_then(|r| r.block)
    }

    /// The transcript cell at `pos`, or the nearest one.
    fn cell_at(&self, pos: Position) -> Option<Cell> {
        let area = self.left;
        if area.is_empty() {
            return None;
        }
        let y = pos.y.clamp(area.top(), area.bottom() - 1);
        let x = pos.x.clamp(area.left(), area.right() - 1);
        Some((
            self.scroll + usize::from(y - area.y),
            usize::from(x - area.x),
        ))
    }

    fn click_transcript(&mut self, row: usize) {
        self.jumped = None;
        if let Some(block) = self.rows.get(row).and_then(|r| r.block) {
            self.toggle(block);
        }
    }

    fn click_tree(&mut self, pos: Position) {
        let row = self.tree_scroll + usize::from(pos.y - self.tree.y);
        let Some(node) = self.tree_rows.get(row).and_then(|r| r.node) else {
            return;
        };
        self.focus = Focus::Tree;
        self.tree_pick = node;
        // The fold mark of a turn folds it; the rest goes to the node.
        if node.step.is_none() && pos.x < self.tree.x + 2 {
            self.fold(node.turn);
        } else {
            self.jump(node);
        }
    }

    /// Show `node` at the top of the transcript.
    fn jump(&mut self, node: Node) {
        self.jumped = Some(node);
        self.pending = Some(Pending::Top(node));
    }

    fn fold(&mut self, turn: usize) {
        if !self.folded.remove(&turn) {
            self.folded.insert(turn);
        }
        self.tree_pick = Node { turn, step: None };
        self.tree_reveal = true;
    }

    /// Expand `block`, or crop it again.
    pub fn toggle(&mut self, block: Block) {
        if !self.expanded.remove(&block) {
            self.expanded.insert(block);
        }
        self.pending = Some(Pending::Reveal(block));
    }

    /// Show the thoughts and expand every block, or hide and crop them all
    /// when some show whole.
    pub fn toggle_all(&mut self) {
        self.thoughts = !self.thoughts && self.expanded.is_empty();
        if self.thoughts {
            self.expanded = blocks(&self.conversation.turns).collect();
        } else {
            self.expanded.clear();
        }
    }

    fn scroll_up(&mut self, rows: usize) {
        self.scroll = self.scroll.saturating_sub(rows);
        self.follow = false;
        self.jumped = None;
    }

    fn scroll_down(&mut self, rows: usize) {
        let max = self.max_scroll();
        self.scroll = (self.scroll + rows).min(max);
        self.follow = self.scroll == max;
        self.jumped = None;
    }

    /// The selection, or the drag that makes it, first cell first.
    fn selected(&self) -> Option<(Cell, Cell)> {
        let (a, b) = self.drag.filter(|(a, b)| a != b).or(self.selection)?;
        Some((a.min(b), a.max(b)))
    }

    /// The rows of the selection, with the columns it takes of each: up
    /// to the end of their text, not the blank after it.
    fn selected_cols(&self) -> Vec<(usize, Range<usize>)> {
        let Some((from, to)) = self.selected() else {
            return Vec::new();
        };
        let rows = self.rows.iter().enumerate().take(to.0 + 1).skip(from.0);
        rows.map(|(i, row)| {
            let start = if i == from.0 { from.1 } else { 0 };
            let end = row.text().trim_end().width();
            let stop = if i == to.0 { end.min(to.1 + 1) } else { end };
            (i, start..stop.max(start))
        })
        .collect()
    }

    /// The text of the selection, a line per row.
    pub fn selected_text(&self) -> String {
        let lines: Vec<String> = (self.selected_cols().into_iter())
            .map(|(i, cols)| slice_cols(&self.rows[i].text(), cols.start, cols.end).to_owned())
            .collect();
        lines.join("\n")
    }

    /// Clear the selection, and return its text unless it is blank.
    fn take_selection(&mut self) -> Option<String> {
        let text = self.selected_text();
        self.selection = None;
        (!text.trim().is_empty()).then_some(text)
    }
}

/// Draw `lines` as a block in the middle of `area`, if they fit in its
/// height: the ends of those too wide are cut.
fn draw_centered(frame: &mut Frame, area: Rect, lines: Vec<Line<'_>>) {
    let height = lines.len() as u16;
    if height > area.height {
        return;
    }
    let width = lines.iter().map(Line::width).max().unwrap_or(0) as u16;
    let x = area.x + area.width.saturating_sub(width) / 2;
    let top = area.y + (area.height - height) / 2;
    for (y, line) in (top..).zip(lines) {
        frame.render_widget(line, Rect::new(x, y, area.right() - x, 1));
    }
}

/// The rows of the thumb of a scrollbar `height` rows high, for `rows`
/// rows scrolled by `scroll`; none when they all show.
pub fn scrollbar(rows: usize, height: usize, scroll: usize) -> Option<Range<usize>> {
    let max = rows
        .checked_sub(height)
        .filter(|&max| max > 0 && height > 0)?;
    let len = (height * height / rows).max(1);
    let top = (height - len) * scroll.min(max) / max;
    Some(top..top + len)
}

/// The scrollbar of a pane in `area` showing `rows` rows scrolled by
/// `scroll`, in the margin right of it.
fn draw_scrollbar(frame: &mut Frame, area: Rect, rows: usize, scroll: usize) {
    let Some(thumb) = scrollbar(rows, usize::from(area.height), scroll) else {
        return;
    };
    for y in thumb {
        let cell = &mut frame.buffer_mut()[(area.right(), area.y + y as u16)];
        cell.set_symbol("┃").set_style(theme::MUTED);
    }
}
