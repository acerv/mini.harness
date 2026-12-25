// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Andrea Cervesato <andrea.cervesato@linux.dev>

//! Tests of putting the files back as they were before a prompt.

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::time::Duration;

use mh_tui::undo::{ChangeKind, FileChange, Files, MAX_CHECKPOINTS, Undo};

fn change(path: &str, kind: ChangeKind) -> FileChange {
    FileChange {
        path: PathBuf::from(path),
        kind,
    }
}

/// Write `text` to `path`, creating its folders.
fn put(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn text(path: &Path) -> String {
    fs::read_to_string(path).unwrap()
}

/// The files of `root` once their snapshot is taken.
async fn watching(root: &Path) -> Files {
    let files = Files::spawn(root.to_owned()).unwrap();
    // Answered once the snapshot is taken.
    assert_eq!(files.last_checkpoint().await, None);
    files
}

/// Put the files back as the plan of `files` says now.
async fn undo_now(files: &Files) -> Option<Undo> {
    let plan = files.undo_plan().await?;
    Some(files.undo(plan).await?.expect("the plan still holds"))
}

#[tokio::test]
async fn undo_puts_the_files_back_as_at_the_checkpoint() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(&root.join("src/main.rs"), "one\ntwo\n");
    put(&root.join("run.sh"), "#!/bin/sh\n");
    fs::set_permissions(root.join("run.sh"), fs::Permissions::from_mode(0o755)).unwrap();
    put(&root.join("docs/old/notes.txt"), "notes\n");
    put(&root.join(".hidden"), "h\n");
    let files = watching(root).await;
    assert_eq!(files.undo_plan().await, None);
    assert_eq!(undo_now(&files).await, None);

    // Changed before the prompt: this is what comes back, not the start.
    put(&root.join("src/main.rs"), "one\ntwo\nthree\n");
    files.checkpoint(4, 7).await;

    put(&root.join("src/main.rs"), "1\ntwo\nthree\n");
    fs::remove_file(root.join("run.sh")).unwrap();
    fs::remove_dir_all(root.join("docs")).unwrap();
    put(&root.join("new/deep/file.txt"), "n\n");
    put(&root.join(".hidden"), "H\n");

    let plan = files.undo_plan().await.unwrap();
    assert_eq!((plan.messages, plan.tag), (4, 7));
    assert_eq!(
        plan.files,
        vec![
            change(".hidden", ChangeKind::Modified),
            change("docs/old/notes.txt", ChangeKind::Deleted),
            change("new/deep/file.txt", ChangeKind::Added),
            change("run.sh", ChangeKind::Deleted),
            change("src/main.rs", ChangeKind::Modified),
        ]
    );
    assert!(plan.kept.is_empty());
    // Looking changes nothing.
    assert_eq!(text(&root.join("src/main.rs")), "1\ntwo\nthree\n");

    let undo = files.undo(plan.clone()).await.unwrap().unwrap();
    assert_eq!(undo.plan, plan);
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(text(&root.join("src/main.rs")), "one\ntwo\nthree\n");
    assert_eq!(text(&root.join("docs/old/notes.txt")), "notes\n");
    assert_eq!(text(&root.join(".hidden")), "h\n");
    assert!(!root.join("new/deep/file.txt").exists());
    let mode = fs::metadata(root.join("run.sh"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o755);

    // The checkpoint is used up.
    assert_eq!(files.undo_plan().await, None);
}

#[tokio::test]
async fn touched_ignored_and_git_files_are_left_alone() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(&root.join(".gitignore"), "target/\n");
    put(&root.join("a.txt"), "a\n");
    let files = watching(root).await;
    files.checkpoint(0, 0).await;

    // Touched, with the same text.
    put(&root.join("a.txt"), "a\n");
    put(&root.join("target/out.o"), "o\n");
    put(&root.join(".git/config"), "[core]\n");

    let undo = undo_now(&files).await.unwrap();
    assert!(undo.plan.files.is_empty(), "{:?}", undo.plan.files);
    assert!(root.join("target/out.o").exists());
    assert!(root.join(".git/config").exists());
}

