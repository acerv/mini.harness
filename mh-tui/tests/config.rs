// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the config file. Without a prompt, `mh` stops with "no
//! prompt" once the config was read.

mod common;

use std::path::{Path, PathBuf};
use std::process::{Output, Stdio};

use common::{MODEL, last_tool_result, mh, mock_env, start_mock, stderr, tempdir, text, tool_call};
use serde_json::{Value, json};

/// Run `mh` with `home` as `$HOME` and no prompt.
fn run_cli(home: &Path, args: &[&str]) -> Output {
    mh(home).args(args).stdin(Stdio::null()).output().unwrap()
}

/// Whether `out` got past the config, to the missing prompt.
fn read_config(out: &Output) -> bool {
    stderr(out).contains("no prompt")
}

/// Run the prompt "hello" of [`MODEL`] with `home` as `$HOME` and `args`,
/// against a server answering "done".
fn run_prompt(home: &Path, args: &[&str]) -> Output {
    // Not joined: a run refusing its options asks nothing.
    let (port, _server) = start_mock(vec![text("done")]);
    mock_env(&mut mh(home), port)
        .args(["--no-session", "--model", MODEL])
        .args(args)
        .arg("hello")
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

/// Write `text` as the default config file of `home`.
fn write_default(home: &Path, text: &str) -> PathBuf {
    let dir = home.join(".mh");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("config.toml");
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn missing_default_file_is_created_with_defaults() {
    let home = tempdir();
    let path = home.path().join(".mh/config.toml");
    assert!(!path.exists());

    let out = run_cli(home.path(), &[]);
    assert!(read_config(&out), "{}", stderr(&out));
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(
        text.contains("[generic]\nmodel = \"deepseek-chat\""),
        "{text}"
    );
    assert!(text.contains("pass_env = []"), "{text}");
    assert!(text.contains("[permissions]"), "{text}");

    // Existing file is not overwritten on the next run.
    std::fs::write(&path, "[generic]\npass_env = [\"CC\"]\n").unwrap();
    let out = run_cli(home.path(), &[]);
    assert!(read_config(&out), "{}", stderr(&out));
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        "[generic]\npass_env = [\"CC\"]\n"
    );
}

#[test]
fn default_file_is_read() {
    let home = tempdir();
    let path = write_default(home.path(), "[generic]\npass_env = [\"CC\"]\n");
    let out = run_cli(home.path(), &[]);
    assert!(read_config(&out), "{}", stderr(&out));

    std::fs::write(&path, "[generic]\npass_env = \"CC\"\n").unwrap();
    let out = run_cli(home.path(), &[]);
    assert!(!read_config(&out));
    assert!(
        stderr(&out).contains(path.to_str().unwrap()),
        "{}",
        stderr(&out)
    );
}

#[test]
fn unknown_keys_are_rejected() {
    let home = tempdir();
    write_default(home.path(), "[generic]\nmodle = \"x\"\n");
    let out = run_cli(home.path(), &[]);
    assert!(!read_config(&out));
    assert!(stderr(&out).contains("modle"), "{}", stderr(&out));

    // Nor are the sections of harness.
    write_default(home.path(), "[sandbox]\nnetwork = true\n");
    let out = run_cli(home.path(), &[]);
    assert!(!read_config(&out));
    assert!(stderr(&out).contains("sandbox"), "{}", stderr(&out));
}

#[test]
fn missing_given_file_fails() {
    let home = tempdir();
    let path = home.path().join("missing.toml");
    let out = run_cli(home.path(), &["--config", path.to_str().unwrap()]);
    assert!(!read_config(&out));
    assert!(stderr(&out).contains("missing.toml"), "{}", stderr(&out));
    assert!(!path.exists());
}

#[test]
fn file_behind_link_works() {
    let home = tempdir();
    let dir = tempdir();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "[generic]\npass_env = [\"CC\"]\n").unwrap();
    let link = home.path().join("link.toml");
    std::os::unix::fs::symlink(&path, &link).unwrap();

    let out = run_cli(home.path(), &["--config", link.to_str().unwrap()]);
    assert!(read_config(&out), "{}", stderr(&out));
}

/// The session `mh` saved under `home`, as its header.
fn session_header(home: &Path) -> Value {
    let sessions = home.join(".mh/sessions");
    let project = std::fs::read_dir(sessions)
        .unwrap()
        .next()
        .unwrap()
        .unwrap();
    let file = std::fs::read_dir(project.path()).unwrap().next().unwrap();
    let text = std::fs::read_to_string(file.unwrap().path()).unwrap();
    serde_json::from_str(text.lines().next().unwrap()).unwrap()
}

