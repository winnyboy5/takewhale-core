// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Comprehensive CLI Reset Command Tests
//!
//! Tests for `takewhale reset` command with all modes and options.
//!
//! Run: `cargo test --test cli_reset_test`

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

#[allow(deprecated)]
fn takewhale() -> Command {
    {
        // `commit` refuses an unconfigured identity (UX-6) instead of
        // authoring as `Unknown <unknown@localhost>`, so tests declare one
        // the way a real user would.
        let mut c = Command::cargo_bin("takewhale").unwrap();
        c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
            .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com");
        c
    }
}

fn init_repo(dir: &Path) {
    takewhale()
        .arg("init")
        .arg("-q")
        .current_dir(dir)
        .assert()
        .success();
}

fn add_and_commit(dir: &Path, name: &str, content: &str, message: &str) {
    fs::write(dir.join(name), content).unwrap();
    takewhale()
        .arg("add")
        .arg(name)
        .current_dir(dir)
        .assert()
        .success();
    takewhale()
        .arg("commit")
        .arg("-m")
        .arg(message)
        .current_dir(dir)
        .assert()
        .success();
}

// ============================================================================
// Reset Help Tests
// ============================================================================

#[test]
fn test_reset_help() {
    takewhale()
        .arg("reset")
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("--soft"))
        .stdout(predicate::str::contains("--hard"))
        .stdout(predicate::str::contains("HEAD"));
}

// ============================================================================
// Reset Soft Mode Tests
// ============================================================================

#[test]
#[ignore] // Requires full working tree support
fn test_reset_soft_head() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    add_and_commit(temp_dir.path(), "file1.txt", "v1", "First commit");
    add_and_commit(temp_dir.path(), "file1.txt", "v2", "Second commit");

    // Soft reset to HEAD~1
    takewhale()
        .arg("reset")
        .arg("--soft")
        .arg("HEAD~1")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("HEAD is now at"));

    // File should still have new content (working tree unchanged)
    let content = fs::read_to_string(temp_dir.path().join("file1.txt")).unwrap();
    assert_eq!(content, "v2");
}

// ============================================================================
// Reset Mixed Mode Tests (default)
// ============================================================================

#[test]
#[ignore] // Requires full index support
fn test_reset_mixed_default() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    add_and_commit(temp_dir.path(), "file1.txt", "v1", "First commit");
    add_and_commit(temp_dir.path(), "file1.txt", "v2", "Second commit");

    // Mixed reset (default) to HEAD~1
    takewhale()
        .arg("reset")
        .arg("HEAD~1")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("changes are unstaged"));
}

// ============================================================================
// Reset Hard Mode Tests
// ============================================================================

#[test]
#[ignore] // Requires full checkout support
fn test_reset_hard() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    add_and_commit(temp_dir.path(), "file1.txt", "v1", "First commit");
    add_and_commit(temp_dir.path(), "file1.txt", "v2", "Second commit");

    // Hard reset to HEAD~1
    takewhale()
        .arg("reset")
        .arg("--hard")
        .arg("HEAD~1")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("working tree updated"));

    // File should now have old content
    let content = fs::read_to_string(temp_dir.path().join("file1.txt")).unwrap();
    assert_eq!(content, "v1");
}

// ============================================================================
// Reset Path (Unstage) Tests
// ============================================================================

#[test]
#[ignore] // Requires index tracking
fn test_reset_path_unstage() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    add_and_commit(temp_dir.path(), "file1.txt", "v1", "Initial");

    // Add a new file to staging
    fs::write(temp_dir.path().join("file2.txt"), "new file").unwrap();
    takewhale()
        .arg("add")
        .arg("file2.txt")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    // Unstage file2.txt
    takewhale()
        .arg("reset")
        .arg("file2.txt")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Unstaged"));

    // File should still exist in working directory
    assert!(temp_dir.path().join("file2.txt").exists());
}

#[test]
#[ignore] // Requires index tracking
fn test_reset_all_paths() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    add_and_commit(temp_dir.path(), "base.txt", "base", "Initial");

    // Add multiple files
    fs::write(temp_dir.path().join("a.txt"), "a").unwrap();
    fs::write(temp_dir.path().join("b.txt"), "b").unwrap();
    takewhale()
        .arg("add")
        .arg(".")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    // Unstage all with reset .
    takewhale()
        .arg("reset")
        .arg(".")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("Unstaged all files"));
}

