// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! `stash` must not lose, remove or silently replace work.
//! Tests named `guard_*` also pass on the code before these fixes.

use assert_cmd::Command;
use std::fs;
use std::path::Path;
use std::process::Output;
use tempfile::TempDir;

#[allow(deprecated)]
fn run(dir: &Path, args: &[&str]) -> Output {
    Command::cargo_bin("takewhale")
        .unwrap()
        .env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .args(args)
        .current_dir(dir)
        .output()
        .unwrap()
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    assert!(out.status.success(), "{args:?}: {}", text(&out));
    text(&out)
}

fn refused(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    assert!(!out.status.success(), "{args:?} succeeded: {}", text(&out));
    text(&out)
}

fn write(dir: &Path, rel: &str, content: &str) {
    let full = dir.join(rel);
    fs::create_dir_all(full.parent().unwrap()).unwrap();
    fs::write(full, content).unwrap();
}

fn read(dir: &Path, rel: &str) -> Option<String> {
    fs::read_to_string(dir.join(rel)).ok()
}

fn commit(dir: &Path, files: &[(&str, &str)]) {
    for (rel, content) in files {
        write(dir, rel, content);
        ok(dir, &["add", rel]);
    }
    ok(dir, &["commit", "-m", "c"]);
}

fn repo(files: &[(&str, &str)]) -> TempDir {
    let t = TempDir::new().unwrap();
    ok(t.path(), &["init", "-q"]);
    commit(t.path(), files);
    t
}

fn no_stashes(dir: &Path) -> bool {
    ok(dir, &["stash", "list"]).contains("No stashes found")
}

/// A folder link (a junction on Windows); `false` when it cannot be made.
fn link_dir(target: &Path, link: &Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
    #[cfg(windows)]
    {
        std::process::Command::new("cmd")
            .args(["/C", "mklink", "/J"])
            .args([link, target])
            .output()
            .is_ok_and(|o| o.status.success())
    }
}

#[test]
fn deletions_only_are_stashed_and_applied() {
    let t = repo(&[("a.txt", "a"), ("sub/b.txt", "b"), ("keep.txt", "k")]);
    let d = t.path();
    fs::remove_file(d.join("a.txt")).unwrap();
    fs::remove_file(d.join("sub/b.txt")).unwrap();

    ok(d, &["stash", "push"]);
    assert_eq!(read(d, "a.txt").as_deref(), Some("a"));
    assert_eq!(read(d, "sub/b.txt").as_deref(), Some("b"));

    ok(d, &["stash", "pop"]);
    assert_eq!(read(d, "a.txt"), None);
    assert_eq!(read(d, "sub/b.txt"), None);
    assert_eq!(read(d, "keep.txt").as_deref(), Some("k"));
}

#[test]
fn deletions_mixed_with_edits_round_trip() {
    let t = repo(&[("a.txt", "a"), ("b.txt", "b")]);
    let d = t.path();
    fs::remove_file(d.join("a.txt")).unwrap();
    write(d, "b.txt", "edited");
    write(d, "new.txt", "new");

    ok(d, &["stash", "push"]);
    assert_eq!(read(d, "a.txt").as_deref(), Some("a"));
    assert_eq!(read(d, "b.txt").as_deref(), Some("b"));
    assert_eq!(read(d, "new.txt"), None);

    ok(d, &["stash", "pop"]);
    assert_eq!(read(d, "a.txt"), None);
    assert_eq!(read(d, "b.txt").as_deref(), Some("edited"));
    assert_eq!(read(d, "new.txt").as_deref(), Some("new"));
}

#[test]
fn staged_deletion_round_trips() {
    let t = repo(&[("a.txt", "a"), ("b.txt", "b")]);
    let d = t.path();
    fs::remove_file(d.join("a.txt")).unwrap();
    ok(d, &["add", "a.txt"]);

    ok(d, &["stash", "push"]);
    assert_eq!(read(d, "a.txt").as_deref(), Some("a"));

    ok(d, &["stash", "pop", "--index"]);
    assert_eq!(read(d, "a.txt"), None);
    ok(d, &["commit", "-m", "removed"]);
    refused(d, &["restore", "--yes", "a.txt"]);
}

#[test]
fn guard_sparse_hidden_files_are_not_deletions() {
    let t = repo(&[("in/x.txt", "x"), ("out/y.txt", "y")]);
    let d = t.path();
    ok(d, &["sparse-checkout", "set", "in"]);
    assert_eq!(read(d, "out/y.txt"), None);

    ok(d, &["stash", "push"]);
    assert!(no_stashes(d));
}

