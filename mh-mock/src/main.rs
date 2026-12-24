// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! `mh-mock`: try the layout of the `mh` UI on a made-up session.

use std::io;
use std::time::{Duration, Instant};

use mh_mock::app::App;
use mh_mock::demo;
use ratatui::crossterm::event::{self, DisableMouseCapture, EnableMouseCapture};
use ratatui::crossterm::execute;

/// Longest wait for an event between two draws, for the spinner.
const FRAME: Duration = Duration::from_millis(50);

/// The terminal in full screen with the mouse, given back when dropped.
struct Screen(ratatui::DefaultTerminal);

impl Screen {
    fn new() -> io::Result<Self> {
        let terminal = ratatui::init();
        execute!(io::stdout(), EnableMouseCapture)?;
        Ok(Self(terminal))
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        // Nothing to do about a terminal that does not answer.
        let _ = execute!(io::stdout(), DisableMouseCapture);
        ratatui::restore();
    }
}

fn main() -> io::Result<()> {
    let mut screen = Screen::new()?;
    let mut app = App::new(demo::session());
    while !app.quit() {
        screen.0.draw(|frame| app.draw(frame))?;
        if event::poll(FRAME)? {
            app.handle(event::read()?);
            while event::poll(Duration::ZERO)? {
                app.handle(event::read()?);
            }
        }
        app.tick(Instant::now());
    }
    Ok(())
}
