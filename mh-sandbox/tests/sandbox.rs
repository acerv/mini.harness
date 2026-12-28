// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Shell scripts in the sandbox, which the kernel must let create user
//! namespaces.

use std::fs;
use std::io::Write;
use std::net::TcpListener;
use std::os::fd::AsRawFd;
use std::os::unix::fs::symlink;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::LazyLock;

use mh_sandbox::Sandbox;
use rustix::io::FdFlags;
use tempfile::TempDir;

/// A home for the tests, as the real one likely holds this repository.
fn home() -> &'static Path {
    static HOME: LazyLock<PathBuf> = LazyLock::new(|| {
        let home = Path::new(env!("CARGO_TARGET_TMPDIR")).join("home");
        fs::create_dir_all(&home).unwrap();
        fs::write(home.join(".gitconfig"), "[user]\nname = me\n").unwrap();
        // SAFETY: the tests only use the environment through std, which
        // guards it with a lock.
        unsafe { std::env::set_var("HOME", &home) };
        home
    });
    &HOME
}

/// A repository, and next to it a folder the sandbox knows nothing about.
struct Fixture {
    root: TempDir,
}

impl Fixture {
    /// Not in `/tmp` nor in the home, which the sandbox hides anyway.
    fn new() -> Self {
        Self::within(Path::new(env!("CARGO_TARGET_TMPDIR")))
    }

    fn within(folder: &Path) -> Self {
        home();
        // Without symlinks, as the paths of the sandbox.
        let root = TempDir::new_in(folder.canonicalize().unwrap()).unwrap();
        let fixture = Self { root };
        for folder in [fixture.project(), fixture.outside()] {
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("file"), "content\n").unwrap();
        }
        let git = Command::new("git")
            .args(["init", "--quiet"])
            .current_dir(fixture.project())
            .status();
        assert!(git.unwrap().success());
        fixture
    }

    fn project(&self) -> PathBuf {
        self.root.path().join("project")
    }

    fn outside(&self) -> PathBuf {
        self.root.path().join("outside")
    }

    fn sandbox(&self) -> Sandbox {
        Sandbox::new(self.project()).unwrap()
    }
}

/// Run a script in the sandbox, from `folder` and with `$1`. It gets no
/// other variable of ours: they lead to the shell and settings of the user.
fn run(sandbox: &Sandbox, folder: &Path, script: &str, argument: &Path) -> Output {
    let sandbox = sandbox.clone();
    let mut command = Command::new("bash");
    command
        .args(["-c", script, "bash"])
        .arg(argument)
        .current_dir(folder)
        .env_clear()
        .env("PATH", std::env::var_os("PATH").unwrap())
        .env("HOME", home())
        .env("LC_ALL", "C");
    let enter = move || {
        sandbox.enter().or_else(|err| {
            // Command would only tell the number of the error.
            writeln!(std::io::stderr(), "sandbox: {err}")?;
            std::process::exit(1)
        })
    };
    // SAFETY: the child has a single thread, and no lock it takes was held
    // by another one when it was forked: the C library sees to its own.
    unsafe { command.pre_exec(enter) };
    command.output().unwrap()
}

/// The output of a script that must succeed, with the outside folder as `$1`.
#[track_caller]
fn allowed(fixture: &Fixture, sandbox: &Sandbox, script: &str) -> String {
    let output = run(sandbox, &fixture.project(), script, &fixture.outside());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(output.status.success(), "{script}: {stderr}");
    String::from_utf8(output.stdout).unwrap()
}

/// Check that a script fails with `error`, with the outside folder as `$1`.
#[track_caller]
fn denied(fixture: &Fixture, sandbox: &Sandbox, script: &str, error: &str) {
    let output = run(sandbox, &fixture.project(), script, &fixture.outside());
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "{script}: it succeeded");
    assert!(stderr.contains(error), "{script}: {stderr}");
}

/// Check that this very process is refused, before anything changes.
#[track_caller]
fn refused(sandbox: &Sandbox, error: &str) {
    let err = sandbox.enter().unwrap_err().to_string();
    assert!(err.contains(error), "{err}");
}

#[test]
fn outside_is_closed() {
    let fixture = Fixture::new();
    let sandbox = fixture.sandbox();
    for script in ["cat $1/file", "mv $1/file new", "ls $1", "ls /"] {
        denied(&fixture, &sandbox, script, "Permission denied");
    }
    for script in [
        "echo >> $1/file",
        "cp file $1/new",
        "touch $1/file",
        "chmod 777 $1/file",
        "mkdir $1/new",
        "rm $1/file",
    ] {
        denied(&fixture, &sandbox, script, "Read-only file system");
    }
    let outside = fs::read_dir(fixture.outside()).unwrap();
    assert_eq!(outside.count(), 1);
}

