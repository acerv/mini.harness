// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Running `mh` against a mock model server.

#![allow(dead_code)]

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::Path;
use std::process::{Command, Output};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tempfile::TempDir;

/// How long to wait for anything before failing the test.
const TIMEOUT: Duration = Duration::from_secs(10);

pub fn tempdir() -> TempDir {
    tempfile::tempdir().unwrap()
}

/// `mh` with `home` as `$HOME`, away from the settings of the user.
pub fn mh(home: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_mh"));
    cmd.env("HOME", home)
        .env_remove("MH_CONFIG")
        .env_remove("MH_MODEL");
    cmd
}

pub fn stdout(out: &Output) -> String {
    String::from_utf8_lossy(&out.stdout).into_owned()
}

pub fn stderr(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// The next connection to `listener`, failing instead of hanging when none
/// comes, as when `mh` could not start; reads from it time out too.
pub fn accept(listener: &TcpListener) -> TcpStream {
    listener.set_nonblocking(true).unwrap();
    let mut stream = None;
    wait_until("a connection", || {
        stream = listener.accept().ok().map(|(stream, _)| stream);
        stream.is_some()
    });
    let stream = stream.unwrap();
    stream.set_nonblocking(false).unwrap();
    stream.set_read_timeout(Some(TIMEOUT)).unwrap();
    stream
}

/// The JSON body of the request a mock server got.
pub fn read_request(stream: &TcpStream) -> Value {
    let mut reader = BufReader::new(stream);
    let mut length = 0usize;
    loop {
        let mut line = String::new();
        reader.read_line(&mut line).unwrap();
        let line = line.trim_end();
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':')
            && name.eq_ignore_ascii_case("content-length")
        {
            length = value.trim().parse().unwrap();
        }
    }
    let mut body = vec![0u8; length];
    reader.read_exact(&mut body).unwrap();
    serde_json::from_slice(&body).unwrap()
}

/// Answer a request with `chunks` as an OpenAI stream.
pub fn write_sse(mut stream: TcpStream, chunks: &[Value]) {
    let head = "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n";
    stream.write_all(head.as_bytes()).unwrap();
    for chunk in chunks {
        stream
            .write_all(format!("data: {chunk}\n\n").as_bytes())
            .unwrap();
    }
    stream.write_all(b"data: [DONE]\n\n").unwrap();
    stream.flush().unwrap();
}

/// A chunk of an OpenAI stream carrying `delta`.
pub fn delta(delta: Value, finish_reason: Option<&str>) -> Value {
    json!({
        "id": "chatcmpl-test",
        "object": "chat.completion.chunk",
        "created": 0,
        "model": "test-model",
        "choices": [{ "index": 0, "delta": delta, "finish_reason": finish_reason }]
    })
}

/// The model `mh` asks in tests, at the server [`mock_env`] names.
pub const MODEL: &str = "genai_1::test-model";

/// `cmd` asking the mock server at `port` for [`MODEL`].
pub fn mock_env(cmd: &mut Command, port: u16) -> &mut Command {
    cmd.env("GENAI_1_ENDPOINT", format!("http://127.0.0.1:{port}/v1/"))
        .env("GENAI_1_API_KEY", "test-key")
}

/// The last message of `role` in `request`.
fn last(request: &Value, role: &str) -> String {
    request["messages"]
        .as_array()
        .unwrap()
        .iter()
        .rev()
        .find(|m| m["role"] == role)
        .map(|m| m["content"].as_str().unwrap_or_default().to_owned())
        .unwrap_or_default()
}

/// The last user message of `request`.
pub fn last_user(request: &Value) -> String {
    last(request, "user")
}

/// The result of the last tool call `request` sends back.
pub fn last_tool_result(request: &Value) -> String {
    last(request, "tool")
}

/// The names of the tools `request` offers.
pub fn tool_names(request: &Value) -> Vec<String> {
    request["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|tool| tool["function"]["name"].as_str().unwrap().to_owned())
        .collect()
}

/// The streamed answer `text`.
pub fn text(text: &str) -> Vec<Value> {
    let usage = json!({ "prompt_tokens": 12, "completion_tokens": 3, "total_tokens": 15 });
    let mut chunks = vec![
        delta(json!({ "content": text }), None),
        delta(json!({}), Some("stop")),
    ];
    for chunk in &mut chunks {
        chunk["usage"] = usage.clone();
    }
    chunks
}

/// The streamed call of the tool `name` with `args`.
pub fn tool_call(name: &str, args: Value) -> Vec<Value> {
    let call = json!({
        "index": 0,
        "id": "call_1",
        "type": "function",
        "function": { "name": name, "arguments": args.to_string() }
    });
    vec![
        delta(json!({ "tool_calls": [call] }), None),
        delta(json!({}), Some("tool_calls")),
    ]
}

/// Start a server that answers a request with each of `answers`. It
/// returns the requests it got.
pub fn start_mock(answers: Vec<Vec<Value>>) -> (u16, JoinHandle<Vec<Value>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let handle = thread::spawn(move || {
        let mut requests = Vec::new();
        for answer in &answers {
            let stream = accept(&listener);
            requests.push(read_request(&stream));
            write_sse(stream, answer);
        }
        requests
    });
    (port, handle)
}

/// Wait until `done`, which tells `what` happened.
pub fn wait_until(what: &str, mut done: impl FnMut() -> bool) {
    let deadline = Instant::now() + TIMEOUT;
    while !done() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(20));
    }
}
