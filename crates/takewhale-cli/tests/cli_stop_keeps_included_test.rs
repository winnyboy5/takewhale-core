// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! `--skip` and `--abort` of a stopped step must not delete or drop a file the
//! step did not write, even when it was added during the stop.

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

fn save(dir: &Path, name: &str, content: &str) {
    fs::write(dir.join(name), content).unwrap();
    ok(dir, &["add", name]);
    ok(dir, &["commit", "-m", &format!("{name} {content}")]);
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

/// `feature` and `main` both changed `c.txt`; `main` also changed `v.txt`.
/// Left on `branch`.
fn diverged(branch: &str) -> TempDir {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    save(d, "c.txt", "base");
    save(d, "u.txt", "u0");
    save(d, "v.txt", "v0");
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    save(d, "c.txt", "feature");
    ok(d, &["branch", "switch", "main"]);
    save(d, "c.txt", "main");
    save(d, "v.txt", "v-main");
    ok(d, &["branch", "switch", branch]);
    t
}

/// `c.txt` went 1, 2, 3; reverting the middle version conflicts.
fn revert_stopped() -> TempDir {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    save(d, "c.txt", "1");
    save(d, "u.txt", "u0");
    save(d, "c.txt", "2");
    save(d, "c.txt", "3");
    assert!(!run(d, &["revert", "HEAD~1"]).status.success());
    assert!(d.join(".takewhale/REVERT_STATE").exists());
    t
}

fn include_unrelated(d: &Path) {
    fs::write(d.join("new.txt"), "brand new").unwrap();
    fs::write(d.join("u.txt"), "u-edited").unwrap();
    ok(d, &["add", "new.txt", "u.txt"]);
}

fn assert_kept(d: &Path) {
    assert_eq!(read(d, "new.txt"), "brand new");
    assert_eq!(read(d, "u.txt"), "u-edited");
    let status = ok(d, &["status", "--porcelain"]);
    for (mark, name) in [('A', "new.txt"), ('M', "u.txt")] {
        assert!(
            status
                .lines()
                .any(|l| l.starts_with(mark) && l.ends_with(name)),
            "{name} is no longer included: {status}"
        );
    }
}

fn rebase_stopped() -> TempDir {
    let t = diverged("feature");
    assert!(!run(t.path(), &["rebase", "main"]).status.success());
    assert!(t.path().join(".takewhale/MERGE_HEAD").exists());
    t
}

fn cherry_pick_stopped() -> TempDir {
    let t = diverged("main");
    assert!(!run(t.path(), &["cherry-pick", "feature"]).status.success());
    assert!(t.path().join(".takewhale/CHERRY_PICK_STATE").exists());
    t
}

#[test]
fn rebase_abort_keeps_included_files() {
    let t = rebase_stopped();
    include_unrelated(t.path());
    ok(t.path(), &["rebase", "--abort"]);
    assert_eq!(read(t.path(), "c.txt"), "feature");
    assert_kept(t.path());
}

#[test]
fn rebase_skip_keeps_included_files() {
    let t = rebase_stopped();
    include_unrelated(t.path());
    ok(t.path(), &["rebase", "--skip"]);
    assert_eq!(read(t.path(), "c.txt"), "main");
    assert_kept(t.path());
}

/// Going back would write `v.txt`, so abort must refuse, not overwrite it.
#[test]
fn rebase_abort_refuses_over_an_included_file_it_would_rewrite() {
    let t = rebase_stopped();
    fs::write(t.path().join("v.txt"), "mine").unwrap();
    ok(t.path(), &["add", "v.txt"]);
    assert!(!run(t.path(), &["rebase", "--abort"]).status.success());
    assert_eq!(read(t.path(), "v.txt"), "mine");
    assert!(t.path().join(".takewhale/MERGE_HEAD").exists());
}

/// A later version still to be replayed writes `w.txt`.
#[test]
fn rebase_skip_refuses_when_a_later_version_writes_an_included_file() {
    let t = diverged("feature");
    let d = t.path();
    save(d, "w.txt", "w-feature");
    assert!(!run(d, &["rebase", "main"]).status.success());
    fs::write(d.join("w.txt"), "mine").unwrap();
    ok(d, &["add", "w.txt"]);
    assert!(!run(d, &["rebase", "--skip"]).status.success());
    assert_eq!(read(d, "w.txt"), "mine");
    assert!(d.join(".takewhale/MERGE_HEAD").exists());
}

/// `-s theirs` also undoes what only we changed; abort must bring that back.
#[test]
fn abort_of_a_theirs_merge_restores_files_only_we_changed() {
    let t = diverged("main");
    let d = t.path();
    ok(d, &["merge", "-s", "theirs", "--no-commit", "feature"]);
    assert_eq!(read(d, "v.txt"), "v0");
    ok(d, &["merge", "--abort"]);
    assert_eq!(read(d, "v.txt"), "v-main");
    assert_eq!(read(d, "c.txt"), "main");
}

/// The person removes a file only we have, lists that, then writes a new file
/// there without listing it.
#[test]
fn merge_abort_keeps_a_new_file_at_a_listed_deletion() {
    let t = diverged("main");
    let d = t.path();
    save(d, "ours.txt", "ours");
    assert!(!run(d, &["merge", "feature"]).status.success());
    fs::remove_file(d.join("ours.txt")).unwrap();
    ok(d, &["add", "ours.txt"]);
    fs::write(d.join("ours.txt"), "brand new").unwrap();
    run(d, &["merge", "--abort"]);
    assert_eq!(read(d, "ours.txt"), "brand new");
}

#[test]
fn cherry_pick_abort_keeps_included_files() {
    let t = cherry_pick_stopped();
    include_unrelated(t.path());
    ok(t.path(), &["cherry-pick", "--abort"]);
    assert_eq!(read(t.path(), "c.txt"), "main");
    assert_kept(t.path());
}

#[test]
fn cherry_pick_skip_keeps_included_files() {
    let t = cherry_pick_stopped();
    include_unrelated(t.path());
    ok(t.path(), &["cherry-pick", "--skip"]);
    assert_eq!(read(t.path(), "c.txt"), "main");
    assert_kept(t.path());
}

#[test]
fn merge_abort_keeps_included_files() {
    let t = diverged("main");
    assert!(!run(t.path(), &["merge", "feature"]).status.success());
    assert!(t.path().join(".takewhale/MERGE_HEAD").exists());
    include_unrelated(t.path());
    ok(t.path(), &["merge", "--abort"]);
    assert_eq!(read(t.path(), "c.txt"), "main");
    assert_kept(t.path());
}

#[test]
fn revert_abort_keeps_included_files() {
    let t = revert_stopped();
    include_unrelated(t.path());
    ok(t.path(), &["revert", "--abort"]);
    assert_eq!(read(t.path(), "c.txt"), "3");
    assert_kept(t.path());
}

#[test]
fn revert_skip_keeps_included_files() {
    let t = revert_stopped();
    include_unrelated(t.path());
    ok(t.path(), &["revert", "--skip"]);
    assert_eq!(read(t.path(), "c.txt"), "3");
    assert_kept(t.path());
}

// ---- state saved before the apply, and MERGE_MODE ----

/// A `MERGE_MODE` left behind means the apply did not finish.
fn continue_refuses_half_written(t: &TempDir, command: &str) {
    let d = t.path();
    fs::write(d.join("c.txt"), "resolved").unwrap();
    ok(d, &["add", "c.txt"]);
    fs::write(d.join(".takewhale/MERGE_MODE"), "writing\n").unwrap();
    let head = ok(d, &["log", "--oneline"]);
    assert!(!run(d, &[command, "--continue"]).status.success());
    assert_eq!(ok(d, &["log", "--oneline"]), head);
}

#[test]
fn cherry_pick_continue_refuses_a_half_written_apply() {
    continue_refuses_half_written(&cherry_pick_stopped(), "cherry-pick");
}

#[test]
fn revert_continue_refuses_a_half_written_apply() {
    continue_refuses_half_written(&revert_stopped(), "revert");
}

/// The apply fails on `z/new.txt` (an untracked file `z` is in the way) after
/// it wrote its merge files: `--abort` must still know what was running.
#[test]
fn a_failed_cherry_pick_apply_can_be_aborted() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    save(d, "c.txt", "base");
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    fs::create_dir(d.join("z")).unwrap();
    fs::write(d.join("z/new.txt"), "n").unwrap();
    fs::write(d.join("c.txt"), "feature").unwrap();
    ok(d, &["add", "c.txt", "z/new.txt"]);
    ok(d, &["commit", "-m", "both"]);
    ok(d, &["branch", "switch", "main"]);
    save(d, "c.txt", "main");
    let _ = fs::remove_dir(d.join("z"));
    fs::write(d.join("z"), "in the way").unwrap();

    assert!(!run(d, &["cherry-pick", "feature"]).status.success());
    assert!(
        d.join(".takewhale/MERGE_HEAD").exists(),
        "apply not reached"
    );

    fs::remove_file(d.join("z")).unwrap();
    ok(d, &["cherry-pick", "--abort"]);
    assert_eq!(read(d, "c.txt"), "main");
    assert!(!d.join(".takewhale/MERGE_HEAD").exists());
}