#[test]
fn ignored_file_stays_on_disk_and_out_of_the_stash() {
    let t = repo(&[(".takewhaleignore", "*.cache\n"), ("a.txt", "a")]);
    let d = t.path();
    write(d, "renders/frame.cache", "cached");
    write(d, "a.txt", "edited");

    ok(d, &["stash", "push"]);
    assert_eq!(read(d, "renders/frame.cache").as_deref(), Some("cached"));

    // Not in the stash: a later version of it is not at risk.
    write(d, "renders/frame.cache", "rendered again");
    ok(d, &["stash", "pop"]);
    assert_eq!(
        read(d, "renders/frame.cache").as_deref(),
        Some("rendered again")
    );
    assert_eq!(read(d, "a.txt").as_deref(), Some("edited"));
}

#[test]
fn guard_untracked_file_outside_the_given_paths_stays() {
    let t = repo(&[("a.txt", "a")]);
    let d = t.path();
    write(d, "a.txt", "edited");
    write(d, "other.txt", "other");

    ok(d, &["stash", "push", "a.txt"]);
    assert_eq!(read(d, "a.txt").as_deref(), Some("a"));
    assert_eq!(read(d, "other.txt").as_deref(), Some("other"));
}

#[test]
fn newer_committed_file_is_refused_until_forced() {
    let t = repo(&[("a.txt", "v1")]);
    let d = t.path();
    write(d, "a.txt", "mine");
    ok(d, &["stash", "push"]);
    commit(d, &[("a.txt", "theirs")]);

    refused(d, &["stash", "pop"]);
    assert_eq!(read(d, "a.txt").as_deref(), Some("theirs"));
    assert!(!no_stashes(d));

    ok(d, &["stash", "pop", "--force"]);
    assert_eq!(read(d, "a.txt").as_deref(), Some("mine"));
    assert!(no_stashes(d));
}

#[test]
fn newer_committed_file_is_not_deleted_until_forced() {
    let t = repo(&[("a.txt", "v1")]);
    let d = t.path();
    fs::remove_file(d.join("a.txt")).unwrap();
    ok(d, &["stash", "push"]);
    commit(d, &[("a.txt", "theirs")]);

    refused(d, &["stash", "apply"]);
    assert_eq!(read(d, "a.txt").as_deref(), Some("theirs"));

    ok(d, &["stash", "apply", "--force"]);
    assert_eq!(read(d, "a.txt"), None);
}

#[test]
fn damaged_list_is_named_and_never_overwritten() {
    let t = repo(&[("a.txt", "a")]);
    let d = t.path();
    let list = d.join(".takewhale/STASH_LIST");
    fs::write(&list, "[{").unwrap();
    write(d, "a.txt", "edited");

    for args in [
        &["stash", "list"][..],
        &["stash", "push"],
        &["stash", "drop"],
        &["stash", "pop"],
        &["stash", "clear", "--yes"],
    ] {
        let out = refused(d, args);
        assert!(out.contains("STASH_LIST"), "{args:?}: {out}");
        assert_eq!(fs::read_to_string(&list).unwrap(), "[{", "{args:?}");
        assert_eq!(read(d, "a.txt").as_deref(), Some("edited"), "{args:?}");
    }
}

#[test]
fn restore_delete_new_refuses_to_delete_through_a_link() {
    let t = repo(&[("a.txt", "a")]);
    let d = t.path();
    write(d, "real/new.txt", "mine");
    if !link_dir(&d.join("real"), &d.join("alias")) {
        return;
    }

    refused(d, &["restore", "--delete-new", "--yes", "alias/new.txt"]);
    assert_eq!(read(d, "real/new.txt").as_deref(), Some("mine"));
}

#[test]
fn partial_push_refuses_to_delete_through_a_link() {
    let t = repo(&[("a.txt", "a")]);
    let d = t.path();
    let outside = TempDir::new().unwrap();
    write(outside.path(), "new.txt", "outside");
    if !link_dir(outside.path(), &d.join("alias")) {
        return;
    }

    refused(d, &["stash", "push", "alias/new.txt"]);
    assert_eq!(read(outside.path(), "new.txt").as_deref(), Some("outside"));
    assert!(no_stashes(d));
}

