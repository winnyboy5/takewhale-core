// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #217: commands check what they need before they announce work, and the
//! errors point at the right fix.

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use tempfile::TempDir;

fn tw(dir: &std::path::Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.current_dir(dir)
        .env("TAKEWHALE_AUTHOR_NAME", "T")
        .env("TAKEWHALE_AUTHOR_EMAIL", "t@example.com");
    c
}

fn repo_with_commit() -> TempDir {
    let t = TempDir::new().unwrap();
    tw(t.path()).args(["init", "-q", "."]).assert().success();
    fs::write(t.path().join("a.txt"), "a").unwrap();
    tw(t.path()).args(["add", "a.txt"]).assert().success();
    tw(t.path())
        .args(["commit", "-m", "one"])
        .assert()
        .success();
    t
}

#[test]
fn push_and_pull_with_no_remote_fail_before_announcing() {
    let t = repo_with_commit();
    for cmd in ["push", "pull"] {
        tw(t.path())
            .arg(cmd)
            .assert()
            .failure()
            .stdout(predicate::str::contains("Preparing to").not())
            .stderr(predicate::str::contains(
                "Add it with: takewhale remote add",
            ));
    }
}

#[test]
fn lock_with_no_remote_shares_the_missing_remote_error() {
    let t = repo_with_commit();
    tw(t.path())
        .args(["lock", "list"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Add it with: takewhale remote add",
        ));
    tw(t.path())
        .args(["--machine", "lock", "list"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("\"remote_missing\""));
}

#[test]
fn a_dirty_switch_reads_as_plain_words() {
    let t = repo_with_commit();
    tw(t.path())
        .args(["branch", "create", "b"])
        .assert()
        .success();
    tw(t.path())
        .args(["branch", "switch", "b"])
        .assert()
        .success();
    fs::write(t.path().join("a.txt"), "on b").unwrap();
    tw(t.path()).args(["add", "a.txt"]).assert().success();
    tw(t.path()).args(["commit", "-m", "b"]).assert().success();
    tw(t.path())
        .args(["branch", "switch", "main"])
        .assert()
        .success();
    fs::write(t.path().join("a.txt"), "unsaved").unwrap();
    tw(t.path())
        .args(["checkout", "b"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("before you switch branches"))
        .stderr(predicate::str::contains("`takewhale stash push`"))
        .stderr(predicate::str::contains("before you branch switch").not());
}
