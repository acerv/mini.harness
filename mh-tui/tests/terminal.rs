// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the terminal as `mh` leaves it.

mod common;

use std::fs::File;
use std::io::{Read, Write};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use common::{MODEL, mh, mock_env, tempdir, wait_until};
use rustix::fs::{Mode, OFlags, open};
use rustix::io::ioctl_fionread;
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{OptionalActions, Winsize, tcgetattr, tcsetattr, tcsetwinsize};

#[test]
fn late_mouse_moves_do_not_reach_the_shell() {
    let master = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
    grantpt(&master).unwrap();
    unlockpt(&master).unwrap();
    let name = ptsname(&master, Vec::new()).unwrap();
    // Kept open as the shell does, to see what is left in it.
    let tty = open(name, OFlags::RDWR | OFlags::NOCTTY, Mode::empty()).unwrap();
    let size = Winsize {
        ws_row: 40,
        ws_col: 120,
        ws_xpixel: 0,
        ws_ypixel: 0,
    };
    tcsetwinsize(&tty, size).unwrap();

    let home = tempdir();
    let mut child = mock_env(&mut mh(home.path()), 1)
        .args(["--no-session", "--model", MODEL])
        .current_dir(home.path())
        .stdin(tty.try_clone().unwrap())
        .stdout(tty.try_clone().unwrap())
        .stderr(tty.try_clone().unwrap())
        .spawn()
        .unwrap();

    let mut terminal = File::from(master);
    let shown = Arc::new(Mutex::new(Vec::new()));
    let (mut output, all) = (terminal.try_clone().unwrap(), shown.clone());
    thread::spawn(move || {
        let mut buf = [0; 4096];
        while let Ok(n) = output.read(&mut buf) {
            all.lock().unwrap().extend_from_slice(&buf[..n]);
        }
    });
    let shows = |code: &str| String::from_utf8_lossy(&shown.lock().unwrap()).contains(code);

    wait_until("the prompt", || shows("❯"));
    terminal.write_all(b"\x04").unwrap();
    wait_until("the mouse to be off", || shows("\x1b[?1003l"));
    // A slow terminal: the moves made meanwhile, then where the cursor is.
    thread::sleep(Duration::from_millis(100));
    terminal
        .write_all(b"\x1b[<35;80;20M\x1b[<35;81;20M\x1b[1;1R")
        .unwrap();
    wait_until("mh to quit", || child.try_wait().unwrap().is_some());

    // Out of line mode, to count also what has no end of line.
    let mut mode = tcgetattr(&tty).unwrap();
    mode.make_raw();
    tcsetattr(&tty, OptionalActions::Now, &mode).unwrap();
    assert_eq!(ioctl_fionread(&tty).unwrap(), 0);
}