#[test]
fn file_replaced_by_a_folder_round_trips() {
    let t = repo(&[("a", "file")]);
    let d = t.path();
    fs::remove_file(d.join("a")).unwrap();
    write(d, "a/b.txt", "in folder");

    ok(d, &["stash", "push"]);
    assert_eq!(read(d, "a").as_deref(), Some("file"));

    ok(d, &["stash", "pop"]);
    assert_eq!(read(d, "a/b.txt").as_deref(), Some("in folder"));
}

#[test]
fn folder_replaced_by_a_file_round_trips() {
    let t = repo(&[("d/x.txt", "x")]);
    let d = t.path();
    fs::remove_dir_all(d.join("d")).unwrap();
    write(d, "d", "now a file");

    ok(d, &["stash", "push"]);
    assert_eq!(read(d, "d/x.txt").as_deref(), Some("x"));

    ok(d, &["stash", "pop"]);
    assert_eq!(read(d, "d").as_deref(), Some("now a file"));
}

#[test]
fn guard_failed_pop_keeps_the_stash_entry() {
    let t = repo(&[("a.txt", "a")]);
    let d = t.path();
    write(d, "n", "stashed");
    ok(d, &["stash", "push"]);
    write(d, "n/keep.txt", "in the way");

    refused(d, &["stash", "pop"]);
    assert_eq!(read(d, "n/keep.txt").as_deref(), Some("in the way"));
    assert!(!no_stashes(d));
}

/// `a.txt` (tracked) and `n.txt` (new), each staged and then edited again.
fn staged_then_edited(push: &[&str]) {
    let t = repo(&[("a.txt", "v1")]);
    let d = t.path();
    write(d, "a.txt", "staged");
    write(d, "n.txt", "new staged");
    ok(d, &["add", "a.txt", "n.txt"]);
    write(d, "a.txt", "edited");
    write(d, "n.txt", "new edited");

    ok(d, push);
    assert_eq!(read(d, "a.txt").as_deref(), Some("v1"));
    assert_eq!(read(d, "n.txt"), None);

    ok(d, &["stash", "pop", "--index"]);
    assert_eq!(read(d, "a.txt").as_deref(), Some("edited"));
    assert_eq!(read(d, "n.txt").as_deref(), Some("new edited"));

    // The staged versions came back too.
    ok(d, &["commit", "-m", "staged"]);
    ok(d, &["restore", "--yes", "a.txt", "n.txt"]);
    assert_eq!(read(d, "a.txt").as_deref(), Some("staged"));
    assert_eq!(read(d, "n.txt").as_deref(), Some("new staged"));
}

#[test]
fn staged_then_edited_survives_a_full_push() {
    staged_then_edited(&["stash", "push"]);
}

#[test]
fn staged_then_edited_survives_a_partial_push() {
    staged_then_edited(&["stash", "push", "a.txt", "n.txt"]);
}

/// Windows only: elsewhere an open file does not stop a write.
#[cfg(windows)]
#[test]
fn failed_apply_has_deleted_nothing() {
    use std::os::windows::fs::OpenOptionsExt;
    let t = repo(&[("held.txt", "h"), ("gone.txt", "g")]);
    let d = t.path();
    write(d, "held.txt", "edited");
    fs::remove_file(d.join("gone.txt")).unwrap();
    ok(d, &["stash", "push"]);

    // Others may read it, not write or delete it.
    let held = fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(d.join("held.txt"))
        .unwrap();
    refused(d, &["stash", "pop"]);
    drop(held);
    assert_eq!(read(d, "gone.txt").as_deref(), Some("g"));
    assert_eq!(read(d, "held.txt").as_deref(), Some("h"));
    assert!(!no_stashes(d));
}

#[test]
fn rename_of_capitals_only_round_trips() {
    let t = repo(&[("hero.psd", "pixels")]);
    let d = t.path();
    let names = || -> Vec<String> {
        fs::read_dir(d)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.to_lowercase() == "hero.psd")
            .collect()
    };
    fs::rename(d.join("hero.psd"), d.join("Hero.psd")).unwrap();

    ok(d, &["stash", "push"]);
    assert_eq!(names(), ["hero.psd"]);
    assert_eq!(read(d, "hero.psd").as_deref(), Some("pixels"));

    ok(d, &["stash", "pop"]);
    assert_eq!(names(), ["Hero.psd"]);
    assert_eq!(read(d, "Hero.psd").as_deref(), Some("pixels"));
}
