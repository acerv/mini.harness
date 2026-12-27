// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The commands running in the background.

use std::fs::File;
use std::io::{self, Seek, Write};
use std::sync::{Arc, Mutex, Weak};

use rustix::process::{Pid, Signal, kill_process_group};
use tokio::io::AsyncReadExt;
use tokio::net::unix::pipe::Receiver;
use tokio::process::Child;

use super::MAX_BASH_LOG_BYTES;
use super::output::{Filter, Tail};
use crate::lock;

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
        if let Ok(pids) = self.pids.get_mut() {
            pids.drain(..).for_each(|pid| kill_group(Some(pid)));
        }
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
/// ends, then take it off `jobs`.
async fn log_job(mut child: Child, mut pipe: Receiver, mut file: File, jobs: Weak<JobList>) {
    let pid = child.id();
    let log = async {
        let mut filter = Filter::default();
        let mut text = Tail::default();
        let mut chunk = [0u8; 8192];
        let mut written = 0;
        let mut failed = false;
        while let Ok(n @ 1..) = pipe.read(&mut chunk).await {
            filter.clean(&chunk[..n], &mut text);
            if !failed {
                failed = append(&mut file, &mut written, &text.buf).is_err();
            }
            text.buf.clear();
        }
    };
    let _ = tokio::join!(log, child.wait());
    if let Some(jobs) = jobs.upgrade() {
        let mut pids = lock(&jobs.pids);
        if let Some(i) = pids.iter().position(|&p| Some(p) == pid) {
            pids.swap_remove(i);
        }
    }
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
