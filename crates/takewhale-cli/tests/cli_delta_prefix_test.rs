// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! `DELTA` marks a difference entry inside a pack. A file whose own content
//! starts with those bytes must still travel unchanged.

use assert_cmd::Command;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::TcpListener;

fn takewhale(dir: &Path, args: &[&str]) {
    Command::cargo_bin("takewhale")
        .unwrap()
        .env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .args(args)
        .current_dir(dir)
        .assert()
        .success();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn files_that_start_with_delta_survive_repack_push_and_clone() {
    let repos = TempDir::new().unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/delta-repo", listener.local_addr().unwrap());
    let state = Arc::new(takewhale_server::AppState::new(repos.path().to_path_buf()));
    let app = takewhale_server::create_router(state);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    fs::create_dir_all(repos.path().join("delta-repo")).unwrap();

    // Plain text, and a complete difference header: magic, base id, payload.
    let short = b"DELTA notes".to_vec();
    let mut header = b"DELTA".to_vec();
    header.extend_from_slice(takewhale_versioning::Oid::hash(&short).as_bytes());
    header.extend_from_slice(&[7u8; 64]);
    let files = [("short.bin", short), ("header.bin", header)];

    let source = TempDir::new().unwrap();
    let src = source.path();
    takewhale(src, &["init", "-q"]);
    for (name, data) in &files {
        fs::write(src.join(name), data).unwrap();
        takewhale(src, &["add", name]);
    }
    takewhale(src, &["commit", "-m", "files"]);
    takewhale(src, &["gc", "--repack"]);
    takewhale(src, &["fsck"]);
    takewhale(src, &["remote", "add", "origin", &url]);
    takewhale(src, &["push", "-u", "origin"]);

    let parent = TempDir::new().unwrap();
    takewhale(parent.path(), &["clone", &url, "copy"]);
    let copy = parent.path().join("copy");
    for (name, data) in &files {
        assert_eq!(&fs::read(copy.join(name)).unwrap(), data, "{name}");
    }
}