// ============================================================================
// Reset HEAD Reference Tests
// ============================================================================

#[test]
#[ignore] // Requires multiple commits
fn test_reset_head_tilde_n() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    add_and_commit(temp_dir.path(), "f.txt", "1", "Commit 1");
    add_and_commit(temp_dir.path(), "f.txt", "2", "Commit 2");
    add_and_commit(temp_dir.path(), "f.txt", "3", "Commit 3");

    // Reset 2 commits back
    takewhale()
        .arg("reset")
        .arg("--soft")
        .arg("HEAD~2")
        .current_dir(temp_dir.path())
        .assert()
        .success();
}

#[test]
#[ignore] // Requires commit history
fn test_reset_head_caret() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    add_and_commit(temp_dir.path(), "f.txt", "1", "Commit 1");
    add_and_commit(temp_dir.path(), "f.txt", "2", "Commit 2");

    // Reset using HEAD^
    takewhale()
        .arg("reset")
        .arg("--soft")
        .arg("HEAD^")
        .current_dir(temp_dir.path())
        .assert()
        .success();
}

// ============================================================================
// Error Case Tests
// ============================================================================

#[test]
fn test_reset_no_repo() {
    let temp_dir = TempDir::new().unwrap();

    takewhale()
        .arg("reset")
        .current_dir(temp_dir.path())
        .assert()
        .failure();
}

#[test]
#[ignore] // Requires error handling for invalid refs
fn test_reset_invalid_ref() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());
    add_and_commit(temp_dir.path(), "f.txt", "content", "Initial");

    takewhale()
        .arg("reset")
        .arg("nonexistent_ref")
        .current_dir(temp_dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("Unknown revision"));
}

// ============================================================================
// Quiet Mode Tests
// ============================================================================

#[test]
#[ignore]
fn test_reset_quiet() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());
    add_and_commit(temp_dir.path(), "f.txt", "v1", "Commit 1");
    add_and_commit(temp_dir.path(), "f.txt", "v2", "Commit 2");

    takewhale()
        .arg("reset")
        .arg("--soft")
        .arg("-q")
        .arg("HEAD~1")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
}

// ============================================================================
// BUG-035: every revision form that log/checkout accept works for reset
// ============================================================================

fn tip(dir: &Path) -> String {
    fs::read_to_string(dir.join(".takewhale/refs/heads/main"))
        .unwrap()
        .trim()
        .to_string()
}

#[test]
fn bug035_reset_accepts_remote_tracking_tag_and_caret() {
    let temp_dir = TempDir::new().unwrap();
    let d = temp_dir.path();
    init_repo(d);
    add_and_commit(d, "f.txt", "v1", "One");
    let first = tip(d);
    fs::create_dir_all(d.join(".takewhale/refs/remotes/origin")).unwrap();
    fs::create_dir_all(d.join(".takewhale/refs/tags")).unwrap();
    fs::write(d.join(".takewhale/refs/remotes/origin/main"), &first).unwrap();
    fs::write(d.join(".takewhale/refs/tags/v1"), &first).unwrap();
    add_and_commit(d, "f.txt", "v2", "Two");

    for spec in ["origin/main", "v1", "HEAD^"] {
        add_and_commit(d, "f.txt", &format!("again-{spec}"), "More");
        takewhale()
            .args(["reset", "--hard", spec])
            .current_dir(d)
            .assert()
            .success();
    }
    takewhale()
        .args(["reset", "--hard", "origin/main"])
        .current_dir(d)
        .assert()
        .success();
    assert_eq!(fs::read_to_string(d.join("f.txt")).unwrap(), "v1");
    assert_eq!(tip(d), first);
}

/// R-12 / IMP-097: `reset --hard` over a file another program holds open
/// fails with a plain headline. The raw OS text (`os error 5/32`) stays in
/// the Details line only.
#[cfg(windows)]
#[test]
fn reset_hard_over_a_locked_file_has_a_plain_headline() {
    use std::os::windows::fs::OpenOptionsExt;
    let temp_dir = TempDir::new().unwrap();
    let dir = temp_dir.path();
    init_repo(dir);
    add_and_commit(dir, "a.txt", "one", "c1");
    add_and_commit(dir, "a.txt", "two", "c2");

    // Share mode 0: no other process may read, write or delete it.
    let _held = fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(dir.join("a.txt"))
        .unwrap();
    let out = takewhale()
        // --yes: a file that cannot be read is asked about before the rename.
        .args(["--verbose", "reset", "--hard", "--yes", "HEAD~1"])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    let stderr = String::from_utf8_lossy(&out.stderr);
    let headline = stderr
        .lines()
        .find(|l| l.contains("Error:"))
        .unwrap_or_else(|| panic!("no headline: {stderr}"));
    assert!(!headline.contains("os error"), "raw headline: {stderr}");
    assert!(
        headline.contains("in use by another program") || headline.contains("denied"),
        "{stderr}"
    );
    // The failure must be the rename over the held file, not an earlier read.
    let details = stderr
        .lines()
        .find(|l| l.contains("Details:"))
        .unwrap_or("");
    assert!(details.contains("rename"), "{stderr}");
}

