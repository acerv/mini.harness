// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The commands running in the background.

use std::fs::File;
use std::io::{self, ErrorKind, Seek, Write};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use rustix::process::{Pid, Signal, kill_process_group, test_kill_process_group};
use tokio::io::AsyncReadExt;
use tokio::net::unix::pipe::Receiver;
use tokio::process::Child;

use super::MAX_BASH_LOG_BYTES;
use super::output::{Filter, Tail};
use crate::lock;

/// How often to check whether a detached process group has exited after
/// its shell and output pipe are both gone.
const GROUP_POLL: Duration = Duration::from_millis(100);

/// Commands started in the background, by the pid of their process
/// group; the groups still running are killed once the last clone is
/// dropped.
#[derive(Clone, Debug, Default)]
pub struct Jobs(Arc<JobList>);

#[derive(Debug, Default)]
struct JobList {
    pids: Mutex<Vec<u32>>,
}

impl Drop for JobList {
    fn drop(&mut self) {
        lock(&self.pids)
            .drain(..)
            .for_each(|pid| kill_group(Some(pid)));
    }
}

impl Jobs {
    /// The process groups of the commands still running, which are also
    /// their sessions.
    pub fn pids(&self) -> Vec<u32> {
        lock(&self.0.pids).clone()
    }

    /// Follow a command just started: its cleaned output goes to `file`
    /// until it ends.
    pub(super) fn watch(&self, pid: u32, child: Child, pipe: Receiver, file: File) {
        lock(&self.0.pids).push(pid);
        tokio::spawn(log_job(child, pipe, file, Arc::downgrade(&self.0)));
    }
}

/// Write the cleaned output of a background command to `file` until it
/// ends, and keep its pid listed while its process group is alive.
async fn log_job(mut child: Child, mut pipe: Receiver, file: File, jobs: Weak<JobList>) {
    let pid = child.id();
    let mut logger = Logger::new(file);
    let mut chunk = [0u8; 8192];
    let mut pipe_open = true;
    let mut exited = false;
    let mut tracked = pid.is_some();

    while pipe_open || !exited {
        tokio::select! {
            read = pipe.read(&mut chunk), if pipe_open => match read {
                Ok(n @ 1..) => logger.write(&chunk[..n]),
                _ => pipe_open = false,
            },
            _ = child.wait(), if !exited => {
                exited = true;
                // Drain output already buffered before checking if the group ended.
                if pipe_open && logger.drain_ready(&mut pipe, &mut chunk) {
                    pipe_open = false;
                }
                if let Some(p) = pid && !group_alive(p) {
                    remove_pid(&jobs, p);
                    tracked = false;
                }
            }
            _ = tokio::time::sleep(GROUP_POLL), if exited && tracked => {
                if let Some(p) = pid && !group_alive(p) {
                    remove_pid(&jobs, p);
                    tracked = false;
                }
            }
        }
    }

    if let Some(p) = pid
        && tracked
    {
        while jobs.upgrade().is_some() && group_alive(p) {
            tokio::time::sleep(GROUP_POLL).await;
        }
        remove_pid(&jobs, p);
    }
}

struct Logger {
    file: File,
    filter: Filter,
    text: Tail,
    written: u64,
    failed: bool,
}

impl Logger {
    fn new(file: File) -> Self {
        Self {
            file,
            filter: Filter::default(),
            text: Tail::default(),
            written: 0,
            failed: false,
        }
    }

    fn write(&mut self, data: &[u8]) {
        self.filter.clean(data, &mut self.text);
        if !self.failed {
            self.failed = append(&mut self.file, &mut self.written, &self.text.buf).is_err();
        }
        self.text.buf.clear();
    }

    /// Read any bytes already buffered in `pipe`; returns true on EOF or error.
    fn drain_ready(&mut self, pipe: &mut Receiver, chunk: &mut [u8]) -> bool {
        loop {
            match pipe.try_read(chunk) {
                Ok(0) => return true,
                Ok(n) => self.write(&chunk[..n]),
                Err(e) if e.kind() == ErrorKind::WouldBlock => return false,
                Err(_) => return true,
            }
        }
    }
}

fn remove_pid(jobs: &Weak<JobList>, pid: u32) {
    if let Some(jobs) = jobs.upgrade() {
        let mut pids = lock(&jobs.pids);
        if let Some(i) = pids.iter().position(|&p| p == pid) {
            pids.swap_remove(i);
        }
    }
}

fn group_alive(pid: u32) -> bool {
    let Some(pid) = i32::try_from(pid).ok().and_then(Pid::from_raw) else {
        return false;
    };
    !matches!(test_kill_process_group(pid), Err(rustix::io::Errno::SRCH))
}

/// Append `data` to `file`, which holds `written` bytes, starting it again
/// when it would grow past [`MAX_BASH_LOG_BYTES`].
fn append(file: &mut File, written: &mut u64, data: &[u8]) -> io::Result<()> {
    const RESTARTED: &[u8] = b"[earlier output dropped]\n";
    if *written + data.len() as u64 > MAX_BASH_LOG_BYTES {
        file.set_len(0)?;
        file.rewind()?;
        file.write_all(RESTARTED)?;
        *written = RESTARTED.len() as u64;
    }
    // A single chunk is far below the limit.
    file.write_all(data)?;
    *written += data.len() as u64;
    Ok(())
}

/// Kills the command's process group if a pid was recorded.
pub(crate) fn kill_group(pid: Option<u32>) {
    let pid = pid
        .and_then(|p| i32::try_from(p).ok())
        .and_then(Pid::from_raw);
    if let Some(pid) = pid {
        let _ = kill_process_group(pid, Signal::KILL);
    }
}

/// Kills the process group of a command when dropped, unless disarmed.
pub(super) struct GroupGuard(pub(super) Option<u32>);

impl GroupGuard {
    /// Leave the group running.
    pub(super) fn disarm(mut self) {
        self.0 = None;
    }
}

impl Drop for GroupGuard {
    fn drop(&mut self) {
        kill_group(self.0);
    }
}