#[test]
fn open_files_are_not_inherited() {
    let fixture = Fixture::new();
    let file = fs::File::open(fixture.outside().join("file")).unwrap();
    rustix::io::fcntl_setfd(&file, FdFlags::empty()).unwrap();
    let read = format!("cat <&{}", file.as_raw_fd());
    denied(&fixture, &fixture.sandbox(), &read, "Bad file descriptor");
}

#[test]
fn links_do_not_lead_outside() {
    let fixture = Fixture::new();
    symlink(fixture.outside(), fixture.project().join("link")).unwrap();
    let sandbox = fixture.sandbox();
    denied(&fixture, &sandbox, "cat link/file", "Permission denied");
    denied(
        &fixture,
        &sandbox,
        "ln $1/file hard",
        "Invalid cross-device",
    );
}

#[test]
fn project_can_change() {
    for fixture in [
        Fixture::new(),
        Fixture::within(home()),
        Fixture::within(Path::new("/tmp")),
    ] {
        let script = "echo more >> file && chmod 700 file && mkdir dir && mv file dir && ls";
        assert_eq!(allowed(&fixture, &fixture.sandbox(), script), "dir\n");
        let file = fs::read_to_string(fixture.project().join("dir/file")).unwrap();
        assert_eq!(file, "content\nmore\n");
    }
}

#[test]
fn project_needs_no_repository() {
    home();
    let folder = TempDir::new_in("/tmp").unwrap();
    let sandbox = Sandbox::new(folder.path()).unwrap();
    assert_eq!(sandbox.project(), folder.path());
    let output = run(&sandbox, folder.path(), "echo >> $1/file", folder.path());
    assert!(output.status.success());
    assert!(folder.path().join("file").exists());
}

#[test]
fn working_folder_is_kept_in_the_project() {
    let fixture = Fixture::new();
    let dir = fixture.project().join("dir");
    fs::create_dir(&dir).unwrap();
    let sandbox = Sandbox::new(&dir).unwrap();
    assert_eq!(sandbox.project(), fixture.project());

    for (from, to) in [(&dir, &dir), (&fixture.outside(), &fixture.project())] {
        let output = run(&sandbox, from, "pwd -P && ls >&2", from);
        assert_eq!(
            String::from_utf8_lossy(&output.stdout).trim_end(),
            to.to_str().unwrap()
        );
        assert!(output.status.success());
    }
}

#[test]
fn grants_open_more() {
    let fixture = Fixture::new();
    let read = fixture.sandbox().read(fixture.outside()).read("/missing");
    assert_eq!(allowed(&fixture, &read, "cat $1/file"), "content\n");
    denied(&fixture, &read, "echo >> $1/file", "Read-only file system");

    let write = fixture.sandbox().write(fixture.outside());
    allowed(&fixture, &write, "echo more >> $1/file && touch $1/new");
    assert!(fixture.outside().join("new").exists());

    refused(
        &fixture.sandbox().write("/missing"),
        "/missing: No such file",
    );
}

#[test]
fn commits_work_but_hooks_and_config_stay() {
    let fixture = Fixture::new();
    fs::remove_dir_all(fixture.project().join(".git/hooks")).unwrap();
    let sandbox = fixture.sandbox();
    let commit = "git add file && git -c user.name=me -c user.email=me@localhost commit -qm one \
                  && git log --format=%s";
    assert_eq!(allowed(&fixture, &sandbox, commit), "one\n");

    for script in [
        "echo > .git/hooks/pre-commit",
        "echo >> .git/config",
        "chmod 777 .git/hooks",
    ] {
        denied(&fixture, &sandbox, script, "Read-only file system");
    }
    for script in [
        "mv .git old",
        "mv .git/hooks old",
        "rm .git/config",
        "echo > new && mv new .git/config",
    ] {
        denied(&fixture, &sandbox, script, "Device or resource busy");
    }
}

#[test]
fn network_is_off_unless_asked() {
    let fixture = Fixture::new();
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let connect = format!("echo > /dev/tcp/127.0.0.1/{port}");
    denied(&fixture, &fixture.sandbox(), &connect, "Connection refused");
    allowed(&fixture, &fixture.sandbox().network(true), &connect);
}

#[test]
fn home_and_temporary_folders_start_empty() {
    let fixture = Fixture::new();
    let folders = [home(), Path::new("/tmp"), Path::new("/dev/shm")];
    for folder in folders {
        let list = format!("ls -A {0} && echo > {0}/mh-sandbox", folder.display());
        assert_eq!(allowed(&fixture, &fixture.sandbox(), &list), "");
        assert!(!folder.join("mh-sandbox").exists());
    }
    let services = "for f in /run/{dbus,user,systemd/private}; do test ! -e $f || exit 1; done";
    allowed(&fixture, &fixture.sandbox(), services);
}

