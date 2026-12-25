// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! C4 (`reset` with several words), C11 (interrupted `sparse-checkout`), C13
//! (`merge --squash --no-commit` on a fast-forward), G5 (`commit --include`).

#![allow(clippy::unwrap_used)]

use std::fs;
use std::path::Path;
use std::process::{Command, Output, Stdio};
use tempfile::TempDir;

fn run(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_takewhale"))
        .args(args)
        .current_dir(dir)
        .stdin(Stdio::null())
        .env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .output()
        .unwrap()
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    assert!(
        out.status.success(),
        "{args:?}: {}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn write(dir: &Path, name: &str, content: &str) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, content).unwrap();
}

fn repo(files: &[&str]) -> TempDir {
    let t = TempDir::new().unwrap();
    ok(t.path(), &["init", "-q"]);
    for name in files {
        write(t.path(), name, name);
    }
    ok(t.path(), &["add", "-A"]);
    ok(t.path(), &["commit", "-m", "first"]);
    t
}

fn status(dir: &Path) -> String {
    ok(dir, &["status", "--porcelain"])
}

fn included(dir: &Path) -> usize {
    status(dir)
        .lines()
        .filter(|l| l.starts_with(['A', 'M', 'D']))
        .count()
}

fn versions(dir: &Path) -> usize {
    ok(dir, &["log", "--oneline"]).lines().count()
}

// ---- C4 ----

#[test]
fn reset_with_several_files_takes_all_of_them_off_the_list() {
    let t = repo(&["first.txt"]);
    for name in ["a", "b", "c"] {
        write(t.path(), name, "new");
    }
    ok(t.path(), &["add", "a", "b", "c"]);
    ok(t.path(), &["reset", "a", "b", "c"]);
    assert_eq!(included(t.path()), 0, "{}", status(t.path()));
}

#[test]
fn reset_with_a_wrong_first_word_changes_nothing() {
    let t = repo(&["first.txt"]);
    write(t.path(), "a", "new");
    ok(t.path(), &["add", "a"]);
    assert!(!run(t.path(), &["reset", "nosuch", "a"]).status.success());
    assert_eq!(included(t.path()), 1, "{}", status(t.path()));
}

#[test]
fn reset_of_files_from_another_version_is_refused() {
    let t = repo(&["first.txt"]);
    write(t.path(), "first.txt", "second");
    ok(t.path(), &["add", "first.txt"]);
    ok(t.path(), &["commit", "-m", "second"]);
    write(t.path(), "a", "new");
    ok(t.path(), &["add", "a"]);
    assert!(!run(t.path(), &["reset", "HEAD~1", "a"]).status.success());
    assert_eq!(included(t.path()), 1, "{}", status(t.path()));
    ok(t.path(), &["reset", "HEAD", "a"]);
    assert_eq!(included(t.path()), 0);
}

#[test]
fn reset_counts_a_deleted_tracked_file_as_a_file() {
    let t = repo(&["gone.txt"]);
    fs::remove_file(t.path().join("gone.txt")).unwrap();
    write(t.path(), "a", "new");
    ok(t.path(), &["add", "a"]);
    ok(t.path(), &["reset", "gone.txt", "a"]);
    assert_eq!(included(t.path()), 0, "{}", status(t.path()));
}

// ---- G5 ----

#[test]
fn commit_include_takes_a_folder_and_a_deleted_file() {
    let t = repo(&["gone.txt", "stays.txt"]);
    write(t.path(), "art/one.txt", "1");
    write(t.path(), "art/two.txt", "2");
    fs::remove_file(t.path().join("gone.txt")).unwrap();
    ok(
        t.path(),
        &[
            "commit",
            "-m",
            "x",
            "--include",
            "art",
            "--include",
            "gone.txt",
        ],
    );
    let files = ok(t.path(), &["ls-files"]);
    assert!(
        files.contains("one.txt") && files.contains("two.txt"),
        "{files}"
    );
    assert!(!files.contains("gone.txt"), "{files}");
}

#[test]
fn commit_include_with_a_typing_error_includes_nothing() {
    let t = repo(&["first.txt"]);
    write(t.path(), "real.txt", "r");
    let out = run(
        t.path(),
        &[
            "commit",
            "-m",
            "x",
            "--include",
            "real.txt",
            "--include",
            "rael.txt",
        ],
    );
    assert!(!out.status.success());
    assert_eq!(versions(t.path()), 1);
    assert_eq!(included(t.path()), 0, "{}", status(t.path()));
}

#[test]
fn commit_include_keeps_a_tracked_file_that_is_also_ignored() {
    let t = repo(&["kept.log"]);
    write(t.path(), ".takewhaleignore", "*.log\n");
    write(t.path(), "kept.log", "changed");
    ok(t.path(), &["commit", "-m", "x", "--include", "kept.log"]);
    assert_eq!(versions(t.path()), 2);
    let disk = || std::fs::read_to_string(t.path().join("kept.log")).unwrap();
    assert_eq!(disk(), "changed");
    // Not `status`: it shows a tracked file that a rule matches as deleted.
    write(t.path(), "kept.log", "scratch");
    ok(
        t.path(),
        &["restore", "--yes", "--source", "HEAD", "--", "kept.log"],
    );
    assert_eq!(disk(), "changed");
}

#[test]
fn commit_include_of_an_ignored_new_file_names_the_rule() {
    let t = repo(&["first.txt"]);
    write(t.path(), ".takewhaleignore", "*.log\n");
    write(t.path(), "real.txt", "r");
    write(t.path(), "new.log", "n");
    let out = run(
        t.path(),
        &[
            "commit",
            "-m",
            "x",
            "--include",
            "real.txt",
            "--include",
            "new.log",
        ],
    );
    assert!(!out.status.success());
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(err.contains("*.log"), "{err}");
    assert_eq!(versions(t.path()), 1);
    assert_eq!(included(t.path()), 0, "{}", status(t.path()));
}

// ---- C13 ----

#[test]
fn squash_no_commit_on_a_fast_forward_saves_no_version() {
    let t = repo(&["first.txt"]);
    let d = t.path();
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    write(d, "f.txt", "f");
    ok(d, &["add", "f.txt"]);
    ok(d, &["commit", "-m", "on feature"]);
    ok(d, &["branch", "switch", "main"]);

    ok(d, &["merge", "--squash", "--no-commit", "feature"]);
    assert_eq!(versions(d), 1);
    assert_eq!(included(d), 1, "{}", status(d));
    assert!(!d.join(".takewhale/MERGE_HEAD").exists());

    ok(d, &["commit", "-m", "squashed"]);
    assert_eq!(versions(d), 2);
}

// ---- C11 ----

const TREE: &[&str] = &["keep/k.txt", "other/a.txt", "other/b.txt", "z/f.txt"];

fn assert_nothing_deleted(dir: &Path) {
    let s = status(dir);
    assert!(
        !s.lines()
            .any(|l| l.starts_with("D ") || l.starts_with(" D")),
        "{s}"
    );
}

/// An untracked file `z` sits where the folder `z/` has to come back.
fn interrupted(restore: &[&str]) {
    let t = repo(TREE);
    let d = t.path();
    ok(d, &["sparse-checkout", "set", "keep"]);
    let _ = fs::remove_dir(d.join("z"));
    write(d, "z", "in the way");

    assert!(
        !run(d, restore).status.success(),
        "{restore:?} did not fail"
    );
    assert_nothing_deleted(d);

    fs::remove_file(d.join("z")).unwrap();
    ok(d, restore);
    for name in TREE {
        assert!(d.join(name).is_file(), "{name} not restored");
    }
}

#[test]
fn an_interrupted_disable_deletes_nothing_and_can_be_repeated() {
    interrupted(&["sparse-checkout", "disable"]);
}

#[test]
fn an_interrupted_set_deletes_nothing_and_can_be_repeated() {
    interrupted(&["sparse-checkout", "set", "keep", "other", "z"]);
}

#[test]
fn a_repeated_set_removes_unchanged_leftovers_only() {
    let t = repo(TREE);
    let d = t.path();
    ok(d, &["sparse-checkout", "set", "keep"]);
    // What a removal that stopped half-way leaves, plus the person's own edit.
    write(d, "other/a.txt", "other/a.txt");
    write(d, "other/b.txt", "my edit");
    ok(d, &["sparse-checkout", "set", "keep"]);
    assert!(!d.join("other/a.txt").exists());
    assert_eq!(
        fs::read_to_string(d.join("other/b.txt")).unwrap(),
        "my edit"
    );
}

// ---- leftover temporary files of an interrupted write ----

const LEFTOVER: &str = "sub/f9.bin.22688.ThreadId(2).8.mgtmp";

#[test]
fn a_leftover_temp_file_is_never_included() {
    let t = repo(&["first.txt"]);
    let d = t.path();
    write(d, LEFTOVER, "partial");
    assert_eq!(status(d).trim(), "");
    write(d, "sub/x.mgtmp", "mine");
    write(d, "sub/x.1.mgtmp", "mine too");
    ok(d, &["add", "--all"]);
    ok(d, &["commit", "-m", "second"]);
    let files = ok(d, &["ls-files"]);
    assert!(files.contains("x.mgtmp"), "{files}");
    assert!(files.contains("x.1.mgtmp"), "{files}");
    assert!(!files.contains("ThreadId"), "{files}");
    assert!(d.join(LEFTOVER).exists());
}

#[test]
fn a_saved_file_of_that_name_stays_a_normal_file() {
    let t = repo(&["first.txt"]);
    let d = t.path();
    write(d, LEFTOVER, "old");
    ok(d, &["add", "--force", LEFTOVER]);
    ok(d, &["commit", "-m", "second"]);
    assert_eq!(status(d).trim(), "");
    write(d, LEFTOVER, "changed");
    assert!(status(d).starts_with(['M', ' ']), "{}", status(d));
    assert!(!status(d).contains('D'), "{}", status(d));
    ok(d, &["add", "--all"]);
    assert_eq!(included(d), 1, "{}", status(d));
}

#[test]
fn switch_does_not_write_over_an_untracked_file_of_that_name() {
    let t = repo(&["first.txt"]);
    let d = t.path();
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    write(d, LEFTOVER, "saved on feature");
    ok(d, &["add", "--force", LEFTOVER]);
    ok(d, &["commit", "-m", "second"]);
    ok(d, &["branch", "switch", "main"]);
    write(d, LEFTOVER, "other bytes");
    assert!(!run(d, &["branch", "switch", "feature"]).status.success());
    assert_eq!(
        std::fs::read_to_string(d.join(LEFTOVER)).unwrap(),
        "other bytes"
    );
}

#[test]
fn diff_lists_an_included_file_of_that_name() {
    let t = repo(&["first.txt"]);
    let d = t.path();
    write(d, LEFTOVER, "partial");
    ok(d, &["add", "--force", LEFTOVER]);
    let out = ok(d, &["diff"]);
    assert!(out.contains("ThreadId"), "{out}");
}
