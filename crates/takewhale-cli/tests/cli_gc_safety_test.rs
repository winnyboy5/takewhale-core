// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! gc may delete only what it has proven unused: an annotated tag keeps its
//! history, and a ref or state file gc cannot read stops it before anything is
//! deleted.
//!
//! The reflog horizon and the grace period are both off, so only real roots
//! keep an object alive.

use assert_cmd::Command;
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

#[allow(deprecated)]
fn takewhale(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_GC_REFLOG_HORIZON_DAYS", "0")
        .env("TAKEWHALE_GC_GRACE_SECS", "0")
        .current_dir(dir);
    c
}

fn run(dir: &Path, args: &[&str]) {
    takewhale(dir).args(args).assert().success();
}

fn commit_file(dir: &Path, rel: &str, content: &str) {
    fs::write(dir.join(rel), content).unwrap();
    run(dir, &["add", rel]);
    run(dir, &["commit", "-m", rel]);
}

/// A repository on `main` with a second branch `side` holding one version more.
fn repo_with_side_branch() -> TempDir {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    run(dir, &["init", "-q"]);
    commit_file(dir, "base.txt", "base");
    run(dir, &["branch", "create", "side"]);
    run(dir, &["branch", "switch", "side"]);
    commit_file(dir, "side.txt", "only on side");
    run(dir, &["branch", "switch", "main"]);
    temp
}

/// Leaves objects nothing refers to, so a gc that runs has something to delete.
fn add_garbage(dir: &Path) {
    run(dir, &["branch", "create", "doomed"]);
    run(dir, &["branch", "switch", "doomed"]);
    commit_file(dir, "garbage.txt", "unreachable");
    run(dir, &["branch", "switch", "main"]);
    run(dir, &["branch", "delete", "doomed", "--force"]);
    forget_logs(dir);
}

/// Drop the action log, so that only what a test names holds a version.
fn forget_logs(dir: &Path) {
    fs::remove_dir_all(dir.join(".takewhale/logs")).unwrap();
    fs::create_dir_all(dir.join(".takewhale/logs")).unwrap();
}

fn objects(dir: &Path) -> BTreeSet<PathBuf> {
    fn walk(p: &Path, out: &mut BTreeSet<PathBuf>) {
        for entry in fs::read_dir(p).unwrap() {
            let path = entry.unwrap().path();
            // gc writes reachability bitmaps on success: added, never a loss.
            if path.is_dir() && path.file_name().is_some_and(|n| n == "bitmaps") {
                continue;
            }
            if path.is_dir() {
                walk(&path, out);
            } else {
                out.insert(path);
            }
        }
    }
    let mut out = BTreeSet::new();
    walk(&dir.join(".takewhale/objects"), &mut out);
    out
}

fn tip(dir: &Path, branch: &str) -> String {
    let text = fs::read_to_string(dir.join(".takewhale/refs/heads").join(branch)).unwrap();
    text.trim().to_string()
}

/// gc must fail, name `file`, and leave every object; once the file is
/// restored (or removed, if it did not exist) gc works again.
fn assert_damage_stops_gc(dir: &Path, file: &str, damaged: &str) {
    let path = dir.join(".takewhale").join(file);
    let original = fs::read(&path).ok();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(&path, damaged).unwrap();
    let before = objects(dir);

    let out = takewhale(dir).args(["gc", "--yes"]).assert().failure();
    let out = out.get_output();
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(said.contains(file), "{file} is not named: {said}");
    assert_eq!(objects(dir), before, "gc deleted objects despite {file}");

    match original {
        Some(bytes) => fs::write(&path, bytes).unwrap(),
        None => fs::remove_file(&path).unwrap(),
    }
    run(dir, &["gc", "--yes"]);
}

#[test]
fn an_annotated_tag_alone_keeps_its_history() {
    let temp = repo_with_side_branch();
    let dir = temp.path();
    run(dir, &["branch", "switch", "side"]);
    run(dir, &["tag", "create", "v1", "-a", "-m", "release"]);
    run(dir, &["branch", "switch", "main"]);
    run(dir, &["branch", "delete", "side", "--force"]);
    forget_logs(dir);
    let before = objects(dir);

    run(dir, &["gc", "--yes"]);

    assert_eq!(objects(dir), before, "gc deleted the tagged history");
}

