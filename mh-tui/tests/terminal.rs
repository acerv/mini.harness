// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the terminal as `mh` leaves it.

mod common;

use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::OwnedFd;
use std::process::Child;
use std::thread;
use std::time::Duration;

use common::{MODEL, mh, mock_env, tempdir, wait_until};
use rustix::fs::{Mode, OFlags, open};
use rustix::io::{ioctl_fionbio, ioctl_fionread};
use rustix::process::{Pid, Signal, kill_process};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{OptionalActions, Winsize, tcgetattr, tcsetattr, tcsetwinsize};
use tempfile::TempDir;

/// `mh` in a terminal played by the test.
struct Terminal {
    /// The side of the terminal, closed with its window.
    window: File,
    /// The side of `mh`, kept open as the shell does.
    tty: OwnedFd,
    /// What `mh` wrote so far.
    shown: Vec<u8>,
    child: Child,
    _home: TempDir,
}

impl Terminal {
    /// Start `mh` and wait for its prompt.
    fn start() -> Self {
        let window =
            openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY | OpenptFlags::CLOEXEC).unwrap();
        grantpt(&window).unwrap();
        unlockpt(&window).unwrap();
        ioctl_fionbio(&window, true).unwrap();
        let name = ptsname(&window, Vec::new()).unwrap();
        let flags = OFlags::RDWR | OFlags::NOCTTY | OFlags::CLOEXEC;
        let tty = open(name, flags, Mode::empty()).unwrap();
        let size = Winsize {
            ws_row: 40,
            ws_col: 120,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        tcsetwinsize(&tty, size).unwrap();

        let home = tempdir();
        let child = mock_env(&mut mh(home.path()), 1)
            .args(["--no-session", "--model", MODEL])
            .current_dir(home.path())
            .stdin(tty.try_clone().unwrap())
            .stdout(tty.try_clone().unwrap())
            .stderr(tty.try_clone().unwrap())
            .spawn()
            .unwrap();
        let mut terminal = Self {
            window: File::from(window),
            tty,
            shown: Vec::new(),
            child,
            _home: home,
        };
        terminal.wait_for("❯");
        terminal
    }

    /// Wait until `mh` writes `text`.
    fn wait_for(&mut self, text: &str) {
        wait_until(text, || {
            // Ends with an error once there is nothing more for now.
            let _ = self.window.read_to_end(&mut self.shown);
            String::from_utf8_lossy(&self.shown).contains(text)
        });
    }

    fn send(&mut self, bytes: &[u8]) {
        self.window.write_all(bytes).unwrap();
    }
}

#[test]
fn late_mouse_moves_do_not_reach_the_shell() {
    let mut terminal = Terminal::start();
    terminal.send(b"\x04");
    terminal.wait_for("\x1b[?1003l");
    // A slow terminal: the moves made meanwhile, then where the cursor is.
    thread::sleep(Duration::from_millis(100));
    terminal.send(b"\x1b[<35;80;20M\x1b[<35;81;20M\x1b[1;1R");
    wait_until("mh to quit", || {
        terminal.child.try_wait().unwrap().is_some()
    });

    // Out of line mode, to count also what has no end of line.
    let mut mode = tcgetattr(&terminal.tty).unwrap();
    mode.make_raw();
    tcsetattr(&terminal.tty, OptionalActions::Now, &mode).unwrap();
    assert_eq!(ioctl_fionread(&terminal.tty).unwrap(), 0);
}

#[test]
fn closing_the_window_ends_mh() {
    let Terminal {
        window,
        tty: _tty,
        mut child,
        ..
    } = Terminal::start();
    drop(window);
    // Sent by the kernel to the programs of a real session.
    kill_process(Pid::from_child(&child), Signal::HUP).unwrap();

    let mut status = None;
    wait_until("mh to quit", || {
        status = child.try_wait().unwrap();
        status.is_some()
    });
    let status = status.unwrap();
    assert_eq!(
        status.code(),
        Some(128 + Signal::HUP.as_raw()),
        "{status:?}"
    );
}