// ============================================================================
// #208: `reset --hard` asks before it discards uncommitted changes
// ============================================================================

fn two_commits(dir: &Path) {
    init_repo(dir);
    add_and_commit(dir, "a.txt", "one\n", "first");
    add_and_commit(dir, "a.txt", "two\n", "second");
}

/// Stdin is not a terminal under the test runner, so a refusal is the
/// "pass --yes" error rather than a prompt.
#[test]
fn reset_hard_on_a_dirty_tree_without_yes_refuses_and_keeps_the_edit() {
    let t = TempDir::new().unwrap();
    two_commits(t.path());
    fs::write(t.path().join("a.txt"), "my edit\n").unwrap();
    let out = takewhale()
        .args(["reset", "--hard", "HEAD~1"])
        .current_dir(t.path())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !out.status.success(),
        "a dirty hard reset must not run unasked: {text}"
    );
    assert!(
        text.contains("a.txt") && text.contains("--yes"),
        "names the file and --yes: {text}"
    );
    assert!(
        !text.contains("Resetting to"),
        "a refusal announces no reset: {text}"
    );
    assert_eq!(
        fs::read_to_string(t.path().join("a.txt")).unwrap(),
        "my edit\n"
    );
}

#[test]
fn reset_hard_with_yes_discards_the_edit() {
    let t = TempDir::new().unwrap();
    two_commits(t.path());
    fs::write(t.path().join("a.txt"), "my edit\n").unwrap();
    takewhale()
        .args(["reset", "--hard", "--yes", "HEAD~1"])
        .current_dir(t.path())
        .assert()
        .success();
    assert_eq!(fs::read_to_string(t.path().join("a.txt")).unwrap(), "one\n");
}

#[test]
fn reset_hard_on_a_clean_tree_needs_no_yes() {
    let t = TempDir::new().unwrap();
    two_commits(t.path());
    takewhale()
        .args(["reset", "--hard", "HEAD~1"])
        .current_dir(t.path())
        .assert()
        .success();
    assert_eq!(fs::read_to_string(t.path().join("a.txt")).unwrap(), "one\n");
}

/// A staged new file is deleted by a hard reset, so it is at risk too.
#[test]
fn reset_hard_counts_a_staged_new_file() {
    let t = TempDir::new().unwrap();
    two_commits(t.path());
    fs::write(t.path().join("new.txt"), "draft\n").unwrap();
    takewhale()
        .args(["add", "new.txt"])
        .current_dir(t.path())
        .assert()
        .success();
    let out = takewhale()
        .args(["reset", "--hard", "HEAD"])
        .current_dir(t.path())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !out.status.success(),
        "a staged new file must not be dropped unasked: {text}"
    );
    assert!(text.contains("new.txt"), "{text}");
    assert!(t.path().join("new.txt").exists());
}

/// `merge --abort` leaves index entries equal to HEAD; they are not changes
/// and must not make the next hard reset ask (QA 05_branching relies on it).
#[test]
fn reset_hard_after_merge_abort_needs_no_yes() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    two_commits(d);
    takewhale()
        .args(["branch", "create", "side"])
        .current_dir(d)
        .assert()
        .success();
    add_and_commit(d, "a.txt", "main side\n", "main change");
    takewhale()
        .args(["branch", "switch", "side"])
        .current_dir(d)
        .assert()
        .success();
    add_and_commit(d, "a.txt", "other side\n", "side change");
    takewhale()
        .args(["branch", "switch", "main"])
        .current_dir(d)
        .assert()
        .success();
    let _ = takewhale()
        .args(["merge", "side"])
        .current_dir(d)
        .output()
        .unwrap();
    takewhale()
        .args(["merge", "--abort"])
        .current_dir(d)
        .assert()
        .success();
    takewhale()
        .args(["reset", "--hard", "HEAD"])
        .current_dir(d)
        .assert()
        .success();
}