/// A commit message may name a file's id on a later line. The action log
/// holds that line as text: gc keeps the file and does not stop over it.
#[test]
fn a_file_id_in_a_commit_message_does_not_stop_gc() {
    let temp = repo_with_side_branch();
    let dir = temp.path();
    // A file only a deleted branch held, so nothing but the message names it.
    run(dir, &["branch", "create", "tmp"]);
    run(dir, &["branch", "switch", "tmp"]);
    let before_add = objects(dir);
    fs::write(dir.join("asset.txt"), "asset").unwrap();
    run(dir, &["add", "asset.txt"]);
    let blob_path = objects(dir).difference(&before_add).next().unwrap().clone();
    let blob = blob_path
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned();
    assert_eq!(blob.len(), 64, "fixture: a blob id");
    run(dir, &["commit", "-m", "asset"]);
    run(dir, &["branch", "switch", "main"]);
    run(dir, &["branch", "delete", "tmp", "--force"]);
    forget_logs(dir);
    fs::write(dir.join("note.txt"), "note").unwrap();
    run(dir, &["add", "note.txt"]);
    run(
        dir,
        &[
            "commit",
            "-m",
            &format!("about the asset\nits id is {blob}"),
        ],
    );

    // The action log protects versions for 90 days by default.
    takewhale(dir)
        .args(["gc", "--yes"])
        .env("TAKEWHALE_GC_REFLOG_HORIZON_DAYS", "90")
        .assert()
        .success();
    assert!(blob_path.exists(), "gc deleted the file the message names");
}

#[test]
fn a_damaged_branch_stops_gc() {
    let temp = repo_with_side_branch();
    add_garbage(temp.path());
    assert_damage_stops_gc(temp.path(), "refs/heads/side", "");
}

#[test]
fn a_damaged_tag_stops_gc() {
    let temp = repo_with_side_branch();
    let dir = temp.path();
    run(dir, &["tag", "create", "v1"]);
    add_garbage(dir);
    assert_damage_stops_gc(dir, "refs/tags/v1", "not an id");
}

#[test]
fn a_damaged_stash_list_stops_gc() {
    let temp = repo_with_side_branch();
    let dir = temp.path();
    fs::write(dir.join("base.txt"), "stashed").unwrap();
    run(dir, &["stash", "push", "-m", "wip"]);
    add_garbage(dir);
    assert_damage_stops_gc(dir, "STASH_LIST", "[{\"commit_oid\": \"12");
}

#[test]
fn a_damaged_state_file_stops_gc() {
    let temp = repo_with_side_branch();
    let dir = temp.path();
    add_garbage(dir);
    for file in [
        "rebase-apply/state.json",
        "CHERRY_PICK_STATE",
        "REVERT_STATE",
        "BISECT_STATE",
        "MERGE_HEAD",
        "ORIG_HEAD",
        "index",
    ] {
        assert_damage_stops_gc(dir, file, "{\"cut");
    }
}

/// `side` is deleted and only the rebase state still names its version. The
/// rebase state stores ids as byte lists, so a scan for hex ids saw none.
fn repo_mid_rebase() -> TempDir {
    let temp = repo_with_side_branch();
    let dir = temp.path();
    let side = tip(dir, "side");
    let id: Vec<u8> = (0..side.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&side[i..i + 2], 16).unwrap())
        .collect();
    let state = serde_json::json!({
        "original_head": id,
        "original_branch": null,
        "upstream": id,
        "commits_remaining": [id],
        "current_commit": null,
        "current_index": 0,
        "total_commits": 1,
        "conflict_files": [],
        "new_parent": id,
        "checkout_from": null,
    });
    fs::create_dir_all(dir.join(".takewhale/rebase-apply")).unwrap();
    fs::write(
        dir.join(".takewhale/rebase-apply/state.json"),
        state.to_string(),
    )
    .unwrap();
    run(dir, &["branch", "delete", "side", "--force"]);
    // fsck keeps everything the reflog names, so it must not mask the state.
    fs::remove_dir_all(dir.join(".takewhale/logs")).unwrap();
    temp
}

