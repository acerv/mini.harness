// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

mod common;

use std::path::Path;
use std::time::{Duration, Instant};

use common::{call, group_alive};
use mh_tools::{Executor, MAX_FRAME_BYTES, ToolContext, ToolError, WorkerConfig};
use serde_json::{Value, json};

/// A worker answering each tool in its own way. It writes its pid and the
/// cancels it gets to files in `$DIR`.
const MOCK_WORKER: &str = r#"
echo $$ > "$DIR/pid"
echo 'not a message'
printf '{"op":"ready"}\n'
while IFS= read -r line; do
  id=$(printf '%s' "$line" | sed -n 's/.*"id":\([0-9]*\).*/\1/p')
  result() { printf '{"op":"result","id":%s,"content":"%s"}\n' "$id" "$1"; }
  case "$line" in
    *'"op":"cancel"'*) echo "$id" >> "$DIR/cancels" ;;
    *'"name":"stream"'*)
      printf '{"op":"output","id":%s,"chunk":"part1\\n"}\n' "$id"
      printf '{"op":"output","id":%s,"chunk":"part2\\n"}\n' "$id"
      result streamed
      ;;
    *'"name":"slow"'*) (sleep 0.1; result slow) & ;;
    *'"name":"hang"'*) ;;
    *'"name":"crash"'*) exit 1 ;;
    *'"name":"ping"'*) result pong ;;
  esac
done
"#;

fn start(script: &str, dir: &Path) -> Result<Executor, ToolError> {
    Executor::worker(WorkerConfig {
        command: ["bash", "-c", script].map(Into::into).to_vec(),
        env: vec![
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("DIR".into(), dir.into()),
        ],
    })
}

async fn run(exec: &Executor, name: &str, args: Value) -> String {
    let (resp, _) = exec.execute(&call("c", name, args), |_| {}).await;
    resp.content
}

async fn ping(exec: &Executor) -> String {
    run(exec, "ping", json!({})).await
}

fn worker_pid(dir: &Path) -> u32 {
    let pid = std::fs::read_to_string(dir.join("pid")).unwrap();
    pid.trim().parse().unwrap()
}

#[tokio::test]
async fn local_calls_run_in_the_context() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("note.txt"), "alpha\n").unwrap();
    let exec = Executor::Local(ToolContext {
        cwd: dir.path().to_owned(),
        ..ToolContext::default()
    });
    let content = run(&exec, "read", json!({ "path": "note.txt" })).await;
    assert!(content.contains("alpha"), "{content}");
}

#[tokio::test]
async fn worker_streams_and_runs_calls_together() {
    let dir = tempfile::tempdir().unwrap();
    let exec = start(MOCK_WORKER, dir.path()).unwrap();

    let mut chunks = String::new();
    let stream = call("s", "stream", json!({}));
    let (resp, _) = exec.execute(&stream, |c| chunks.push_str(c)).await;
    assert_eq!(chunks, "part1\npart2\n");
    assert_eq!((&*resp.call_id, &*resp.content), ("s", "streamed"));

    let answers = tokio::join!(run(&exec, "slow", json!({})), ping(&exec));
    assert_eq!(answers, ("slow".into(), "pong".into()));
}

#[tokio::test]
async fn only_a_dropped_call_is_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let exec = start(MOCK_WORKER, dir.path()).unwrap();
    let pid = worker_pid(dir.path());
    assert_eq!(ping(&exec).await, "pong");

    let hang = run(&exec, "hang", json!({}));
    let hang = tokio::time::timeout(Duration::from_millis(50), hang);
    assert!(hang.await.is_err());

    // Read after the cancel, by the same worker.
    assert_eq!(ping(&exec).await, "pong");
    let cancels = std::fs::read_to_string(dir.path().join("cancels")).unwrap();
    assert_eq!(cancels, "2\n");
    assert_eq!(worker_pid(dir.path()), pid);
}

#[tokio::test]
async fn dead_worker_fails_its_calls_and_is_started_again() {
    let dir = tempfile::tempdir().unwrap();
    let exec = start(MOCK_WORKER, dir.path()).unwrap();
    let pid = worker_pid(dir.path());

    let (hang, crash) = tokio::join!(
        run(&exec, "hang", json!({})),
        run(&exec, "crash", json!({}))
    );
    assert!(hang.contains("exited unexpectedly"), "{hang}");
    assert!(crash.contains("exited unexpectedly"), "{crash}");

    // Both need a worker: one is started.
    assert_eq!(
        tokio::join!(ping(&exec), ping(&exec)),
        ("pong".into(), "pong".into())
    );
    let new_pid = worker_pid(dir.path());
    assert_ne!(new_pid, pid);
    assert!(!group_alive(pid));

    drop(exec);
    assert!(!group_alive(new_pid));
}

#[tokio::test]
async fn call_to_a_worker_that_stopped_reading_can_be_cancelled() {
    let dir = tempfile::tempdir().unwrap();
    let script = r#"echo $$ > "$DIR/pid"; echo '{"op":"ready"}'; exec sleep 600"#;
    let exec = start(script, dir.path()).unwrap();

    // More than the pipe holds: writing it never ends.
    let big = run(&exec, "write", json!({ "content": "x".repeat(1 << 20) }));
    let big = tokio::time::timeout(Duration::from_millis(50), big);
    assert!(big.await.is_err());

    // It doesn't exit by itself either.
    let pid = worker_pid(dir.path());
    drop(exec);
    assert!(!group_alive(pid));
}

#[tokio::test]
async fn call_the_worker_would_not_read_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let exec = start(MOCK_WORKER, dir.path()).unwrap();
    let pid = worker_pid(dir.path());
    let big = json!({ "content": "x".repeat(MAX_FRAME_BYTES) });
    let content = run(&exec, "write", big).await;
    assert!(content.contains("larger than"), "{content}");
    assert_eq!(ping(&exec).await, "pong");
    assert_eq!(worker_pid(dir.path()), pid);
}

#[tokio::test]
async fn worker_that_does_not_start_tells_why() {
    let dir = tempfile::tempdir().unwrap();
    let started = Instant::now();
    let err = start("echo no namespaces >&2; exit 42", dir.path()).unwrap_err();
    assert!(err.message.contains("42"), "{err}");
    assert!(err.message.ends_with("\nno namespaces"), "{err}");
    assert!(started.elapsed() < Duration::from_secs(5));

    let command = |command: &[&str]| WorkerConfig {
        command: command.iter().map(Into::into).collect(),
        env: Vec::new(),
    };
    let err = Executor::worker(command(&["/no/such/launcher"])).unwrap_err();
    assert!(err.message.contains("/no/such/launcher"), "{err}");
    Executor::worker(command(&[])).unwrap_err();
}

#[tokio::test]
async fn worker_that_cannot_start_again_fails_the_call() {
    let dir = tempfile::tempdir().unwrap();
    let script = format!("[ -e \"$DIR/pid\" ] && exit 42\n{MOCK_WORKER}");
    let exec = start(&script, dir.path()).unwrap();
    run(&exec, "crash", json!({})).await;
    for _ in 0..2 {
        let content = ping(&exec).await;
        assert!(content.contains("42"), "{content}");
    }
}