/// A file that already holds the target's bytes loses nothing, so it is not
/// asked about.
#[test]
fn reset_hard_needs_no_yes_when_the_edit_matches_the_target() {
    let t = TempDir::new().unwrap();
    two_commits(t.path());
    fs::write(t.path().join("a.txt"), "one\n").unwrap();
    takewhale()
        .args(["reset", "--hard", "HEAD~1"])
        .current_dir(t.path())
        .assert()
        .success();
}

/// A staged file that already holds the target's bytes loses nothing either.
#[test]
fn reset_hard_needs_no_yes_when_the_staged_file_matches_the_target() {
    let t = TempDir::new().unwrap();
    two_commits(t.path());
    fs::write(t.path().join("a.txt"), "one\n").unwrap();
    takewhale()
        .args(["add", "a.txt"])
        .current_dir(t.path())
        .assert()
        .success();
    takewhale()
        .args(["reset", "--hard", "HEAD~1"])
        .current_dir(t.path())
        .assert()
        .success();
}

// ============================================================================
// #209: reset prints the old id and how to go back
// ============================================================================

fn head_id(dir: &Path) -> String {
    let out = takewhale()
        .args(["--machine", "log", "-n", "1"])
        .current_dir(dir)
        .output()
        .unwrap();
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    v["data"]["commits"][0]["oid"].as_str().unwrap().to_owned()
}

#[test]
fn reset_prints_the_old_id_and_a_matching_undo_command() {
    for (mode, undo) in [
        ("--hard", "takewhale reset --hard "),
        ("--soft", "takewhale reset --soft "),
        ("", "takewhale reset --mixed "),
    ] {
        let t = TempDir::new().unwrap();
        two_commits(t.path());
        let old = head_id(t.path());
        let mut args = vec!["reset"];
        if !mode.is_empty() {
            args.push(mode);
        }
        args.push("HEAD~1");
        let out = takewhale()
            .args(&args)
            .current_dir(t.path())
            .output()
            .unwrap();
        assert!(out.status.success());
        let text = String::from_utf8_lossy(&out.stdout).into_owned();
        // The newline pins where the id ends: a longer one would not match.
        let line = format!("was {}; undo: {undo}{old}\n", &old[..7]);
        assert!(text.contains(&line), "{mode}: expected `{line}` in: {text}");
    }
}

#[test]
fn the_printed_undo_command_brings_head_back() {
    let t = TempDir::new().unwrap();
    two_commits(t.path());
    let old = head_id(t.path());
    let out = takewhale()
        .args(["reset", "--hard", "HEAD~1"])
        .current_dir(t.path())
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    let (_, undo) = text.split_once("undo: takewhale ").expect("undo line");
    takewhale()
        .args(undo.lines().next().unwrap().split_whitespace())
        .current_dir(t.path())
        .assert()
        .success();
    assert_eq!(head_id(t.path()), old);
    assert_eq!(fs::read_to_string(t.path().join("a.txt")).unwrap(), "two\n");
}

/// The undo line brings the commit back, not the edits `--hard` threw away.
#[test]
fn reset_hard_says_so_only_when_the_undo_cannot_bring_edits_back() {
    const NOTE: &str = "unsaved edits are not brought back";
    for dirty in [true, false] {
        let t = TempDir::new().unwrap();
        two_commits(t.path());
        if dirty {
            fs::write(t.path().join("a.txt"), "my edit\n").unwrap();
        }
        let out = takewhale()
            .args(["reset", "--hard", "--yes", "HEAD~1"])
            .current_dir(t.path())
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("undo: "), "{text}");
        assert_eq!(text.contains(NOTE), dirty, "{text}");
    }
}

#[test]
fn quiet_reset_and_a_reset_to_head_print_no_undo_line() {
    let t = TempDir::new().unwrap();
    two_commits(t.path());
    let out = takewhale()
        .args(["reset", "--hard", "-q", "HEAD~1"])
        .current_dir(t.path())
        .output()
        .unwrap();
    assert!(!String::from_utf8_lossy(&out.stdout).contains("undo:"));
    let out = takewhale()
        .args(["reset", "--hard", "HEAD"])
        .current_dir(t.path())
        .output()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&out.stdout).contains("undo:"),
        "nothing moved, nothing to undo"
    );
}

