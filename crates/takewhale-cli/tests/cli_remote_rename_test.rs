// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy
//! #251: `remote rename` moves tracking branches, the not-downloaded list
//! and branch upstreams, so a renamed clone stays healthy and `pull`/`push`
//! with no remote named follow the branch to the new name.

use assert_cmd::Command;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::TcpListener;

#[allow(deprecated)]
fn takewhale() -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_NO_KEYRING", "1")
        .env("TAKEWHALE_NO_AUTO_GC", "1");
    c
}

fn ok(dir: &Path, args: &[&str]) {
    takewhale().args(args).current_dir(dir).assert().success();
}

async fn start_server(repos_dir: PathBuf) -> (String, tokio::task::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base_url = format!("http://{}", listener.local_addr().unwrap());
    let state = Arc::new(takewhale_server::AppState::new(repos_dir));
    let app = takewhale_server::create_router(state);
    let handle = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
    (base_url, handle)
}

/// Server with `main` pushed from `src`, plus a clone `c` of it.
async fn server_src_clone(
    d: &Path,
    repos: &Path,
) -> (String, PathBuf, PathBuf, tokio::task::JoinHandle<()>) {
    let (base, server) = start_server(repos.to_path_buf()).await;
    std::fs::create_dir_all(repos.join("r")).unwrap();
    let src = d.join("src");
    std::fs::create_dir(&src).unwrap();
    ok(&src, &["init"]);
    std::fs::write(src.join("a.txt"), "a").unwrap();
    ok(&src, &["add", "a.txt"]);
    ok(&src, &["commit", "-m", "one"]);
    let url = format!("{base}/r");
    ok(&src, &["remote", "add", "origin", &url]);
    ok(&src, &["push", "origin", "main"]);
    ok(d, &["clone", &url, "c"]);
    (url, src, d.join("c"), server)
}

fn config(dir: &Path) -> String {
    std::fs::read_to_string(dir.join(".takewhale/config.toml")).unwrap()
}

fn commit(dir: &Path, file: &str, text: &str) {
    std::fs::write(dir.join(file), text).unwrap();
    ok(dir, &["add", file]);
    ok(dir, &["commit", "-m", file]);
}

/// A clone `c` of a server repo with `main` and a second branch `feat`, which
/// the clone records without downloading it.
async fn clone_with_lazy_branch(
    d: &Path,
    repos: &Path,
) -> (PathBuf, PathBuf, tokio::task::JoinHandle<()>) {
    let (_url, src, c, server) = server_src_clone(d, repos).await;
    ok(&src, &["branch", "create", "feat"]);
    ok(&src, &["branch", "switch", "feat"]);
    commit(&src, "f.txt", "f");
    ok(&src, &["push", "origin", "feat"]);
    ok(&src, &["branch", "switch", "main"]);
    ok(&c, &["fetch"]);
    let lazy = std::fs::read_to_string(c.join(".takewhale/lazy-refs")).unwrap();
    assert!(lazy.contains("refs/remotes/origin/feat"), "{lazy}");
    (src, c, server)
}

#[tokio::test(flavor = "multi_thread")]
async fn a_renamed_remote_keeps_the_clone_healthy_and_is_followed() {
    let repos = TempDir::new().unwrap();
    let d = TempDir::new().unwrap();
    let (src, c, _server) = clone_with_lazy_branch(d.path(), repos.path()).await;

    ok(&c, &["remote", "rename", "origin", "other"]);

    let meta = c.join(".takewhale");
    assert!(meta.join("refs/remotes/other/main").exists());
    assert!(!meta.join("refs/remotes/origin").exists());
    let lazy = std::fs::read_to_string(meta.join("lazy-refs")).unwrap();
    assert!(
        lazy.contains("refs/remotes/other/feat") && !lazy.contains("origin"),
        "{lazy}"
    );
    assert!(!config(&c).contains("\"origin\""), "{}", config(&c));
    // The branch not downloaded yet is still "not downloaded", not broken.
    ok(&c, &["fsck"]);

    // `pull` with no remote named follows main's upstream to `other`.
    commit(&src, "b.txt", "b");
    ok(&src, &["push", "origin", "main"]);
    ok(&c, &["pull"]);
    assert_eq!(std::fs::read_to_string(c.join("b.txt")).unwrap(), "b");

    // So does `push`, and the lease finds `other/main`.
    commit(&c, "c.txt", "c");
    ok(&c, &["push"]);
    commit(&c, "d.txt", "d");
    ok(&c, &["push", "--force-with-lease"]);
    assert_eq!(
        std::fs::read_to_string(meta.join("refs/remotes/other/main")).unwrap(),
        std::fs::read_to_string(meta.join("refs/heads/main")).unwrap()
    );
}

/// A rename that fails half way puts back what it already moved.
#[tokio::test(flavor = "multi_thread")]
async fn a_rename_that_fails_half_way_changes_nothing() {
    let repos = TempDir::new().unwrap();
    let d = TempDir::new().unwrap();
    let (_src, c, _server) = clone_with_lazy_branch(d.path(), repos.path()).await;
    let meta = c.join(".takewhale");
    let (before_config, before_lazy) = (
        config(&c),
        std::fs::read_to_string(meta.join("lazy-refs")).unwrap(),
    );
    // The not-downloaded list can't be changed: its lock is a folder.
    let lock = meta.join("lazy-refs.lock");
    let _ = std::fs::remove_file(&lock);
    std::fs::create_dir(&lock).unwrap();

    takewhale()
        .args(["remote", "rename", "origin", "other"])
        .current_dir(&c)
        .assert()
        .failure()
        .stderr(predicates::str::contains("was not renamed"));

    assert_eq!(config(&c), before_config);
    assert_eq!(
        std::fs::read_to_string(meta.join("lazy-refs")).unwrap(),
        before_lazy
    );
    assert!(meta.join("refs/remotes/origin/main").exists());
    assert!(!meta.join("refs/remotes/other").exists());

    std::fs::remove_dir(&lock).unwrap();
    ok(&c, &["remote", "rename", "origin", "other"]);
    ok(&c, &["fsck"]);
}