#[test]
fn a_failed_revert_apply_can_be_aborted() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    fs::create_dir(d.join("z")).unwrap();
    fs::write(d.join("z/x.txt"), "x").unwrap();
    fs::write(d.join("c.txt"), "1").unwrap();
    ok(d, &["add", "c.txt", "z/x.txt"]);
    ok(d, &["commit", "-m", "first"]);
    fs::remove_file(d.join("z/x.txt")).unwrap();
    fs::write(d.join("c.txt"), "2").unwrap();
    ok(d, &["add", "-A"]);
    ok(d, &["commit", "-m", "second"]);
    save(d, "c.txt", "3");
    let _ = fs::remove_dir(d.join("z"));
    fs::write(d.join("z"), "in the way").unwrap();

    assert!(!run(d, &["revert", "HEAD~1"]).status.success());
    assert!(
        d.join(".takewhale/MERGE_HEAD").exists(),
        "apply not reached"
    );

    fs::remove_file(d.join("z")).unwrap();
    ok(d, &["revert", "--abort"]);
    assert_eq!(read(d, "c.txt"), "3");
    assert!(!d.join(".takewhale/MERGE_HEAD").exists());
}

// ---- a merge that saves itself, stopped part-way ----

/// `feature` changes `c.txt` and adds `z/new.txt`; an untracked file `z` stops
/// the merge while it writes. Ends on `main`, diverged.
fn blocked_merge_repo() -> TempDir {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    save(d, "c.txt", "base");
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    fs::create_dir(d.join("z")).unwrap();
    fs::write(d.join("z/new.txt"), "n").unwrap();
    fs::write(d.join("c.txt"), "feature").unwrap();
    ok(d, &["add", "c.txt", "z/new.txt"]);
    ok(d, &["commit", "-m", "both"]);
    ok(d, &["branch", "switch", "main"]);
    save(d, "v.txt", "v-main");
    let _ = fs::remove_dir(d.join("z"));
    fs::write(d.join("z"), "in the way").unwrap();
    t
}

