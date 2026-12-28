// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #257: a damaged piece met by `restore` says how to repair it, and following
//! that hint gives the file back.

use assert_cmd::Command;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::TcpListener;

#[allow(deprecated)]
fn takewhale(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_NO_KEYRING", "1")
        .current_dir(dir);
    c
}

fn run(dir: &Path, args: &[&str]) {
    takewhale(dir).args(args).assert().success();
}

async fn start_test_server(repos_dir: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(takewhale_server::AppState::new(repos_dir));
    let app = takewhale_server::create_router(state);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_damaged_piece_says_to_repair_and_the_repair_works() {
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let url = format!(
        "{}/media",
        start_test_server(repos.path().to_path_buf()).await
    );

    let mut x = 77u64;
    let content: Vec<u8> = (0..12 << 20)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect();
    let src = TempDir::new().unwrap();
    run(src.path(), &["init", "-q"]);
    fs::write(src.path().join("plate.exr"), &content).unwrap();
    run(src.path(), &["add", "."]);
    run(src.path(), &["commit", "-m", "v0"]);
    run(src.path(), &["remote", "add", "origin", &url]);
    run(src.path(), &["push", "origin", "--all"]);

    let parent = TempDir::new().unwrap();
    let repo = parent.path().join("copy");
    run(parent.path(), &["clone", &url, repo.to_str().unwrap()]);
    let storage = takewhale_cli::repo::create_storage_backend(&repo)
        .await
        .unwrap();
    let chunks = storage.list_objects("chunks/").await.unwrap();
    let victim = &chunks[chunks.len() / 2];
    let mut bytes = storage.get(victim).await.unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    storage.put(victim, &bytes).await.unwrap();
    drop(storage);
    fs::remove_file(repo.join("plate.exr")).unwrap();

    let restore = ["restore", "--yes", "--source", "HEAD", "--", "plate.exr"];
    let out = takewhale(&repo)
        .arg("--machine")
        .args(restore)
        .assert()
        .failure();
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(text.contains("takewhale fsck --repair"), "{text}");
    let out = takewhale(&repo).args(restore).assert().failure();
    let text = String::from_utf8_lossy(&out.get_output().stderr).into_owned();
    assert!(text.contains("takewhale fsck --repair"), "{text}");
    // A command that fails as a whole gives the code.
    let out = takewhale(&repo)
        .args(["--machine", "reset", "--hard", "--yes", "HEAD"])
        .assert()
        .failure();
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(text.contains(r#""code":"damaged_data""#), "{text}");

    run(&repo, &["fsck", "--repair"]);
    run(&repo, &restore);
    assert_eq!(fs::read(repo.join("plate.exr")).unwrap(), content);
}