#[test]
fn grants_in_empty_folders_are_the_real_ones() {
    for folder in [home(), Path::new("/tmp")] {
        let fixture = Fixture::within(folder);
        denied(&fixture, &fixture.sandbox(), "ls $1", "No such file");
        for granted in [&fixture.outside(), &fixture.outside().join("file"), folder] {
            let sandbox = fixture.sandbox().read(granted);
            assert_eq!(allowed(&fixture, &sandbox, "cat $1/file"), "content\n");
            denied(
                &fixture,
                &sandbox,
                "echo >> $1/file",
                "Read-only file system",
            );
        }
    }
}

#[test]
fn symlinked_grants_in_empty_folders_stay_at_their_path() {
    let fixture = Fixture::new();
    let dotdir = fixture.outside().join("dotdir");
    fs::create_dir(&dotdir).unwrap();
    fs::write(dotdir.join("item"), "from-dotdir\n").unwrap();

    let links = TempDir::new_in(home()).unwrap();
    let link_file = links.path().join("link-file");
    let link_dir = links.path().join("link-dir");
    let link_parent = links.path().join("link-parent");
    symlink(fixture.outside().join("file"), &link_file).unwrap();
    symlink(&dotdir, &link_dir).unwrap();
    symlink(fixture.outside(), &link_parent).unwrap();
    let nested = link_parent.join("dotdir");

    let read = fixture
        .sandbox()
        .read(&link_file)
        .read(&link_dir)
        .read(&nested);
    assert_eq!(
        allowed(&fixture, &read, &format!("cat {}", link_file.display())),
        "content\n"
    );
    assert_eq!(
        allowed(&fixture, &read, &format!("cat {}/item", link_dir.display())),
        "from-dotdir\n"
    );
    assert_eq!(
        allowed(&fixture, &read, &format!("cat {}/item", nested.display())),
        "from-dotdir\n"
    );
    denied(
        &fixture,
        &read,
        &format!("echo >> {}", link_file.display()),
        "Read-only file system",
    );

    let write = fixture.sandbox().write(&link_file);
    allowed(
        &fixture,
        &write,
        &format!("echo more >> {}", link_file.display()),
    );
    assert_eq!(
        fs::read_to_string(fixture.outside().join("file")).unwrap(),
        "content\nmore\n"
    );
}

#[test]
fn other_processes_are_out_of_reach() {
    let fixture = Fixture::new();
    let sandbox = fixture.sandbox();
    let own = std::process::id();
    for (script, error) in [
        (format!("kill -0 {own}"), "not permitted"),
        (format!("cat /proc/{own}/environ"), "Permission denied"),
        (format!("ls /proc/{own}/root/"), "Permission denied"),
    ] {
        denied(&fixture, &sandbox, &script, error);
    }
    allowed(&fixture, &sandbox, "sleep 9 & kill $!");
}

#[test]
fn it_can_not_be_undone() {
    let fixture = Fixture::new();
    let sandbox = fixture.sandbox();
    let caps = allowed(&fixture, &sandbox, "grep CapEff /proc/self/status");
    assert_eq!(caps, "CapEff:\t0000000000000000\n");
    let mount = "unshare --user --mount true";
    denied(&fixture, &sandbox, mount, "Operation not permitted");
}

#[test]
fn terminals_work() {
    let fixture = Fixture::new();
    let script = "script --quiet --return --command 'test -t 0 && tty' /dev/null < /dev/null";
    let tty = allowed(&fixture, &fixture.sandbox(), script);
    assert_eq!(tty.trim_end(), "/dev/pts/0");
}

#[test]
fn repositories_leading_elsewhere_are_refused() {
    let fixture = Fixture::new();
    let git = fixture.project().join(".git");

    let config = git.join("config");
    fs::remove_file(&config).unwrap();
    symlink(fixture.outside().join("file"), &config).unwrap();
    refused(&fixture.sandbox(), "config is not a file");

    fs::remove_dir_all(git.join("hooks")).unwrap();
    symlink(fixture.outside(), git.join("hooks")).unwrap();
    refused(&fixture.sandbox(), "hooks is not a folder");

    fs::remove_dir_all(&git).unwrap();
    symlink(fixture.outside(), &git).unwrap();
    refused(&fixture.sandbox(), ".git is not a folder");

    fs::remove_file(&git).unwrap();
    fs::write(&git, "gitdir: ../outside").unwrap();
    refused(&fixture.sandbox(), "a worktree or a submodule?");
}

#[test]
fn projects_holding_the_home_are_refused() {
    refused(&Sandbox::new("/").unwrap(), "not a project");
    refused(&Sandbox::new(home()).unwrap(), "not a project");
}

#[test]
fn threads_are_refused() {
    let fixture = Fixture::new();
    std::thread::scope(|scope| {
        let (stop, wait) = std::sync::mpsc::channel::<()>();
        scope.spawn(move || wait.recv());
        refused(&fixture.sandbox(), "new namespaces: ");
        drop(stop);
    });
}
