// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! The worker: runs tools for an `mh` in another process.

use std::collections::HashMap;
use std::io;

use serde_json::Value;
use tokio::io::{AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};
use tokio::sync::mpsc;
use tokio::task::{AbortHandle, JoinSet};

use crate::protocol::{Request, Response, frame, read_line_async};
use crate::{ToolContext, ToolDetails, dispatch_raw, error_json};

/// Answers waiting to be written: live output is dropped when there are
/// more, so a command writing faster than `mh` reads does not fill the
/// memory.
const MAX_QUEUED: usize = 256;

/// Run the tool calls `reader` asks for as `ctx` says, several at the same
/// time, and write what they answer to `writer`. Ends with the input, once
/// the calls still running are stopped, and with them the commands running
/// in the background, unless `ctx` has clones.
pub async fn run_worker(
    reader: impl AsyncRead + Unpin,
    writer: impl AsyncWrite + Unpin + Send + 'static,
    ctx: ToolContext,
) -> io::Result<()> {
    let (answers, queue) = mpsc::channel(MAX_QUEUED);
    let writer = tokio::spawn(write_answers(writer, queue));
    let _ = answers.send(frame(&Response::Ready)?).await;

    let mut tasks = JoinSet::new();
    let mut running: HashMap<u64, AbortHandle> = HashMap::new();
    let mut reader = BufReader::new(reader);
    let mut line = Vec::new();
    let res = loop {
        match read_line_async(&mut reader, &mut line).await {
            Ok(0) => break Ok(()),
            Ok(_) => {}
            Err(err) => break Err(err),
        }
        while tasks.try_join_next().is_some() {}
        running.retain(|_, task| !task.is_finished());
        match serde_json::from_slice(&line) {
            Ok(Request::Call { id, name, args }) => {
                let call = answer(id, name, args, ctx.clone(), answers.clone());
                running.insert(id, tasks.spawn(call));
            }
            Ok(Request::Cancel { id }) => {
                // Dropping a call kills its command.
                if let Some(task) = running.remove(&id) {
                    task.abort();
                }
            }
            // `mh` writes every line: one that is no request has no call
            // waiting for an answer.
            Err(_) => {}
        }
    };

    tasks.shutdown().await;
    drop(answers);
    let _ = writer.await;
    res
}

/// Run the tool `name` for the call `id` and queue what it answers.
async fn answer(
    id: u64,
    name: String,
    args: Value,
    ctx: ToolContext,
    answers: mpsc::Sender<Vec<u8>>,
) {
    let on_output = |chunk: &str| {
        let chunk = chunk.to_owned();
        if let Ok(line) = frame(&Response::Output { id, chunk }) {
            let _ = answers.try_send(line);
        }
    };
    let (content, details) = dispatch_raw(&name, &args, &ctx, on_output).await;
    let result = |content: String, details: Option<ToolDetails>| {
        frame(&Response::Result {
            id,
            content,
            details,
        })
    };
    let line = result(content, details).or_else(|err| result(error_json(err), None));
    if let Ok(line) = line {
        let _ = answers.send(line).await;
    }
}

/// Write each line of `queue`, until there is none to wait for or nobody
/// reads them.
async fn write_answers(mut writer: impl AsyncWrite + Unpin, mut queue: mpsc::Receiver<Vec<u8>>) {
    while let Some(line) = queue.recv().await {
        let written = async {
            writer.write_all(&line).await?;
            writer.flush().await
        };
        if written.await.is_err() {
            break;
        }
    }
}
