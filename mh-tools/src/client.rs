// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The client of a worker: starts it and hands it the tool calls.

use std::collections::HashMap;
use std::ffi::OsString;
use std::fs::File;
use std::io::{self, BufReader, Read, Seek, Write};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, ExitStatus, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, channel, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use genai::chat::{ToolCall, ToolResponse};
use tokio::sync::mpsc;

use crate::bash::kill_group;
use crate::protocol::{Request, Response, frame, read_line};
use crate::{ToolDetails, ToolError, error_json, lock};

/// Time a worker has to say it is ready.
const START_TIMEOUT: Duration = Duration::from_secs(30);

/// Time a worker has to exit once its input ends, before it is killed.
const STOP_TIMEOUT: Duration = Duration::from_secs(2);

/// Answers waiting for a call to take them: live output is dropped when
/// there are more.
const MAX_QUEUED: usize = 64;

/// How much of what a worker that failed to start printed is shown.
const MAX_STDERR_BYTES: u64 = 4096;

/// How to start a worker.
#[derive(Debug, Clone)]
pub struct WorkerConfig {
    /// The program and its arguments. It must end up in [`run_worker`] on
    /// its standard input and output.
    ///
    /// [`run_worker`]: crate::run_worker
    pub command: Vec<OsString>,
    /// Its whole environment.
    pub env: Vec<(OsString, OsString)>,
}

/// Runs tool calls in a worker, started again at the next call when it
/// dies.
#[derive(Debug)]
pub struct WorkerClient {
    config: Arc<WorkerConfig>,
    worker: Mutex<Option<Worker>>,
    /// Held while a worker starts, so that only one does.
    starting: tokio::sync::Mutex<()>,
    next_id: AtomicU64,
}

/// A worker process, ended when dropped.
#[derive(Debug)]
struct Worker {
    child: Child,
    link: SharedLink,
}

/// The way to a worker, `None` once it is dead: taking the link ends its
/// input and the calls waiting for it.
type SharedLink = Arc<Mutex<Option<Link>>>;

#[derive(Debug)]
struct Link {
    /// Lines to write.
    requests: Sender<Vec<u8>>,
    /// The calls waiting for a result, by id.
    calls: HashMap<u64, mpsc::Sender<Response>>,
}

/// Cancels a call when dropped, unless it got its result.
struct CancelGuard {
    id: u64,
    link: SharedLink,
}

impl Drop for CancelGuard {
    fn drop(&mut self) {
        if let Some(link) = lock(&self.link).as_mut()
            && link.calls.remove(&self.id).is_some()
            && let Ok(line) = frame(&Request::Cancel { id: self.id })
        {
            let _ = link.requests.send(line);
        }
    }
}

impl WorkerClient {
    /// Start a worker, and wait until it is ready.
    pub fn start(config: WorkerConfig) -> Result<Self, ToolError> {
        Ok(Self {
            worker: Mutex::new(Some(Worker::start(&config)?)),
            config: Arc::new(config),
            starting: tokio::sync::Mutex::default(),
            next_id: AtomicU64::new(1),
        })
    }

    /// Like [`Executor::execute`](crate::Executor::execute), in the worker.
    pub async fn execute(
        &self,
        call: &ToolCall,
        on_output: impl FnMut(&str),
    ) -> (ToolResponse, Option<ToolDetails>) {
        let (content, details) = self
            .run(call, on_output)
            .await
            .unwrap_or_else(|err| (error_json(err), None));
        (ToolResponse::from_tool_call(call, content), details)
    }

    async fn run(
        &self,
        call: &ToolCall,
        mut on_output: impl FnMut(&str),
    ) -> Result<(String, Option<ToolDetails>), ToolError> {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let line = frame(&Request::Call {
            id,
            name: call.fn_name.clone(),
            args: call.fn_arguments.clone(),
        })
        .map_err(|err| ToolError::new(err.to_string()))?;

        let gone = || ToolError::new("the tools worker exited unexpectedly");
        let (_cancel, mut answers) = match self.send(id, &line) {
            Some(sent) => sent,
            None => {
                self.restart().await?;
                self.send(id, &line).ok_or_else(gone)?
            }
        };
        while let Some(answer) = answers.recv().await {
            match answer {
                Response::Output { chunk, .. } => on_output(&chunk),
                Response::Result {
                    content, details, ..
                } => return Ok((content, details)),
                Response::Ready => {}
            }
        }
        Err(gone())
    }

    /// Send the call `id`, unless the worker is dead.
    fn send(&self, id: u64, line: &[u8]) -> Option<(CancelGuard, mpsc::Receiver<Response>)> {
        let shared = lock(&self.worker).as_ref()?.link.clone();
        // Held until the call is listed, so that its answers find it.
        let mut guard = lock(&shared);
        let link = guard.as_mut()?;
        if link.requests.send(line.to_vec()).is_err() {
            guard.take();
            return None;
        }
        let (tx, rx) = mpsc::channel(MAX_QUEUED);
        link.calls.insert(id, tx);
        drop(guard);
        Some((CancelGuard { id, link: shared }, rx))
    }