// ============================================================================
// #210: reset --hard before the first version asks before clearing staging
// ============================================================================

#[test]
fn unborn_reset_hard_with_staged_files_refuses_without_yes() {
    let t = TempDir::new().unwrap();
    init_repo(t.path());
    fs::write(t.path().join("a.txt"), "a").unwrap();
    takewhale()
        .args(["add", "a.txt"])
        .current_dir(t.path())
        .assert()
        .success();
    let out = takewhale()
        .args(["reset", "--hard"])
        .current_dir(t.path())
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        !out.status.success(),
        "staged work must not be dropped unasked: {text}"
    );
    assert!(text.contains("a.txt") && text.contains("--yes"), "{text}");
    // Still staged: the first save has something to save.
    takewhale()
        .args(["commit", "-m", "first"])
        .current_dir(t.path())
        .assert()
        .success();
}

#[test]
fn unborn_reset_hard_with_yes_says_how_many_were_unstaged_and_keeps_files() {
    let t = TempDir::new().unwrap();
    init_repo(t.path());
    for f in ["a.txt", "b.txt"] {
        fs::write(t.path().join(f), f).unwrap();
        takewhale()
            .args(["add", f])
            .current_dir(t.path())
            .assert()
            .success();
    }
    takewhale()
        .args(["reset", "--hard", "--yes"])
        .current_dir(t.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("2 staged entries unstaged"));
    assert!(t.path().join("a.txt").exists() && t.path().join("b.txt").exists());
}

#[test]
fn unborn_reset_with_nothing_staged_or_mixed_needs_no_yes() {
    let t = TempDir::new().unwrap();
    init_repo(t.path());
    takewhale()
        .args(["reset", "--hard"])
        .current_dir(t.path())
        .assert()
        .success();
    fs::write(t.path().join("a.txt"), "a").unwrap();
    takewhale()
        .args(["add", "a.txt"])
        .current_dir(t.path())
        .assert()
        .success();
    takewhale()
        .args(["reset"])
        .current_dir(t.path())
        .assert()
        .success();
}

#[test]
fn unborn_reset_counts_one_entry_and_soft_keeps_the_staged_list() {
    let t = TempDir::new().unwrap();
    init_repo(t.path());
    fs::write(t.path().join("a.txt"), "a").unwrap();
    takewhale()
        .args(["add", "a.txt"])
        .current_dir(t.path())
        .assert()
        .success();
    takewhale()
        .args(["reset", "--soft"])
        .current_dir(t.path())
        .assert()
        .success();
    takewhale()
        .args(["status", "--porcelain"])
        .current_dir(t.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("A  a.txt"));
    takewhale()
        .args(["reset"])
        .current_dir(t.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("1 staged entry unstaged"));
}

#[test]
fn unborn_reset_hard_in_machine_mode_needs_yes_and_reports_the_count() {
    let t = TempDir::new().unwrap();
    init_repo(t.path());
    fs::write(t.path().join("a.txt"), "a").unwrap();
    takewhale()
        .args(["add", "a.txt"])
        .current_dir(t.path())
        .assert()
        .success();
    takewhale()
        .args(["--machine", "reset", "--hard"])
        .current_dir(t.path())
        .assert()
        .failure()
        .stdout(predicate::str::contains("needs_input"));
    takewhale()
        .args(["--machine", "reset", "--hard", "--yes"])
        .current_dir(t.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("\"unstaged\":1"));
    takewhale()
        .args(["-q", "reset"])
        .current_dir(t.path())
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
}