#[tokio::test]
async fn undo_keeps_older_files_a_prompt_stopped_ignoring() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(&root.join(".gitignore"), ".env\n");
    put(&root.join(".env"), "SECRET=1\n");
    let files = watching(root).await;
    // Older than the checkpoint by more than a tick of the file clock.
    std::thread::sleep(Duration::from_millis(50));
    files.checkpoint(0, 0).await;

    put(&root.join(".gitignore"), "");
    put(&root.join("new.txt"), "n\n");

    let plan = files.undo_plan().await.unwrap();
    assert_eq!(
        plan.files,
        vec![
            change(".gitignore", ChangeKind::Modified),
            change("new.txt", ChangeKind::Added),
        ]
    );
    assert_eq!(
        plan.kept,
        vec![(PathBuf::from(".env"), "there before the prompt")]
    );
    let undo = undo_now(&files).await.unwrap();
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(text(&root.join(".env")), "SECRET=1\n");
    assert_eq!(text(&root.join(".gitignore")), ".env\n");
    assert!(!root.join("new.txt").exists());
}

#[tokio::test]
async fn undo_walks_back_one_prompt_at_a_time() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    put(&file, "start\n");
    let files = watching(dir.path()).await;

    files.checkpoint(0, 0).await;
    put(&file, "first\n");
    files.checkpoint(2, 0).await;
    put(&file, "second\n");

    assert!(undo_now(&files).await.unwrap().failed.is_empty());
    assert_eq!(text(&file), "first\n");
    assert!(undo_now(&files).await.unwrap().failed.is_empty());
    assert_eq!(text(&file), "start\n");
    assert_eq!(undo_now(&files).await, None);
}

#[tokio::test]
async fn checkpoints_of_prompts_sent_again_are_forgotten() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    put(&file, "start\n");
    let files = watching(dir.path()).await;

    files.checkpoint(0, 0).await;
    put(&file, "first\n");
    files.checkpoint(2, 0).await;
    put(&file, "second\n");
    // The second prompt is sent again, as `/retry` does.
    files.checkpoint(2, 0).await;
    put(&file, "second again\n");

    undo_now(&files).await.unwrap();
    assert_eq!(text(&file), "second\n");
    undo_now(&files).await.unwrap();
    assert_eq!(text(&file), "start\n");
    assert_eq!(undo_now(&files).await, None);

    // Forgetting one leaves the files alone.
    files.checkpoint(0, 0).await;
    put(&file, "kept\n");
    assert_eq!(files.last_checkpoint().await, Some((0, 0)));
    files.forget_checkpoints(false);
    assert_eq!(files.last_checkpoint().await, None);
    assert_eq!(undo_now(&files).await, None);
    assert_eq!(text(&file), "kept\n");

    // All of them, when the conversation is another one.
    files.checkpoint(0, 0).await;
    files.checkpoint(2, 0).await;
    files.forget_checkpoints(true);
    assert_eq!(undo_now(&files).await, None);
}

#[tokio::test]
async fn only_the_last_checkpoints_are_kept() {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.txt");
    put(&file, "0\n");
    let files = watching(dir.path()).await;
    for prompt in 1..=MAX_CHECKPOINTS + 2 {
        files.checkpoint(prompt, 0).await;
        put(&file, &format!("{prompt}\n"));
    }
    let mut undone = 0;
    while undo_now(&files).await.is_some() {
        undone += 1;
    }
    assert_eq!(undone, MAX_CHECKPOINTS);
    assert_eq!(text(&file), "2\n");
}

#[tokio::test]
async fn undo_leaves_what_it_cannot_put_back() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    fs::write(root.join("image.bin"), [0u8, 1, 2]).unwrap();
    put(&root.join("a.txt"), "a\n");
    let files = watching(root).await;
    files.checkpoint(0, 0).await;

    fs::write(root.join("image.bin"), [3u8, 0, 4, 5]).unwrap();
    // A binary file made since can be deleted, though.
    fs::write(root.join("new.bin"), [0u8]).unwrap();
    put(&root.join("a.txt"), "b\n");
    // Never followed.
    symlink("/etc/passwd", root.join("link")).unwrap();

    let undo = undo_now(&files).await.unwrap();
    assert_eq!(
        undo.plan.kept,
        vec![(PathBuf::from("image.bin"), "binary file")]
    );
    assert_eq!(
        undo.plan.files,
        vec![
            change("a.txt", ChangeKind::Modified),
            change("new.bin", ChangeKind::Added),
        ]
    );
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(fs::read(root.join("image.bin")).unwrap(), [3u8, 0, 4, 5]);
    assert!(!root.join("new.bin").exists());
    assert!(root.join("link").is_symlink());
    assert_eq!(text(&root.join("a.txt")), "a\n");
}