#[test]
fn versions_named_only_by_the_rebase_state_are_kept() {
    let temp = repo_mid_rebase();
    let dir = temp.path();
    let before = objects(dir);

    run(dir, &["gc", "--yes"]);

    assert_eq!(objects(dir), before, "gc deleted the rebase's versions");
}

#[test]
fn fsck_does_not_call_the_rebase_versions_unused() {
    let temp = repo_mid_rebase();

    let out = takewhale(temp.path())
        .args(["--machine", "fsck", "--full"])
        .assert()
        .success();
    let said: serde_json::Value = serde_json::from_slice(&out.get_output().stdout).unwrap();

    assert_eq!(said["data"]["dangling_objects"], 0, "{said}");
}

#[test]
fn a_missing_version_below_a_branch_stops_gc() {
    let temp = repo_with_side_branch();
    let dir = temp.path();
    add_garbage(dir);
    let side = tip(dir, "side");
    let file = objects(dir)
        .into_iter()
        .find(|p| {
            p.to_string_lossy()
                .replace(['/', '\\'], "")
                .ends_with(&side)
        })
        .unwrap();
    let bytes = fs::read(&file).unwrap();
    fs::remove_file(&file).unwrap();
    let before = objects(dir);

    takewhale(dir).args(["gc", "--yes"]).assert().failure();

    assert_eq!(objects(dir), before, "gc deleted below a missing version");
    fs::write(&file, bytes).unwrap();
    run(dir, &["gc", "--yes"]);
}

#[test]
fn a_branch_that_names_no_version_stops_gc() {
    let temp = repo_with_side_branch();
    let dir = temp.path();
    add_garbage(dir);
    let before_add = objects(dir);
    fs::write(dir.join("new.txt"), "a file, not a version").unwrap();
    run(dir, &["add", "new.txt"]);
    let blob = objects(dir).difference(&before_add).next().unwrap().clone();
    let hex = blob.to_string_lossy().replace(['/', '\\'], "");
    fs::write(
        dir.join(".takewhale/refs/heads/odd"),
        format!("{}\n", &hex[hex.len() - 64..]),
    )
    .unwrap();
    let before = objects(dir);

    takewhale(dir).args(["gc", "--yes"]).assert().failure();

    assert_eq!(objects(dir), before);
}

#[test]
fn a_damaged_reflog_entry_keeps_the_id_it_still_names() {
    let temp = repo_with_side_branch();
    let dir = temp.path();
    let side = tip(dir, "side");
    run(dir, &["branch", "delete", "side", "--force"]);
    fs::remove_dir_all(dir.join(".takewhale/logs")).unwrap();
    fs::create_dir_all(dir.join(".takewhale/logs")).unwrap();
    let line = format!("{} {side} cut off", "0".repeat(64));
    fs::write(dir.join(".takewhale/logs/HEAD"), line).unwrap();
    let before = objects(dir);

    takewhale(dir)
        .args(["gc", "--yes"])
        .env("TAKEWHALE_GC_REFLOG_HORIZON_DAYS", "90")
        .assert()
        .success();

    assert_eq!(
        objects(dir),
        before,
        "gc deleted the version the line names"
    );
}

/// Guard: the automatic clean-up only warns; the command itself succeeds.
#[test]
fn a_damaged_tag_does_not_fail_other_commands() {
    let temp = repo_with_side_branch();
    let dir = temp.path();
    fs::create_dir_all(dir.join(".takewhale/refs/tags")).unwrap();
    fs::write(dir.join(".takewhale/refs/tags/v1"), "").unwrap();
    fs::write(dir.join("new.txt"), "new").unwrap();

    for args in [&["add", "new.txt"][..], &["commit", "-m", "new"]] {
        takewhale(dir)
            .args(args)
            .env("TAKEWHALE_AUTO_GC_INTERVAL", "1")
            .assert()
            .success();
    }
}