fn a_half_written_merge_can_only_be_aborted(args: &[&str]) {
    let t = blocked_merge_repo();
    let d = t.path();
    let head = ok(d, &["log", "--oneline"]);
    assert!(!run(d, args).status.success());
    assert!(
        d.join(".takewhale/MERGE_HEAD").exists(),
        "no merge state after a failed write"
    );
    assert!(!run(d, &["commit", "-m", "half"]).status.success());
    ok(d, &["merge", "--abort"]);
    assert_eq!(read(d, "c.txt"), "base");
    assert_eq!(read(d, "v.txt"), "v-main");
    assert_eq!(read(d, "z"), "in the way");
    assert_eq!(ok(d, &["log", "--oneline"]), head);
    assert!(!d.join(".takewhale/MERGE_HEAD").exists());
}

#[test]
fn a_failed_merge_can_be_aborted() {
    a_half_written_merge_can_only_be_aborted(&["merge", "feature"]);
}

#[test]
fn a_failed_squash_merge_can_be_aborted() {
    a_half_written_merge_can_only_be_aborted(&["merge", "--squash", "feature"]);
}

/// Stopped between the branch move and the removal of the merge files.
#[test]
fn abort_after_the_branch_moved_only_clears_the_state() {
    let t = diverged("main");
    let d = t.path();
    let before = read(d, ".takewhale/refs/heads/main");
    let theirs = read(d, ".takewhale/refs/heads/feature");
    ok(d, &["merge", "-s", "theirs", "feature"]);
    let after = read(d, ".takewhale/refs/heads/main");
    let merged = read(d, "c.txt");
    for (name, text) in [
        ("MERGE_MODE", "writing\n"),
        ("MERGE_HEAD", theirs.trim()),
        ("ORIG_HEAD", before.trim()),
    ] {
        fs::write(d.join(".takewhale").join(name), text).unwrap();
    }
    ok(d, &["merge", "--abort"]);
    assert_eq!(read(d, "c.txt"), merged);
    assert_eq!(read(d, ".takewhale/refs/heads/main"), after);
    assert!(!d.join(".takewhale/MERGE_HEAD").exists());
}

