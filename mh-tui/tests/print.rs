// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of a prompt run by `mh` against a local mock server.

mod common;

use std::io::Write;
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::process::{Child, Output, Stdio};
use std::thread;

use common::{
    MODEL, accept, delta, last_tool_result, last_user, mh, mock_env, read_request, start_mock,
    stderr, stdout, tempdir, text, tool_call, tool_names,
};
use rustix::process::{Pid, Signal, kill_process};
use serde_json::{Value, json};
use tempfile::TempDir;

/// Start a server that refuses one request with `status`.
fn start_failing_mock(status: u16) -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    thread::spawn(move || {
        let mut stream: TcpStream = accept(&listener);
        read_request(&stream);
        let body = r#"{"error":{"message":"bad key"}}"#;
        let reply = format!(
            "HTTP/1.1 {status} Error\r\ncontent-type: application/json\r\n\
             content-length: {}\r\nconnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(reply.as_bytes()).unwrap();
    });
    port
}

/// Run `mh` with `args` and `stdin` against the server at `port`, with
/// `home` as `$HOME`, in the folder `cwd`.
fn spawn_mh(home: &TempDir, cwd: &TempDir, args: &[&str], stdin: &str, port: u16) -> Output {
    let mut child = mock_env(&mut mh(home.path()), port)
        .args(["--model", MODEL])
        .args(args)
        .current_dir(cwd.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

/// Run `mh` with `args` and `stdin`, without sessions, against a server
/// giving `answers`; return its output and the requests the server got.
fn run_mh(args: &[&str], stdin: &str, answers: Vec<Vec<Value>>) -> (Output, Vec<Value>) {
    let (port, server) = start_mock(answers);
    let mut all = vec!["--no-session"];
    all.extend(args);
    let out = spawn_mh(&tempdir(), &tempdir(), &all, stdin, port);
    (out, server.join().unwrap())
}

#[test]
fn appends_standard_input_to_the_prompt() {
    let (out, requests) = run_mh(&["review this"], "some diff\n", vec![text("done")]);

    assert!(out.status.success(), "{out:?}");
    assert_eq!(last_user(&requests[0]), "review this\n\nsome diff\n");
    assert_eq!(stdout(&out).trim(), "done");
}

#[test]
fn prints_the_tool_calls_and_their_results() {
    let call = tool_call("bash", json!({ "command": "echo hi" }));
    let (out, requests) = run_mh(&["say hi"], "", vec![call, text("done")]);

    assert!(out.status.success(), "{out:?}");
    assert!(
        last_tool_result(&requests[1]).contains("hi"),
        "{requests:?}"
    );
    let printed = stdout(&out);
    assert!(
        printed.contains("→ bash {\"command\":\"echo hi\"}"),
        "{printed}"
    );
    assert!(printed.contains("← {\"exit_code\":0"), "{printed}");
    assert!(printed.ends_with("done\n"), "{printed}");
}

#[test]
fn needs_a_prompt() {
    let home = tempdir();
    let out = mh(home.path()).stdin(Stdio::null()).output().unwrap();

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(stderr(&out).contains("no prompt"), "{out:?}");
}

#[test]
fn fails_when_the_prompt_failed() {
    let port = start_failing_mock(401);
    let out = spawn_mh(&tempdir(), &tempdir(), &["--no-session", "hi"], "", port);

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(stderr(&out).contains("401"), "{out:?}");
}

#[test]
fn goes_on_when_nobody_reads_its_output() {
    // As `mh ... | head`, once `head` is gone.
    let (port, server) = start_mock(vec![text("done")]);
    let (home, cwd) = (tempdir(), tempdir());
    let mut child = mock_env(&mut mh(home.path()), port)
        .args(["--model", MODEL, "hi"])
        .current_dir(cwd.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stdout.take());
    let out = child.wait_with_output().unwrap();

    assert!(out.status.success(), "{out:?}");
    assert_eq!(last_user(&server.join().unwrap()[0]), "hi");
    // The prompt ended as any other: its session is whole.
    let [file] = session_files(&home).try_into().unwrap();
    let saved = std::fs::read_to_string(file).unwrap();
    assert!(saved.contains("done"), "{saved}");
}

#[test]
fn goes_on_when_nobody_reads_stderr_notices() {
    let cut = vec![
        delta(json!({ "content": "done" }), None),
        delta(json!({}), Some("length")),
    ];
    let (port, server) = start_mock(vec![cut]);
    let (home, cwd) = (tempdir(), tempdir());
    let mut child = mock_env(&mut mh(home.path()), port)
        .args(["--model", MODEL, "hi"])
        .current_dir(cwd.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    drop(child.stderr.take());
    let out = child.wait_with_output().unwrap();

    assert!(out.status.success(), "{out:?}");
    assert_eq!(last_user(&server.join().unwrap()[0]), "hi");
    let [file] = session_files(&home).try_into().unwrap();
    let saved = std::fs::read_to_string(file).unwrap();
    assert!(saved.contains("done"), "{saved}");
}

#[test]
fn commands_get_no_api_keys() {
    let command = "echo \"key=$GENAI_1_API_KEY path=${PATH:+set}\"";
    let call = tool_call("bash", json!({ "command": command }));

    let (_, requests) = run_mh(&["env"], "", vec![call, text("done")]);
    let result = last_tool_result(&requests[1]);
    assert!(result.contains("key= path=set"), "{result}");
}

#[test]
fn offers_the_tools_of_harness() {
    let (out, requests) = run_mh(&["hello"], "", vec![text("done")]);

    assert!(out.status.success(), "{out:?}");
    let names = tool_names(&requests[0]);
    for tool in [
        "read",
        "write",
        "edit",
        "ls",
        "find",
        "grep",
        "bash",
        "todo",
        "task",
        "web_fetch",
        "web_search",
    ] {
        assert!(names.iter().any(|name| name == tool), "{tool}: {names:?}");
    }
    // Nobody is there to answer.
    assert!(!names.iter().any(|name| name == "ask_user"), "{names:?}");
}

#[test]
fn hints_at_newer_bundled_skills() {
    let home = tempdir();
    let skills = home.path().join(".mh/skills");
    let install = mh(home.path()).arg("--install-skills").output().unwrap();
    assert!(install.status.success(), "{install:?}");
    let run = |home: &TempDir| {
        let (port, _server) = start_mock(vec![text("done")]);
        spawn_mh(home, &tempdir(), &["--no-session", "hello"], "", port)
    };
    let out = run(&home);
    assert!(!stderr(&out).contains("--install-skills"), "{out:?}");

    // As if the skills came from an older mh.
    std::fs::write(skills.join(".bundled"), "").unwrap();
    let out = run(&home);
    let names: Vec<_> = mh_core::BUNDLED_SKILLS
        .iter()
        .map(|&(name, _)| name)
        .collect();
    let hint = format!(
        "newer versions of the skills {} come with mh",
        names.join(", ")
    );
    assert!(stderr(&out).contains(&hint), "{out:?}");
}

#[test]
fn signal_ends_the_wait_for_a_prompt_on_standard_input() {
    let home = tempdir();
    let mut child = mh(home.path())
        .arg("summarize")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // Kept open: standard input never ends.
    let _stdin = child.stdin.take();
    wait_for_handler(&child, Signal::TERM);

    kill_process(Pid::from_child(&child), Signal::TERM).unwrap();
    let status = child.wait().unwrap();
    assert_eq!(
        status.code(),
        Some(128 + Signal::TERM.as_raw()),
        "{status:?}"
    );
}

/// Wait until `child` catches `signal`.
fn wait_for_handler(child: &Child, signal: Signal) {
    let status = format!("/proc/{}/status", child.id());
    let bit = 1u64 << (signal.as_raw() - 1);
    for _ in 0..1000 {
        let caught = std::fs::read_to_string(&status)
            .unwrap()
            .lines()
            .find_map(|line| line.strip_prefix("SigCgt:"))
            .and_then(|mask| u64::from_str_radix(mask.trim(), 16).ok())
            .unwrap_or(0);
        if caught & bit != 0 {
            return;
        }
        thread::sleep(std::time::Duration::from_millis(10));
    }
    panic!("signal {signal:?} is never caught");
}

/// The session files saved for the only folder `mh` ran in under `home`.
fn session_files(home: &TempDir) -> Vec<PathBuf> {
    let sessions = home.path().join(".mh/sessions");
    let project = std::fs::read_dir(sessions)
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let mut files: Vec<_> = std::fs::read_dir(project.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    files.sort();
    files
}

#[test]
fn continue_goes_on_with_the_last_session() {
    let (home, cwd) = (tempdir(), tempdir());
    let (port, _server) = start_mock(vec![text("done")]);
    let out = spawn_mh(&home, &cwd, &["first"], "", port);
    assert!(out.status.success(), "{out:?}");

    let (port, server) = start_mock(vec![text("done")]);
    let out = spawn_mh(&home, &cwd, &["--continue", "second"], "", port);
    assert!(out.status.success(), "{out:?}");

    let requests = server.join().unwrap();
    let users: Vec<_> = requests[0]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|m| m["role"] == "user")
        .map(|m| m["content"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(users, ["first", "second"]);
    assert_eq!(session_files(&home).len(), 1);
}

/// The model `mh` asks for when run with `args` in `cwd`, `MH_MODEL`
/// naming `env_model`.
fn model_asked(home: &TempDir, cwd: &TempDir, env_model: &str, args: &[&str]) -> Value {
    let (port, server) = start_mock(vec![text("done")]);
    let out = mock_env(&mut mh(home.path()), port)
        .env("MH_MODEL", format!("genai_1::{env_model}"))
        .args(args)
        .current_dir(cwd.path())
        .stdin(Stdio::null())
        .output()
        .unwrap();
    assert!(out.status.success(), "{out:?}");
    server.join().unwrap()[0]["model"].clone()
}

#[test]
fn mh_model_names_the_model_of_new_sessions_only() {
    let (home, cwd) = (tempdir(), tempdir());
    assert_eq!(model_asked(&home, &cwd, "first", &["hi"]), "first");
    assert_eq!(model_asked(&home, &cwd, "other", &["-c", "hi"]), "first");
}

#[test]
fn fork_goes_on_in_a_copy_of_the_session() {
    let (home, cwd) = (tempdir(), tempdir());
    let (port, _server) = start_mock(vec![text("done")]);
    let out = spawn_mh(&home, &cwd, &["first"], "", port);
    assert!(out.status.success(), "{out:?}");
    let [original] = session_files(&home).try_into().unwrap();
    let before = std::fs::read_to_string(&original).unwrap();

    let (port, server) = start_mock(vec![text("done")]);
    let out = spawn_mh(&home, &cwd, &["--continue", "--fork", "second"], "", port);
    assert!(out.status.success(), "{out:?}");
    assert_eq!(last_user(&server.join().unwrap()[0]), "second");

    // The session continued is as it was, and the copy holds both prompts.
    assert_eq!(std::fs::read_to_string(&original).unwrap(), before);
    let files = session_files(&home);
    assert_eq!(files.len(), 2, "{files:?}");
    let copy = files.iter().find(|file| **file != original).unwrap();
    let text = std::fs::read_to_string(copy).unwrap();
    let header: Value = serde_json::from_str(text.lines().next().unwrap()).unwrap();
    let id = original.file_stem().unwrap().to_str().unwrap();
    assert_eq!(header["forked_from"], id, "{header}");
    assert!(text.contains("first") && text.contains("second"), "{text}");
}

#[test]
fn resume_needs_an_id_with_a_prompt() {
    let home = tempdir();
    let out = mh(home.path()).args(["hi", "--resume"]).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(stderr(&out).contains("--resume needs the ID"), "{out:?}");

    let out = mh(home.path())
        .args(["hi", "--resume", "--fork"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(stderr(&out).contains("--fork needs the ID"), "{out:?}");
}

#[test]
fn fork_needs_a_session_to_copy() {
    let home = tempdir();
    let out = mh(home.path()).args(["--fork", "hello"]).output().unwrap();

    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(stderr(&out).contains("--fork"), "{out:?}");
}

const SCHEMA: &str = r#"{
    "type": "object",
    "properties": { "count": { "type": "integer" } },
    "required": ["count"]
}"#;

/// Run `mh` with a schema file against a server that gives `answers`;
/// return its output and the user messages the server got.
fn run_with_schema(answers: Vec<Vec<Value>>) -> (Output, Vec<String>) {
    let cwd = tempdir();
    let schema = cwd.path().join("schema.json");
    std::fs::write(&schema, SCHEMA).unwrap();
    let args = [
        "--no-session",
        "--output-schema",
        schema.to_str().unwrap(),
        "count",
    ];
    let (port, server) = start_mock(answers);
    let out = spawn_mh(&tempdir(), &cwd, &args, "", port);
    let users = server.join().unwrap().iter().map(last_user).collect();
    (out, users)
}

#[test]
fn schema_prints_the_matching_answer_alone() {
    let (out, users) = run_with_schema(vec![text("```json\n{ \"count\": 3 }\n```")]);

    assert!(out.status.success(), "{out:?}");
    assert_eq!(stdout(&out), "{\"count\":3}\n");
    let [prompt] = users.as_slice() else {
        panic!("{users:?}");
    };
    assert!(prompt.starts_with("count\n\n"), "{prompt}");
    assert!(prompt.contains(r#""required":["count"]"#), "{prompt}");
}

#[test]
fn schema_asks_once_more_for_a_matching_answer() {
    let (out, users) = run_with_schema(vec![text("three"), text(r#"{"count":3}"#)]);

    assert!(out.status.success(), "{out:?}");
    assert!(users[1].contains("not JSON"), "{users:?}");
    assert_eq!(stdout(&out), "{\"count\":3}\n");
}

#[test]
fn schema_still_prints_the_notices() {
    let cut = vec![
        delta(json!({ "content": r#"{"count":3}"# }), None),
        delta(json!({}), Some("length")),
    ];
    let (out, _) = run_with_schema(vec![cut]);

    assert!(out.status.success(), "{out:?}");
    assert_eq!(stdout(&out), "{\"count\":3}\n");
    assert!(stderr(&out).contains("token limit"), "{out:?}");
}

#[test]
fn schema_fails_an_answer_that_never_matches() {
    let (out, users) = run_with_schema(vec![text(r#"{"count":"3"}"#), text("{}")]);

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(users[1].contains("$.count: expected"), "{users:?}");
    assert!(stderr(&out).contains("`count` is missing"), "{out:?}");
    assert_eq!(stdout(&out), "");
}

#[test]
fn schema_with_an_unknown_keyword_is_refused() {
    let (home, cwd) = (tempdir(), tempdir());
    let schema = cwd.path().join("schema.json");
    std::fs::write(&schema, r#"{ "type": "string", "pattern": "^a" }"#).unwrap();
    let out = mh(home.path())
        .args(["--output-schema", schema.to_str().unwrap(), "hello"])
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    assert!(
        stderr(&out).contains("`pattern` is not supported"),
        "{out:?}"
    );
}

#[test]
fn tools_denied_or_needing_an_approval_are_not_offered() {
    let cwd = tempdir();
    let config = cwd.path().join("config.toml");
    // `deny` wins over `ask`, and `allow` over both.
    let permissions = "[permissions]\nallow = [\"ls\", \"grep\"]\n\
                       ask = [\"*\"]\ndeny = [\"write\", \"grep\"]\n";
    std::fs::write(&config, permissions).unwrap();
    let config = config.to_str().unwrap();
    let args = ["--no-session", "--config", config, "hello"];
    let (port, server) = start_mock(vec![text("done")]);

    let out = spawn_mh(&tempdir(), &cwd, &args, "", port);

    assert!(out.status.success(), "{out:?}");
    let names = tool_names(&server.join().unwrap()[0]);
    for (tool, offered) in [
        ("bash", false),
        ("write", false),
        ("edit", false),
        ("ls", true),
        ("grep", true),
    ] {
        assert_eq!(
            names.iter().any(|name| name == tool),
            offered,
            "{tool}: {names:?}"
        );
    }
}

#[test]
fn permission_for_an_unknown_tool_is_refused() {
    let home = tempdir();
    let config = home.path().join("config.toml");
    std::fs::write(&config, "[permissions]\ndeny = [\"shell\"]\n").unwrap();
    let out = mh(home.path())
        .args(["--config", config.to_str().unwrap(), "hello"])
        .output()
        .unwrap();

    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let error = format!("{}: unknown tool `shell`", config.display());
    assert!(stderr(&out).contains(&error), "{out:?}");
}
