// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The terminal in full screen, and its events.

use std::io;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use ratatui::DefaultTerminal;
use ratatui::crossterm::event::{
    self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture,
    Event,
};
use ratatui::crossterm::execute;
use tokio::sync::mpsc;

/// Longest wait of the reader for an event before it looks whether to
/// stop.
const EVENT_POLL: Duration = Duration::from_millis(20);

/// The terminal in full screen, with the mouse and bracketed paste, given
/// back as it was when dropped.
pub struct Screen(pub DefaultTerminal);

impl Screen {
    pub fn new() -> io::Result<Self> {
        let terminal = ratatui::try_init()?;
        // Built first, so that its drop gives the terminal back if what
        // follows fails.
        let screen = Self(terminal);
        execute!(io::stdout(), EnableMouseCapture, EnableBracketedPaste)?;
        Ok(screen)
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // Nothing to do about a terminal that does not answer.
        let _ = execute!(io::stdout(), DisableBracketedPaste, DisableMouseCapture);
        ratatui::restore();
    }
}

/// The events of the terminal, read on a thread of their own so that the
/// prompt runs meanwhile.
pub struct Events {
    rx: mpsc::UnboundedReceiver<io::Result<Event>>,
    stop: Arc<AtomicBool>,
    reader: Option<thread::JoinHandle<()>>,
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
        Self {
            rx,
            stop,
            reader: Some(reader),
        }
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
        if let Some(reader) = self.reader.take() {
            let _ = reader.join();
        }
    }
}
