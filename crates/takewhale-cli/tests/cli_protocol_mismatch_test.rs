// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #140: a clone or first push against a server of another protocol version
//! stops at once with one line that names the side to upgrade. A stub plays
//! the 0.9.x server (refs without a number, a 404 without the server's number)
//! and a v1 server refusing an old client (426).

use assert_cmd::Command;
use std::path::Path;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

#[allow(deprecated)]
fn takewhale(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_RETRY_BUDGET_SECS", "1")
        .env("TAKEWHALE_NO_KEYRING", "1")
        .current_dir(dir);
    c
}

/// Answers every request with `status`, `extra` headers and `body` (the
/// escrowed key of a 200 stub with 404).
async fn stub(status: &'static str, extra: &'static str, body: &'static str) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/r", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut sock, _)) = listener.accept().await {
            tokio::spawn(async move {
                let mut buf = vec![0u8; 16 * 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                // A 0.9.x server without key escrow answers the key with 404.
                let first = String::from_utf8_lossy(&buf[..n]);
                let (status, body) = if status.starts_with("200")
                    && first
                        .lines()
                        .next()
                        .unwrap_or("")
                        .contains("/encryption-key")
                {
                    ("404 Not Found", "")
                } else {
                    (status, body)
                };
                let answer = format!(
                    "HTTP/1.1 {status}\r\ncontent-type: application/json\r\n{extra}content-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
                let _ = sock.write_all(answer.as_bytes()).await;
                let _ = sock.flush().await;
            });
        }
    });
    url
}

/// Runs `args` in `dir` on a blocking thread (the stub lives on this runtime)
/// and returns (success, stderr, stdout).
async fn run(dir: &Path, args: &[&str]) -> (bool, String, String) {
    let mut cmd = takewhale(dir);
    cmd.args(args);
    let out = tokio::task::spawn_blocking(move || cmd.output().unwrap())
        .await
        .unwrap();
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn clone_from_a_0_9_server_says_upgrade_the_server() {
    let url = stub("200 OK", "", r#"{"refs":[],"capabilities":["pack-v1"]}"#).await;
    let dir = TempDir::new().unwrap();
    let (ok, stderr, _) = run(dir.path(), &["clone", &url, "copy"]).await;
    assert!(!ok, "{stderr}");
    assert!(stderr.contains("Error: "), "{stderr}");
    assert!(stderr.contains("Upgrade the server"), "{stderr}");
    assert!(!dir.path().join("copy/.takewhale").exists(), "{stderr}");

    let (ok, _, stdout) = run(dir.path(), &["--machine", "clone", &url, "copy2"]).await;
    assert!(!ok);
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(v["error"]["code"], "protocol_mismatch", "{v}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn first_push_to_a_0_9_server_says_upgrade_the_server() {
    // A 0.9.x server answers a new repository with a plain 404.
    let url = stub("404 Not Found", "", "").await;
    let dir = TempDir::new().unwrap();
    let repo = dir.path();
    for args in [vec!["init"], vec!["remote", "add", "origin", &url]] {
        let (ok, stderr, _) = run(repo, &args).await;
        assert!(ok, "{args:?}: {stderr}");
    }
    std::fs::write(repo.join("a.txt"), b"hello").unwrap();
    for args in [vec!["add", "a.txt"], vec!["commit", "-m", "one"]] {
        let (ok, stderr, _) = run(repo, &args).await;
        assert!(ok, "{args:?}: {stderr}");
    }
    let (ok, stderr, _) = run(repo, &["push", "origin", "main"]).await;
    assert!(!ok, "{stderr}");
    assert!(stderr.contains("Upgrade the server"), "{stderr}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_426_from_a_newer_server_says_upgrade_takewhale() {
    let url = stub(
        "426 Upgrade Required",
        "x-takewhale-protocol: 2\r\n",
        r#"{"code":"protocol_mismatch","message":"This server speaks Takewhale protocol 2 and the client sent 1. Upgrade the client.","server_protocol":2,"client_protocol":1,"upgrade":"client"}"#,
    )
    .await;
    let dir = TempDir::new().unwrap();
    let (ok, stderr, _) = run(dir.path(), &["clone", &url, "copy"]).await;
    assert!(!ok, "{stderr}");
    assert!(stderr.contains("Upgrade Takewhale"), "{stderr}");
    let (_, _, stdout) = run(dir.path(), &["--machine", "clone", &url, "copy2"]).await;
    let v: serde_json::Value = serde_json::from_str(stdout.trim()).unwrap();
    assert_eq!(v["error"]["code"], "protocol_mismatch", "{v}");
}
