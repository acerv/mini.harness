// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Both panes and the prompt line, and how they answer the mouse and the
//! keys.

use std::collections::{HashSet, VecDeque};
use std::io::{self, Write};
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use ratatui::Frame;
use ratatui::crossterm::event::{
    Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
};
use ratatui::layout::{Constraint, Layout, Margin, Position, Rect};
use ratatui::style::Color;

use crate::demo;
use crate::footer::{self, Activity, Footer, SPINNER};
use crate::session::{Block, Node, Step, Turn, blocks};
use crate::text::slice_cols;
use crate::theme;
use crate::transcript::{self, Row};
use crate::tree::{self, TreeRow};

const SPINNER_FRAME: Duration = Duration::from_millis(80);

/// Rows a turn of the mouse wheel scrolls.
const WHEEL_ROWS: usize = 3;

/// How long a made-up tool call runs, and the pause after other steps.
const TOOL_DELAY: Duration = Duration::from_millis(900);
const STEP_DELAY: Duration = Duration::from_millis(400);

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
}

/// A made-up answer, played one step at a time.
struct Script {
    steps: VecDeque<Step>,
    /// The step that runs, as it will end.
    running: Option<Step>,
    next: Instant,
    started: Instant,
}

pub struct App {
    session: Vec<Turn>,
    expanded: HashSet<Block>,
    /// Turns whose steps the tree hides.
    folded: HashSet<usize>,
    focus: Focus,
    input: String,
    scroll: usize,
    /// Whether the transcript stays at its end as it grows.
    follow: bool,
    pending: Option<Pending>,
    tree_scroll: usize,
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
    script: Option<Script>,
    started: Instant,
    folder: String,
    /// What the last draw showed, for the mouse.
    left: Rect,
    tree: Rect,
    input_area: Rect,
    rows: Vec<Row>,
    tree_rows: Vec<TreeRow>,
    quit: bool,
}

impl App {
    pub fn new(session: Vec<Turn>) -> Self {
        Self {
            session,
            expanded: HashSet::new(),
            folded: HashSet::new(),
            focus: Focus::Prompt,
            input: String::new(),
            scroll: 0,
            follow: false,
            pending: None,
            tree_scroll: 0,
            tree_pick: Node {
                turn: 0,
                step: None,
            },
            pick: None,
            hover: None,
            jumped: None,
            drag: None,
            selection: None,
            script: None,
            started: Instant::now(),
            folder: footer::folder(),
            left: Rect::default(),
            tree: Rect::default(),
            input_area: Rect::default(),
            rows: Vec::new(),
            tree_rows: Vec::new(),
            quit: false,
        }
    }

    pub fn session(&self) -> &[Turn] {
        &self.session
    }

    pub fn expanded(&self) -> &HashSet<Block> {
        &self.expanded
    }

    pub fn focus(&self) -> Focus {
        self.focus
    }

    pub fn scroll(&self) -> usize {
        self.scroll
    }

