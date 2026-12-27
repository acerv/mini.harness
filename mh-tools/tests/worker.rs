// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

mod common;

use std::io;
use std::path::Path;
use std::time::Duration;

use common::{eventually, group_alive};
use mh_tools::{MAX_FRAME_BYTES, Request, Response, ToolContext, ToolDetails, run_worker};
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, DuplexStream, Lines};
use tokio::task::JoinHandle;

/// A worker in this process, and the pipes to talk to it.
struct Worker {
    requests: DuplexStream,
    answers: Lines<BufReader<DuplexStream>>,
    task: JoinHandle<io::Result<()>>,
}

impl Worker {
    /// Start a worker in `cwd`, checking that it says so.
    async fn start(cwd: &Path) -> Self {
        let mut ctx = ToolContext {
            cwd: cwd.to_owned(),
            ..ToolContext::default()
        };
        ctx.bash.background = true;
        let (requests, reader) = tokio::io::duplex(64 * 1024);
        let (writer, answers) = tokio::io::duplex(64 * 1024);
        let mut worker = Self {
            requests,
            answers: BufReader::new(answers).lines(),
            task: tokio::spawn(run_worker(reader, writer, ctx)),
        };
        assert_eq!(worker.answer().await, Response::Ready);
        worker
    }

    async fn send(&mut self, req: &Request) {
        let mut line = serde_json::to_vec(req).unwrap();
        line.push(b'\n');
        self.requests.write_all(&line).await.unwrap();
    }

    async fn call(&mut self, id: u64, name: &str, args: Value) {
        let name = name.to_owned();
        self.send(&Request::Call { id, name, args }).await;
    }

    async fn answer(&mut self) -> Response {
        let line = tokio::time::timeout(Duration::from_secs(5), self.answers.next_line());
        let line = line.await.expect("no answer").unwrap().unwrap();
        serde_json::from_str(&line).unwrap()
    }

    /// The next result, with its call.
    async fn result(&mut self) -> (u64, String, Option<ToolDetails>) {
        loop {
            if let Response::Result {
                id,
                content,
                details,
            } = self.answer().await
            {
                return (id, content, details);
            }
        }
    }
}

/// The pid a command wrote to `file`.
async fn written_pid(file: &Path) -> u32 {
    let read = || std::fs::read_to_string(file).ok()?.trim().parse().ok();
    assert!(eventually(|| read().is_some()).await);
    read().unwrap()
}

#[tokio::test]
async fn runs_calls_together_and_cancels_one() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.txt"), "alpha\n").unwrap();
    std::fs::write(dir.path().join("edit.txt"), "before\n").unwrap();
    let mut worker = Worker::start(dir.path()).await;

    let slow = json!({ "command": "echo $$ > pid; echo started; sleep 30" });
    worker.call(1, "bash", slow).await;
    let started = Response::Output {
        id: 1,
        chunk: "started\n".into(),
    };
    assert_eq!(worker.answer().await, started);

    worker.call(2, "read", json!({ "path": "note.txt" })).await;
    let (id, content, details) = worker.result().await;
    assert_eq!((id, details), (2, None));
    assert!(content.contains("alpha"), "{content}");

    let edits = json!([{ "oldText": "before", "newText": "after" }]);
    let args = json!({ "path": "edit.txt", "edits": edits });
    worker.call(3, "edit", args).await;
    let (id, _, details) = worker.result().await;
    assert_eq!(id, 3);
    assert!(matches!(details, Some(ToolDetails::Edit(_))), "{details:?}");

    let pid = written_pid(&dir.path().join("pid")).await;
    assert!(group_alive(pid));
    worker.send(&Request::Cancel { id: 1 }).await;
    assert!(eventually(|| !group_alive(pid)).await);

    // Nothing answered the call cancelled, and the worker goes on.
    worker.call(4, "read", json!({ "path": "gone" })).await;
    let (id, content, _) = worker.result().await;
    assert_eq!(id, 4);
    assert!(content.contains("error"), "{content}");
}

#[tokio::test]
async fn stops_all_commands_with_the_input() {
    let dir = tempfile::tempdir().unwrap();
    let mut worker = Worker::start(dir.path()).await;
    let args = json!({ "command": "sleep 30", "background": true });
    worker.call(1, "bash", args).await;
    let (_, content, _) = worker.result().await;
    let job: Value = serde_json::from_str(&content).unwrap();
    let job_pid = u32::try_from(job["pid"].as_u64().expect(&content)).unwrap();
    let args = json!({ "command": "echo $$ > pid; sleep 30" });
    worker.call(2, "bash", args).await;
    let call_pid = written_pid(&dir.path().join("pid")).await;
    assert!(group_alive(job_pid) && group_alive(call_pid));

    drop(worker.requests);
    worker.task.await.unwrap().unwrap();
    assert!(eventually(|| !group_alive(job_pid) && !group_alive(call_pid)).await);
    std::fs::remove_file(job["output_file"].as_str().unwrap()).unwrap();
}

#[tokio::test]
async fn drops_live_output_nobody_reads() {
    let dir = tempfile::tempdir().unwrap();
    let mut worker = Worker::start(dir.path()).await;
    // Far more than the answers waiting and the pipe hold.
    let args = json!({ "command": "yes | head -c 10000000; echo end; touch done" });
    worker.call(1, "bash", args).await;
    let done = dir.path().join("done");
    assert!(eventually(|| done.exists()).await);

    let mut read = 0;
    let content = loop {
        match worker.answer().await {
            Response::Output { chunk, .. } => read += chunk.len(),
            Response::Result { content, .. } => break content,
            Response::Ready => panic!("ready twice"),
        }
    };
    assert!(read < 5_000_000, "{read}");
    assert!(content.contains("end\\n"), "{content}");
    let out: Value = serde_json::from_str(&content).unwrap();
    std::fs::remove_file(out["output_file"].as_str().unwrap()).unwrap();
}

#[tokio::test]
async fn ends_at_a_line_too_large() {
    let dir = tempfile::tempdir().unwrap();
    let mut worker = Worker::start(dir.path()).await;
    // It may stop reading before the end.
    let line = vec![b'x'; MAX_FRAME_BYTES + 1];
    let _ = worker.requests.write_all(&line).await;
    let err = worker.task.await.unwrap().unwrap_err();
    assert_eq!(err.kind(), io::ErrorKind::InvalidData);
}