#[test]
fn model_and_thinking_defaults_are_loaded_and_overridden() {
    let run = |config: &str, args: &[&str]| {
        let home = tempdir();
        write_default(home.path(), config);
        let (port, _server) = start_mock(vec![text("done")]);
        let out = mock_env(&mut mh(home.path()), port)
            .args(args)
            .arg("hello")
            .stdin(Stdio::null())
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        session_header(home.path())
    };
    let config = format!("[generic]\nmodel = \"{MODEL}\"\nthinking = \"medium\"\n");

    let header = run(&config, &[]);
    assert_eq!(header["model"], MODEL, "{header}");
    assert_eq!(header["thinking"], "medium", "{header}");

    // Options win over the config.
    let other = "genai_1::other-model";
    let header = run(&config, &["--model", other, "--thinking", "high"]);
    assert_eq!(header["model"], other, "{header}");
    assert_eq!(header["thinking"], "high", "{header}");
}

#[test]
fn wrong_model_and_thinking_are_rejected() {
    let home = tempdir();
    write_default(home.path(), "[generic]\nmodel = \"   \"\n");
    let out = run_cli(home.path(), &[]);
    assert!(!read_config(&out));
    assert!(stderr(&out).contains("model"), "{}", stderr(&out));

    write_default(home.path(), "[generic]\nthinking = \"turbo\"\n");
    let out = run_cli(home.path(), &[]);
    assert!(!read_config(&out));
    assert!(stderr(&out).contains("turbo"), "{}", stderr(&out));

    // Top-level settings are not accepted.
    write_default(home.path(), "model = \"gpt-4o\"\n");
    let out = run_cli(home.path(), &[]);
    assert!(!read_config(&out));
    assert!(stderr(&out).contains("model"), "{}", stderr(&out));

    write_default(home.path(), "");
    let out = run_cli(home.path(), &["--thinking", "turbo"]);
    assert_eq!(out.status.code(), Some(2), "{out:?}");
    assert!(
        stderr(&out).contains("invalid thinking effort"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn notify_and_theme_are_accepted_and_validated() {
    let home = tempdir();
    write_default(home.path(), "[generic]\nnotify = true\ntheme = \"light\"\n");
    assert!(read_config(&run_cli(home.path(), &[])));

    write_default(home.path(), "[generic]\ntheme = \"pink\"\n");
    let out = run_cli(home.path(), &[]);
    assert!(!read_config(&out));
    assert!(stderr(&out).contains("pink"), "{}", stderr(&out));
}

#[test]
fn web_hosts_are_accepted_and_validated() {
    let home = tempdir();
    write_default(home.path(), "[generic]\nweb_hosts = [\"docs.rs\"]\n");
    let out = run_prompt(home.path(), &[]);
    assert!(out.status.success(), "{out:?}");

    write_default(
        home.path(),
        "[generic]\nweb_hosts = [\"https://docs.rs\"]\n",
    );
    let out = run_prompt(home.path(), &[]);
    assert!(!out.status.success());
    assert!(
        stderr(&out).contains("https://docs.rs is not a host name"),
        "{}",
        stderr(&out)
    );
}

#[test]
fn searxng_url_is_accepted_and_validated() {
    let home = tempdir();
    write_default(
        home.path(),
        "[generic]\nsearxng_url = \"https://searx.example.org\"\n",
    );
    let out = run_prompt(home.path(), &[]);
    assert!(out.status.success(), "{out:?}");

    write_default(home.path(), "[generic]\nsearxng_url = \"nope\"\n");
    let out = run_prompt(home.path(), &[]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("nope"), "{}", stderr(&out));
}

#[test]
fn pass_env_reaches_commands() {
    let home = tempdir();
    write_default(home.path(), "[generic]\npass_env = [\"CC\"]\n");
    let call = tool_call("bash", json!({ "command": "echo \"cc=$CC\"" }));
    let (port, server) = start_mock(vec![call, text("done")]);
    let out = mock_env(&mut mh(home.path()), port)
        .args(["--no-session", "--model", MODEL, "hello"])
        .env("CC", "clang")
        .stdin(Stdio::null())
        .output()
        .unwrap();

    assert!(out.status.success(), "{out:?}");
    let result = last_tool_result(&server.join().unwrap()[1]);
    assert!(result.contains("cc=clang"), "{result}");
}