/// A state file that cannot be written after `MERGE_MODE` (full disk): no
/// merge file may stay, or `--continue` would be blocked for good.
#[test]
fn a_failed_state_write_leaves_no_merge_files() {
    let t = diverged("main");
    let d = t.path();
    fs::create_dir(d.join(".takewhale/MERGE_MSG")).unwrap();
    assert!(!run(d, &["cherry-pick", "feature"]).status.success());
    assert!(!d.join(".takewhale/MERGE_MODE").exists());
    assert!(!d.join(".takewhale/MERGE_HEAD").exists());
    assert_eq!(read(d, "c.txt"), "main");
}

/// Stopped after it removed the files their side deleted, before the branch
/// moved. Deletions come after every write, so the state is set up by hand.
#[test]
fn merge_abort_brings_back_a_file_the_merge_had_deleted() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    save(d, "c.txt", "base");
    save(d, "gone.txt", "kept bytes");
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    fs::remove_file(d.join("gone.txt")).unwrap();
    ok(d, &["add", "--all"]);
    ok(d, &["commit", "-m", "delete gone.txt"]);
    ok(d, &["branch", "switch", "main"]);
    save(d, "v.txt", "v-main");
    let ours = read(d, ".takewhale/refs/heads/main");
    let theirs = read(d, ".takewhale/refs/heads/feature");
    for (name, text) in [
        ("MERGE_MODE", "writing\n"),
        ("MERGE_HEAD", theirs.trim()),
        ("MERGE_MSG", "merge\n"),
        ("ORIG_HEAD", ours.trim()),
    ] {
        fs::write(d.join(".takewhale").join(name), text).unwrap();
    }
    fs::remove_file(d.join("gone.txt")).unwrap();
    ok(d, &["merge", "--abort"]);
    assert_eq!(read(d, "gone.txt"), "kept bytes");
    assert_eq!(read(d, "v.txt"), "v-main");
    assert_eq!(ok(d, &["status", "--porcelain"]).trim(), "");
}
