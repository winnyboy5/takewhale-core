// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #186: commands that write commits or ref moves for someone record the
//! person running them. Cherry-pick and rebase keep each commit's author but
//! make the runner its committer; reflog entries name the runner, not a
//! placeholder.

use assert_cmd::Command;
use predicates::prelude::PredicateBooleanExt;
use std::fs;
use std::path::Path;
use takewhale_versioning::{Commit, RefDatabase};
use tempfile::TempDir;

fn tw(dir: &Path, who: &str) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("HOME", dir)
        .env("USERPROFILE", dir)
        .env("TAKEWHALE_NO_KEYRING", "1")
        .env("TAKEWHALE_AUTHOR_NAME", who)
        .env(
            "TAKEWHALE_AUTHOR_EMAIL",
            format!("{}@x.io", who.to_lowercase()),
        )
        .current_dir(dir);
    c
}

fn run(dir: &Path, who: &str, args: &[&str]) {
    tw(dir, who).args(args).assert().success();
}

fn commit_file(dir: &Path, who: &str, name: &str, msg: &str) {
    fs::write(dir.join(name), msg).unwrap();
    run(dir, who, &["add", name]);
    run(dir, who, &["commit", "-m", msg]);
}

async fn head_commit(root: &Path) -> Commit {
    let storage = takewhale_cli::repo::create_storage_backend(root)
        .await
        .unwrap();
    let odb = takewhale_versioning::ObjectDatabase::with_smart_compression(storage, 100);
    let head = RefDatabase::new(root.join(".takewhale"))
        .resolve("HEAD")
        .await
        .unwrap();
    Commit::read(&odb, &head).await.unwrap()
}

/// main: base, m. feature: base, f (all by Alice).
fn two_branches() -> TempDir {
    let t = TempDir::new().unwrap();
    let d = t.path();
    run(d, "Alice", &["init", "-q"]);
    commit_file(d, "Alice", "base.txt", "base");
    run(d, "Alice", &["branch", "create", "feature"]);
    run(d, "Alice", &["branch", "switch", "feature"]);
    commit_file(d, "Alice", "f.txt", "f");
    run(d, "Alice", &["branch", "switch", "main"]);
    commit_file(d, "Alice", "m.txt", "m");
    t
}

#[tokio::test]
async fn cherry_pick_makes_the_runner_committer() {
    let t = two_branches();
    run(t.path(), "Bob", &["cherry-pick", "feature"]);
    let c = head_commit(t.path()).await;
    assert_eq!(c.author.name, "Alice", "the author is kept");
    assert_eq!(c.committer.name, "Bob", "the runner is the committer");
}

#[tokio::test]
async fn rebase_makes_the_runner_committer() {
    let t = two_branches();
    run(t.path(), "Alice", &["branch", "switch", "feature"]);
    run(t.path(), "Bob", &["rebase", "main"]);
    let c = head_commit(t.path()).await;
    assert_eq!(c.author.name, "Alice", "the author is kept");
    assert_eq!(c.committer.name, "Bob", "the runner is the committer");
}

#[test]
fn reflog_names_the_runner() {
    let t = two_branches();
    run(t.path(), "Bob", &["reset", "--hard", "HEAD~1"]);
    let out = tw(t.path(), "Bob")
        .args(["--machine", "reflog"])
        .assert()
        .success()
        .get_output()
        .stdout
        .clone();
    let text = String::from_utf8_lossy(&out);
    assert!(text.contains("\"committer\":\"Bob\""), "reflog: {text}");
    assert!(!text.contains("Takewhale\""), "no placeholder: {text}");
}

/// Without an identity, cherry-pick refuses before touching the working
/// tree, so nothing is left half-applied.
#[test]
fn cherry_pick_without_identity_changes_nothing() {
    let t = two_branches();
    let mut c = tw(t.path(), "unused");
    c.env_remove("TAKEWHALE_AUTHOR_NAME")
        .env_remove("TAKEWHALE_AUTHOR_EMAIL")
        .args(["cherry-pick", "feature"])
        .assert()
        .failure()
        .stderr(predicates::str::contains(
            "author identity is not configured",
        ))
        .stderr(predicates::str::contains("--author").not());
    assert!(
        !t.path().join("f.txt").exists(),
        "the pick must not be applied"
    );
}
