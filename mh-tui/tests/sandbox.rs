// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of the sandbox, for which the kernel must let `mh` create user
//! namespaces.

mod common;

use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use common::{MODEL, last_tool_result, mh, mock_env, start_mock, stderr, text, tool_call};
use serde_json::{Value, json};
use tempfile::TempDir;

/// A home, and next to it a project and a folder the sandbox knows nothing
/// about.
struct Fixture {
    root: TempDir,
}

impl Fixture {
    /// Not in `/tmp`, which the sandbox hides anyway, so the folders `mh`
    /// runs in are repositories: they would be part of ours.
    fn new() -> Self {
        let root = TempDir::new_in(env!("CARGO_TARGET_TMPDIR")).unwrap();
        for folder in ["home/.mh", "home/.git", "project/.git", "outside"] {
            fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        for repository in ["home", "project"] {
            fs::write(root.path().join(repository).join(".git/config"), "").unwrap();
        }
        fs::write(root.path().join("outside/file"), "content\n").unwrap();
        Self { root }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().join(name)
    }

    fn config(&self, text: &str) {
        fs::write(self.path("home/.mh/config.toml"), text).unwrap();
    }

    /// `mh --sandbox` running a prompt in `folder`.
    fn mh(&self, folder: &Path) -> Command {
        let mut cmd = self.plain_mh(folder);
        cmd.arg("--sandbox");
        cmd
    }

    /// `mh` running a prompt in `folder`, with the sandbox left to the
    /// config.
    fn plain_mh(&self, folder: &Path) -> Command {
        let mut cmd = mh(&self.path("home"));
        cmd.args(["--no-session", "--model", MODEL, "hello"])
            .current_dir(folder)
            .stdin(Stdio::null());
        cmd
    }

    /// The requests of `mh --sandbox` to a model that calls the tool `name`
    /// once.
    fn requests(&self, name: &str, args: Value) -> Vec<Value> {
        requests(self.mh(&self.path("project")), name, args)
    }

    /// The result of the tool `name`.
    fn call(&self, name: &str, args: Value) -> String {
        last_tool_result(&self.requests(name, args)[1])
    }

    /// What the shell `command` prints.
    fn bash(&self, command: &str) -> String {
        self.call("bash", json!({ "command": command }))
    }

    /// Check that `mh` stops with `error` in `folder`, without a request.
    #[track_caller]
    fn refused(&self, folder: &Path, error: &str) {
        let out = self.mh(folder).output().unwrap();
        assert_eq!(out.status.code(), Some(1), "{out:?}");
        let err = stderr(&out);
        assert!(err.starts_with("error: sandbox: "), "{err}");
        assert!(err.contains(error), "{err}");
    }
}

/// The requests of `cmd` to a model that calls the tool `name` once.
fn requests(mut cmd: Command, name: &str, args: Value) -> Vec<Value> {
    let (port, server) = start_mock(vec![tool_call(name, args), text("done")]);
    let out = mock_env(&mut cmd, port).output().unwrap();
    assert!(out.status.success(), "{out:?}");
    server.join().unwrap()
}

#[test]
fn tools_change_only_the_project() {
    let fixture = Fixture::new();
    let write = |path: PathBuf| fixture.call("write", json!({ "path": path, "content": "new" }));

    write("file".into());
    let written = fs::read_to_string(fixture.path("project/file")).unwrap();
    assert_eq!(written, "new");

    let result = write(fixture.path("outside/new"));
    assert!(result.contains("error"), "{result}");
    assert!(!fixture.path("outside/new").exists());

    let outside = fixture.path("outside/file");
    let result = fixture.bash(&format!("cat {}", outside.display()));
    assert!(result.contains("Permission denied"), "{result}");
}

#[test]
fn keys_stay_out() {
    let fixture = Fixture::new();
    fixture.config("[generic]\npass_env = [\"PASSED\"]\n");
    let (port, server) = start_mock(vec![
        tool_call(
            "bash",
            json!({ "command": "echo \"key=$GENAI_1_API_KEY passed=$PASSED\"; ls ~/.mh" }),
        ),
        text("done"),
    ]);
    let mut cmd = fixture.mh(&fixture.path("project"));
    let out = mock_env(&mut cmd, port).env("PASSED", "yes").output();
    assert!(out.unwrap().status.success());
    let result = last_tool_result(&server.join().unwrap()[1]);
    assert!(result.contains("key= passed=yes"), "{result}");
    assert!(!result.contains("config.toml"), "{result}");
}

#[test]
fn model_knows_of_the_sandbox() {
    let fixture = Fixture::new();
    let system = |fixture: &Fixture| {
        let requests = fixture.requests("ls", json!({}));
        requests[0]["messages"][0]["content"].to_string()
    };
    let offline = system(&fixture);
    assert!(offline.contains("## Sandbox"), "{offline}");
    assert!(offline.contains("no network"), "{offline}");
    fixture.config("[sandbox]\nnetwork = true\n");
    let online = system(&fixture);
    assert!(!online.contains("no network"), "{online}");
}

#[test]
fn config_turns_it_on() {
    let fixture = Fixture::new();
    let args = json!({ "command": format!("cat {}", fixture.path("outside/file").display()) });
    let run = || {
        let cmd = fixture.plain_mh(&fixture.path("project"));
        let requests = requests(cmd, "bash", args.clone());
        let system = requests[0]["messages"][0]["content"].to_string();
        (system, last_tool_result(&requests[1]))
    };

    let (system, result) = run();
    assert!(!system.contains("## Sandbox"), "{system}");
    assert!(result.contains("content"), "{result}");

    fixture.config("[sandbox]\nenabled = true\n");
    let (system, result) = run();
    assert!(system.contains("## Sandbox"), "{system}");
    assert!(result.contains("Permission denied"), "{result}");
}

#[test]
fn config_opens_more() {
    let fixture = Fixture::new();
    fs::write(fixture.path("home/settings"), "of the home\n").unwrap();
    let outside = fixture.path("outside");
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = format!(
        "cat ~/settings; echo > {}/new; echo > /dev/tcp/127.0.0.1/{port} && echo connected",
        outside.display()
    );

    let result = fixture.bash(&script);
    assert!(!result.contains("of the home"), "{result}");
    assert!(!result.contains("connected"), "{result}");
    assert!(!outside.join("new").exists());

    fixture.config(&format!(
        "[sandbox]\nread = [\"~/settings\", \"~/missing\"]\nwrite = [{outside:?}]\nnetwork = true\n"
    ));
    let result = fixture.bash(&script);
    assert!(result.contains("of the home"), "{result}");
    assert!(result.contains("connected"), "{result}");
    assert!(outside.join("new").exists());
}

#[test]
fn skills_can_be_read() {
    let fixture = Fixture::new();
    let skill = fixture.path("home/.mh/skills/one");
    fs::create_dir_all(&skill).unwrap();
    fs::write(skill.join("script"), "of the skill\n").unwrap();
    let result = fixture.bash("cat ~/.mh/skills/one/script; echo > ~/.mh/skills/one/new");
    assert!(result.contains("of the skill"), "{result}");
    assert!(!skill.join("new").exists());
}

#[test]
fn background_needs_the_terminal_ui() {
    let args = json!({ "command": "true", "background": true });
    let result = Fixture::new().call("bash", args);
    assert!(result.contains("error"), "{result}");
}

#[test]
fn failure_stops_mh() {
    let fixture = Fixture::new();
    let project = fixture.path("project");
    fixture.config("[sandbox]\nwrite = [\"/missing\"]\n");
    fixture.refused(&project, "/missing: No such file");

    fixture.config("[sandbox]\nread = [\"~\"]\n");
    fixture.refused(&project, "holds the API keys of mh");

    fixture.config("");
    for folder in ["home", "home/.mh"] {
        fixture.refused(&fixture.path(folder), "holds the API keys of mh");
    }

    fs::remove_dir_all(project.join(".git")).unwrap();
    fs::write(project.join(".git"), "gitdir: ../outside").unwrap();
    fixture.refused(&project, "a worktree or a submodule?");
}

#[test]
fn relative_paths_are_refused() {
    let fixture = Fixture::new();
    fixture.config("[sandbox]\nread = [\"folder\"]\n");
    let out = fixture.mh(&fixture.path("project")).output().unwrap();
    assert_eq!(out.status.code(), Some(1), "{out:?}");
    let err = stderr(&out);
    assert!(err.contains("folder: must start with / or ~/"), "{err}");
}