#[tokio::test]
async fn undo_follows_no_link_out_of_the_project() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("project");
    let outside = dir.path().join("outside");
    put(&root.join("sub/a.txt"), "inside\n");
    put(&root.join("b.txt"), "b\n");
    put(&root.join("gone/c.txt"), "c\n");
    put(&outside.join("a.txt"), "outside\n");
    put(&outside.join("secret"), "secret\n");
    put(&outside.join("c.txt"), "outside c\n");
    let files = watching(&root).await;
    files.checkpoint(0, 0).await;

    // As a command of the model could leave them: a folder and a file
    // replaced by links to the outside, a file deleted through a link.
    fs::remove_dir_all(root.join("sub")).unwrap();
    symlink(&outside, root.join("sub")).unwrap();
    fs::remove_file(root.join("b.txt")).unwrap();
    symlink(outside.join("secret"), root.join("b.txt")).unwrap();

    let undo = undo_now(&files).await.unwrap();
    // The folder is not gone through: its file cannot be made again.
    let failed: Vec<_> = undo.failed.iter().map(|(path, _)| path.clone()).collect();
    assert_eq!(failed, vec![PathBuf::from("sub/a.txt")]);
    assert_eq!(text(&outside.join("a.txt")), "outside\n");
    // The link is replaced by the file, what it names is left alone.
    assert_eq!(text(&outside.join("secret")), "secret\n");
    assert!(!root.join("b.txt").is_symlink());
    assert_eq!(text(&root.join("b.txt")), "b\n");

    // A file added since is not deleted through a link either.
    files.checkpoint(0, 0).await;
    put(&root.join("gone/new.txt"), "new\n");
    let moved = dir.path().join("moved");
    fs::rename(root.join("gone"), &moved).unwrap();
    put(&outside.join("new.txt"), "outside new\n");
    symlink(&outside, root.join("gone")).unwrap();
    undo_now(&files).await.unwrap();
    assert_eq!(text(&outside.join("new.txt")), "outside new\n");
    assert_eq!(text(&outside.join("c.txt")), "outside c\n");
}

#[tokio::test]
async fn undo_keeps_a_file_that_could_not_be_read() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let file = root.join("notes.txt");
    put(&file, "notes\n");
    fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
    if fs::read(&file).is_ok() {
        // Root reads any file.
        return;
    }
    let files = watching(root).await;
    files.checkpoint(0, 0).await;
    // Readable since the prompt: not a file it added.
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644)).unwrap();

    let plan = files.undo_plan().await.unwrap();
    assert!(plan.files.is_empty(), "{:?}", plan.files);
    assert_eq!(plan.kept, [(PathBuf::from("notes.txt"), "cannot be read")]);
    undo_now(&files).await.unwrap();
    assert_eq!(text(&file), "notes\n");
}

#[tokio::test]
async fn undo_puts_back_a_file_replaced_by_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(&root.join("a"), "text\n");
    let files = watching(root).await;
    files.checkpoint(0, 0).await;
    fs::remove_file(root.join("a")).unwrap();
    put(&root.join("a/deep/inner.txt"), "x\n");
    fs::create_dir(root.join("a/empty")).unwrap();

    let undo = undo_now(&files).await.unwrap();
    assert!(undo.failed.is_empty(), "{:?}", undo.failed);
    assert_eq!(text(&root.join("a")), "text\n");
}

#[tokio::test]
async fn undo_does_only_the_plan_that_was_shown() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    put(&root.join("a.txt"), "a\n");
    let files = watching(root).await;
    files.checkpoint(0, 0).await;
    put(&root.join("a.txt"), "changed\n");
    let shown = files.undo_plan().await.unwrap();

    // Changed while the user was asked: not theirs to lose unseen.
    put(&root.join("new.txt"), "n\n");
    let now = files.undo(shown.clone()).await.unwrap().unwrap_err();
    assert_ne!(now, shown);
    assert_eq!(text(&root.join("a.txt")), "changed\n");
    assert!(root.join("new.txt").exists());

    // The checkpoint is still there for the plan as it is now.
    let undo = files.undo(now.clone()).await.unwrap().unwrap();
    assert_eq!(undo.plan, now);
    assert_eq!(text(&root.join("a.txt")), "a\n");
    assert!(!root.join("new.txt").exists());
}
