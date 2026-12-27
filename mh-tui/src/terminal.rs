// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The terminal in full screen, and its events.

use std::io::{self, IsTerminal};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use ratatui::DefaultTerminal;
use ratatui::crossterm::cursor;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event,
};
use ratatui::crossterm::execute;
use ratatui::crossterm::style::Print;
use ratatui::crossterm::terminal::SetTitle;
use tokio::sync::mpsc;

/// Longest wait of the reader for an event before it looks whether to
/// stop.
const EVENT_POLL: Duration = Duration::from_millis(20);

/// Save the terminal title on the stack of the terminal (xterm), to put it
/// back on exit; terminals without the stack ignore it.
const PUSH_TITLE: &str = "\x1b[22;0t";
const POP_TITLE: &str = "\x1b[23;0t";

/// The terminal in full screen, with the mouse and bracketed paste, given
/// back as it was when dropped, its title included.
pub struct Screen {
    pub terminal: DefaultTerminal,
    /// The title set last.
    title: String,
}

impl Screen {
    pub fn new() -> io::Result<Self> {
        let terminal = ratatui::try_init()?;
        // Built first, so that its drop gives the terminal back if what
        // follows fails.
        let screen = Self {
            terminal,
            title: String::new(),
        };
        execute!(
            io::stdout(),
            EnableMouseCapture,
            EnableBracketedPaste,
            Print(PUSH_TITLE)
        )?;
        Ok(screen)
    }

    /// Show `title` in the title bar, when it changed.
    pub fn set_title(&mut self, title: String) -> io::Result<()> {
        if title != self.title {
            execute!(io::stdout(), SetTitle(&title))?;
            self.title = title;
        }
        Ok(())
    }

    /// Ring the bell, and tell `reason` in a desktop notification on the
    /// terminals that take OSC 777.
    pub fn ring(&self, reason: &str) -> io::Result<()> {
        let notify = format!("\x1b]777;notify;mh;{reason}\x07");
        execute!(io::stdout(), Print('\x07'), Print(notify))
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // Nothing to do about a terminal that does not answer.
        let _ = execute!(
            io::stdout(),
            DisableBracketedPaste,
            DisableMouseCapture,
            Print(POP_TITLE)
        );
        // The mouse moves on their way would go to the shell: the answer
        // of the terminal comes after them, and waiting for it reads them.
        wait_reader(&thread::spawn(|| {
            let _ = cursor::position();
        }));
        let _ = ratatui::try_restore();
    }
}

/// Wait for `reader` to end, unless the terminal is gone: crossterm then
/// never stops reading it, and the thread is left to end with the process.
fn wait_reader(reader: &JoinHandle<()>) {
    while !reader.is_finished() && io::stdout().is_terminal() {
        thread::sleep(Duration::from_millis(1));
    }
}

/// The events of the terminal, read on a thread of their own so that the
/// prompt runs meanwhile.
pub struct Events {
    rx: mpsc::UnboundedReceiver<io::Result<Event>>,
    stop: Arc<AtomicBool>,
    reader: JoinHandle<()>,
}

impl Events {
    pub fn spawn() -> Self {
        let (tx, rx) = mpsc::unbounded_channel();
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let reader = thread::spawn(move || {
            while !stopped.load(Ordering::Relaxed) {
                let event = match event::poll(EVENT_POLL) {
                    Ok(false) => continue,
                    Ok(true) => event::read(),
                    Err(err) => Err(err),
                };
                let failed = event.is_err();
                if tx.send(event).is_err() || failed {
                    break;
                }
            }
        });
        Self { rx, stop, reader }
    }

    /// The next event, or `None` once the terminal is gone.
    pub async fn next(&mut self) -> Option<io::Result<Event>> {
        self.rx.recv().await
    }

    /// An event already waiting.
    pub fn try_next(&mut self) -> Option<io::Result<Event>> {
        self.rx.try_recv().ok()
    }
}

impl Drop for Events {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        wait_reader(&self.reader);
    }
}