/// #233: `reset --soft` back over a version that deleted a file keeps that
/// deletion staged (the staged list is what the version held), and saving
/// again records the same files.
#[test]
fn soft_reset_over_a_deletion_keeps_the_deletion_staged() {
    let t = TempDir::new().unwrap();
    init_repo(t.path());
    fs::write(t.path().join("a.txt"), "a").unwrap();
    takewhale()
        .args(["add", "a.txt"])
        .current_dir(t.path())
        .assert()
        .success();
    takewhale()
        .args(["commit", "-m", "one"])
        .current_dir(t.path())
        .assert()
        .success();
    fs::remove_file(t.path().join("a.txt")).unwrap();
    fs::write(t.path().join("c.txt"), "c").unwrap();
    takewhale()
        .args(["add", "-A"])
        .current_dir(t.path())
        .assert()
        .success();
    takewhale()
        .args(["commit", "-m", "two"])
        .current_dir(t.path())
        .assert()
        .success();

    takewhale()
        .args(["reset", "--soft", "HEAD~1"])
        .current_dir(t.path())
        .assert()
        .success();
    let st = takewhale()
        .args(["status", "--porcelain"])
        .current_dir(t.path())
        .output()
        .unwrap();
    let st = String::from_utf8_lossy(&st.stdout);
    assert!(
        st.lines().any(|l| l == "D  a.txt"),
        "deletion not staged:\n{st}"
    );
    assert!(st.lines().any(|l| l == "A  c.txt"), "{st}");
    assert!(!st.lines().any(|l| l == " D a.txt"), "{st}");

    takewhale()
        .args(["commit", "-m", "two again"])
        .current_dir(t.path())
        .assert()
        .success();
    let ls = takewhale()
        .args(["ls-files"])
        .current_dir(t.path())
        .output()
        .unwrap();
    let ls = String::from_utf8_lossy(&ls.stdout);
    assert!(
        !ls.contains("a.txt"),
        "the new version still has a.txt:\n{ls}"
    );
    assert!(ls.contains("c.txt"), "{ls}");
}

/// A repository with `art/a`, `art/b` and `art2/x` saved.
fn art_repo() -> TempDir {
    let t = TempDir::new().unwrap();
    init_repo(t.path());
    fs::create_dir(t.path().join("art")).unwrap();
    fs::create_dir(t.path().join("art2")).unwrap();
    for f in ["art/a", "art/b", "art2/x"] {
        fs::write(t.path().join(f), "v1").unwrap();
    }
    run(t.path(), &["add", "-A"]);
    run(t.path(), &["commit", "-m", "one"]);
    t
}

fn run(dir: &Path, args: &[&str]) -> String {
    let out = takewhale().args(args).current_dir(dir).assert().success();
    String::from_utf8_lossy(&out.get_output().stdout).into_owned()
}

fn unstage(dir: &Path, path: &str) -> u64 {
    let out = run(dir, &["--machine", "reset", "HEAD", "--", path]);
    let v: serde_json::Value = serde_json::from_str(&out).unwrap();
    v["data"]["unstaged"].as_u64().unwrap()
}

#[test]
fn reset_folder_takes_out_the_files_below_it_and_no_neighbour() {
    let t = art_repo();
    for f in ["art/a", "art/b", "art2/x"] {
        fs::write(t.path().join(f), "version two").unwrap();
    }
    run(t.path(), &["add", "-A"]);

    assert_eq!(unstage(t.path(), "art"), 2);
    let st = run(t.path(), &["status", "--porcelain"]).replace('\\', "/");
    for line in [" M art/a", " M art/b", "M  art2/x"] {
        assert!(st.lines().any(|l| l == line), "{line}:\n{st}");
    }
    assert_eq!(
        fs::read_to_string(t.path().join("art/a")).unwrap(),
        "version two"
    );
    assert_eq!(unstage(t.path(), "art"), 0);
}

#[test]
fn reset_takes_out_an_included_deletion_by_name_and_by_folder() {
    let t = art_repo();
    fs::remove_file(t.path().join("art/a")).unwrap();
    fs::remove_file(t.path().join("art/b")).unwrap();
    run(t.path(), &["add", "-A"]);

    assert_eq!(unstage(t.path(), "art/a"), 1);
    assert_eq!(unstage(t.path(), "art"), 1);
    let st = run(t.path(), &["status", "--porcelain"]).replace('\\', "/");
    for line in [" D art/a", " D art/b"] {
        assert!(st.lines().any(|l| l == line), "{line}:\n{st}");
    }
    assert!(!t.path().join("art/a").exists());
}

#[test]
fn reset_dot_counts_every_file_and_deletion() {
    let t = art_repo();
    fs::remove_file(t.path().join("art/a")).unwrap();
    fs::write(t.path().join("art/b"), "version two").unwrap();
    fs::write(t.path().join("new"), "n").unwrap();
    run(t.path(), &["add", "-A"]);

    assert_eq!(unstage(t.path(), "."), 3);
    let st = run(t.path(), &["status", "--porcelain"]).replace('\\', "/");
    for line in [" D art/a", " M art/b", "?? new"] {
        assert!(st.lines().any(|l| l == line), "{line}:\n{st}");
    }
}