    /// Replace the worker, unless another call just did.
    async fn restart(&self) -> Result<(), ToolError> {
        let _one = self.starting.lock().await;
        let dead = {
            let mut worker = lock(&self.worker);
            if worker.as_ref().is_some_and(|w| lock(&w.link).is_some()) {
                return Ok(());
            }
            worker.take()
        };
        let config = self.config.clone();
        let start = tokio::task::spawn_blocking(move || {
            drop(dead);
            Worker::start(&config)
        });
        let worker = start
            .await
            .map_err(|err| ToolError::new(err.to_string()))??;
        *lock(&self.worker) = Some(worker);
        Ok(())
    }
}

impl Worker {
    fn start(config: &WorkerConfig) -> Result<Self, ToolError> {
        let [program, args @ ..] = &config.command[..] else {
            return Err(ToolError::new("no command to start the tools worker"));
        };
        let program_name = program.to_string_lossy();
        let failed = |err| ToolError::io(&program_name, err);
        // Not a pipe: nobody reads it while the worker runs.
        let mut stderr = tempfile::tempfile().map_err(failed)?;
        let mut child = Command::new(program)
            .args(args)
            .env_clear()
            .envs(config.env.iter().map(|(name, value)| (name, value)))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(stderr.try_clone().map_err(failed)?)
            // Ctrl-C is for `mh`, which then ends the worker.
            .process_group(0)
            .spawn()
            .map_err(failed)?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let stdout = child.stdout.take().expect("stdout is piped");

        let (requests, queue) = channel();
        let link = Arc::new(Mutex::new(Some(Link {
            requests,
            calls: HashMap::new(),
        })));
        let mut worker = Self {
            child,
            link: link.clone(),
        };
        // The threads end with the pipes, closed at the latest when the
        // worker is dropped.
        let reader_link = link.clone();
        let (ready_tx, ready) = sync_channel(1);
        thread::spawn(move || read_answers(stdout, &reader_link, &ready_tx));
        thread::spawn(move || write_requests(stdin, &queue, &link));

        let reason = match ready.recv_timeout(START_TIMEOUT) {
            Ok(()) => return Ok(worker),
            Err(RecvTimeoutError::Timeout) => {
                format!("no tools worker after {} seconds", START_TIMEOUT.as_secs())
            }
            Err(RecvTimeoutError::Disconnected) => {
                let status = worker.end().map_err(failed)?;
                // What it printed tells more than its status.
                match last_bytes(&mut stderr) {
                    Ok(printed) if !printed.is_empty() => return Err(ToolError::new(printed)),
                    _ => format!("ended before the tools worker was ready ({status})"),
                }
            }
        };
        Err(ToolError::new(format!("{program_name}: {reason}")))
    }

    /// Close the input of the worker and wait for it to exit, killing it
    /// when it takes too long.
    fn end(&mut self) -> io::Result<ExitStatus> {
        lock(&self.link).take();
        let deadline = Instant::now() + STOP_TIMEOUT;
        while Instant::now() < deadline {
            if let Some(status) = self.child.try_wait()? {
                return Ok(status);
            }
            thread::sleep(Duration::from_millis(5));
        }
        kill_group(Some(self.child.id()));
        self.child.wait()
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.end();
    }
}

/// Hand each answer of the worker to its call until its output ends, as
/// the worker is then dead. Tells `ready` when it is.
fn read_answers(stdout: impl Read, link: &SharedLink, ready: &SyncSender<()>) {
    let mut stdout = BufReader::new(stdout);
    let mut line = Vec::new();
    while let Ok(1..) = read_line(&mut stdout, &mut line) {
        // Something else may print there before the worker starts.
        let Ok(answer) = serde_json::from_slice(&line) else {
            continue;
        };
        let mut link = lock(link);
        let Some(link) = link.as_mut() else { break };
        match answer {
            Response::Ready => {
                let _ = ready.try_send(());
            }
            Response::Output { id, .. } => {
                // The last place is for the result.
                if let Some(call) = link.calls.get(&id)
                    && call.capacity() > 1
                {
                    let _ = call.try_send(answer);
                }
            }
            Response::Result { id, .. } => {
                if let Some(call) = link.calls.remove(&id) {
                    let _ = call.try_send(answer);
                }
            }
        }
    }
    lock(link).take();
}

/// Write each line of `queue` until the link is taken, or a write fails as
/// the worker is dead.
fn write_requests(mut stdin: impl Write, queue: &Receiver<Vec<u8>>, link: &SharedLink) {
    for line in queue {
        if stdin.write_all(&line).is_err() {
            lock(link).take();
            break;
        }
    }
}

/// The end of the text in `file`.
fn last_bytes(file: &mut File) -> io::Result<String> {
    let start = file.metadata()?.len().saturating_sub(MAX_STDERR_BYTES);
    file.seek(io::SeekFrom::Start(start))?;
    let mut bytes = Vec::new();
    file.take(MAX_STDERR_BYTES).read_to_end(&mut bytes)?;
    Ok(String::from_utf8_lossy(&bytes).trim().to_owned())
}