    pub fn quit(&self) -> bool {
        self.quit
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

    /// The frame of the spinner, from the time the mock started.
    fn spinner_frame(&self) -> usize {
        let frame = self.started.elapsed().as_millis() / SPINNER_FRAME.as_millis();
        frame as usize % SPINNER.len()
    }

    /// What the agent does, while it plays an answer.
    fn activity(&self) -> Option<Activity> {
        let script = self.script.as_ref()?;
        Some(Activity {
            label: if script.running.is_some() {
                "Running"
            } else {
                "Working"
            },
            elapsed: script.started.elapsed(),
        })
    }

    pub fn draw(&mut self, frame: &mut Frame) {
        use Constraint::{Fill, Length};
        let spinner_frame = self.spinner_frame();
        let footer = Footer {
            input: &self.input,
            activity: self.activity(),
            frame: spinner_frame,
            cursor: self.focus == Focus::Prompt,
            folder: &self.folder,
        };
        let [main, side] = Layout::horizontal([Fill(1), Length(tree::WIDTH)]).areas(frame.area());
        frame.buffer_mut().set_style(main, theme::BASE);
        frame.buffer_mut().set_style(side, theme::SIDEBAR);
        let [left, bottom] = Layout::vertical([Fill(1), Length(footer.height())])
            .areas(main.inner(Margin::new(1, 0)));
        let [border, side] = Layout::horizontal([Length(1), Fill(1)]).areas(side);
        for y in border.top()..border.bottom() {
            let cell = &mut frame.buffer_mut()[(border.x, y)];
            cell.set_symbol("│").set_style(theme::BORDER_IDLE);
        }
        let tree = side.inner(Margin::new(1, 1));
        self.input_area = footer.render(frame, bottom);
        (self.left, self.tree) = (left, tree);

        let spinner = SPINNER[spinner_frame];
        self.rows = transcript::rows(&self.session, &self.expanded, left.width, spinner);
        self.tree_rows = tree::rows(&self.session, &self.folded, tree.width, spinner);
        self.settle_scroll();

        self.draw_transcript(frame);
        self.draw_tree(frame);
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
        let target = match self.pending.take() {
            Some(Pending::Top(node)) => first(&|r| r.node == Some(node)),
            Some(Pending::Reveal(block)) => first(&|r| r.block == Some(block)).map(|row| {
                if row < self.scroll {
                    row
                } else if row >= self.scroll + height {
                    row + 1 - height
                } else {
                    self.scroll
                }
            }),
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
        let Some((from, to)) = self.selected() else {
            return;
        };
        for row in from.0.max(self.scroll)..=to.0.min(end.saturating_sub(1)) {
            let start = if row == from.0 { from.1 } else { 0 };
            let stop = if row == to.0 {
                to.1 + 1
            } else {
                usize::from(area.width)
            };
            let cells = Rect {
                x: area.x + start as u16,
                y: area.y + (row - self.scroll) as u16,
                width: stop.saturating_sub(start) as u16,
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

    fn draw_tree(&mut self, frame: &mut Frame) {
        let area = self.tree;
        let height = usize::from(area.height);
        let pick = self.tree_rows.iter().position(|r| r.node == self.tree_pick);
        if let Some(pick) = pick.filter(|_| self.focus == Focus::Tree) {
            if pick < self.tree_scroll {
                self.tree_scroll = pick;
            } else if pick >= self.tree_scroll + height {
                self.tree_scroll = pick + 1 - height;
            }
        }
        self.tree_scroll = self
            .tree_scroll
            .min(self.tree_rows.len().saturating_sub(height));
        let end = self.tree_rows.len().min(self.tree_scroll + height);
        for (y, row) in (area.top()..).zip(&self.tree_rows[self.tree_scroll..end]) {
            let mut line = row.line.clone();
            let picked = self.focus == Focus::Tree && row.node == self.tree_pick;
            if picked || self.jumped == Some(row.node) {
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

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Key(key) if key.kind == KeyEventKind::Press => self.key(key),
            Event::Mouse(mouse) => self.mouse(mouse),
            _ => {}
        }
    }

    fn key(&mut self, key: KeyEvent) {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let page = usize::from(self.left.height.saturating_sub(2)).max(1);
        match key.code {
            KeyCode::Char('c' | 'd') if ctrl => self.quit = true,
            KeyCode::Char('o') if ctrl => self.toggle_all(),
            KeyCode::Tab => self.focus = self.focus.next(),
            KeyCode::Esc if self.script.is_some() => self.cancel(),
            KeyCode::Esc => {
                self.selection = None;
                self.jumped = None;
                self.focus = Focus::Prompt;
            }
            KeyCode::PageUp => self.scroll_up(page),
            KeyCode::PageDown => self.scroll_down(page),
            code => match self.focus {
                Focus::Prompt => self.prompt_key(code, ctrl),
                Focus::Transcript => self.transcript_key(code),
                Focus::Tree => self.tree_key(code),
            },
        }
    }

    fn prompt_key(&mut self, code: KeyCode, ctrl: bool) {
        match code {
            KeyCode::Char(c) if !ctrl => self.input.push(c),
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Enter => self.submit(),
            _ => {}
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
            KeyCode::Home => {
                self.scroll = 0;
                self.follow = false;
            }
            KeyCode::End => self.follow = true,
            _ => {}
        }
    }

    fn tree_key(&mut self, code: KeyCode) {
        let at = self
            .tree_rows
            .iter()
            .position(|r| r.node == self.tree_pick)
            .unwrap_or(0);
        let next = match code {
            KeyCode::Up => at.saturating_sub(1),
            KeyCode::Down => at + 1,
            KeyCode::Enter => return self.jump(self.tree_pick),
            KeyCode::Char(' ') => return self.fold(self.tree_pick.turn),
            _ => return,
        };
        if let Some(row) = self.tree_rows.get(next) {
            self.tree_pick = row.node;
        }
    }

    fn mouse(&mut self, mouse: MouseEvent) {
        let pos = Position::new(mouse.column, mouse.row);
        match mouse.kind {
            MouseEventKind::Moved => self.hover = self.block_at(pos),
            MouseEventKind::ScrollUp if self.tree.contains(pos) => {
                self.tree_scroll = self.tree_scroll.saturating_sub(WHEEL_ROWS);
            }
            MouseEventKind::ScrollDown if self.tree.contains(pos) => {
                self.tree_scroll += WHEEL_ROWS;
            }
            MouseEventKind::ScrollUp => self.scroll_up(WHEEL_ROWS),
            MouseEventKind::ScrollDown => self.scroll_down(WHEEL_ROWS),
            MouseEventKind::Down(MouseButton::Left) => {
                self.selection = None;
                if self.left.contains(pos) {
                    let cell = self.cell_at(pos);
                    self.drag = Some((cell, cell));
                } else if self.tree.contains(pos) {
                    self.click_tree(pos);
                } else if self.input_area.contains(pos) {
                    self.focus = Focus::Prompt;
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => {
                let cell = self.cell_at(pos);
                if let Some((_, to)) = &mut self.drag {
                    *to = cell;
                }
            }
            MouseEventKind::Up(MouseButton::Left) => match self.drag.take() {
                Some((from, to)) if from == to => self.click_transcript(from.0),
                Some(drag) => {
                    self.selection = Some(drag);
                    // Copying is best effort: the terminal may not take it.
                    let _ = copy(&self.selected_text());
                }
                None => {}
            },
            _ => {}
        }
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
    fn cell_at(&self, pos: Position) -> Cell {
        let area = self.left;
        let y = pos.y.clamp(area.top(), area.bottom().saturating_sub(1));
        let x = pos.x.clamp(area.left(), area.right().saturating_sub(1));
        (
            self.scroll + usize::from(y - area.y),
            usize::from(x - area.x),
        )
    }

    fn click_transcript(&mut self, row: usize) {
        self.jumped = None;
        if let Some(block) = self.rows.get(row).and_then(|r| r.block) {
            self.toggle(block);
        }
    }

    fn click_tree(&mut self, pos: Position) {
        let row = self.tree_scroll + usize::from(pos.y - self.tree.y);
        let Some(node) = self.tree_rows.get(row).map(|r| r.node) else {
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
    }

    /// Expand `block`, or crop it again.
    pub fn toggle(&mut self, block: Block) {
        if !self.expanded.remove(&block) {
            self.expanded.insert(block);
        }
        self.pending = Some(Pending::Reveal(block));
    }

    /// Expand every block, or crop them all when some are expanded.
    pub fn toggle_all(&mut self) {
        if self.expanded.is_empty() {
            self.expanded = blocks(&self.session).collect();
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

    /// The text of the selection, a line per row.
    pub fn selected_text(&self) -> String {
        let Some((from, to)) = self.selected() else {
            return String::new();
        };
        let rows = self.rows.iter().enumerate().take(to.0 + 1).skip(from.0);
        let lines: Vec<String> = rows
            .map(|(i, row)| {
                let start = if i == from.0 { from.1 } else { 0 };
                let stop = if i == to.0 { to.1 + 1 } else { usize::MAX };
                slice_cols(&row.text(), start, stop).trim_end().to_owned()
            })
            .collect();
        lines.join("\n")
    }

    /// Start a made-up answer to the prompt typed.
    fn submit(&mut self) {
        if self.input.trim().is_empty() || self.script.is_some() {
            return;
        }
        self.session.push(Turn {
            prompt: std::mem::take(&mut self.input),
            steps: Vec::new(),
        });
        self.script = Some(Script {
            steps: demo::reply().into(),
            running: None,
            next: Instant::now() + STEP_DELAY,
            started: Instant::now(),
        });
        self.follow = true;
    }

    /// Stop the made-up answer, dropping the step that runs.
    fn cancel(&mut self) {
        let Some(script) = self.script.take() else {
            return;
        };
        if script.running.is_some()
            && let Some(turn) = self.session.last_mut()
        {
            turn.steps.pop();
        }
    }

    /// Play the made-up answer up to `now`.
    pub fn tick(&mut self, now: Instant) {
        let (Some(script), Some(turn)) = (&mut self.script, self.session.last_mut()) else {
            return;
        };
        if now < script.next {
            return;
        }
        if let Some(done) = script.running.take() {
            if let Some(last) = turn.steps.last_mut() {
                *last = done;
            }
            script.next = now + STEP_DELAY;
        } else if let Some(step) = script.steps.pop_front() {
            match step.running() {
                Some(running) => {
                    turn.steps.push(running);
                    script.running = Some(step);
                    script.next = now + TOOL_DELAY;
                }
                None => {
                    turn.steps.push(step);
                    script.next = now + STEP_DELAY;
                }
            }
        } else {
            self.script = None;
        }
    }
}

/// Copy `text` to the clipboard of the terminal, with OSC 52.
fn copy(text: &str) -> io::Result<()> {
    let mut stdout = io::stdout().lock();
    write!(stdout, "\x1b]52;c;{}\x07", STANDARD.encode(text))?;
    stdout.flush()
}
