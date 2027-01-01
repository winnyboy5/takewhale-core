// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #268: a server that never ends an answer cannot keep a clone reading. A
//! proxy in front of an in-process server answers every `GET /manifests/...`
//! with zeros that do not stop; `clone` must fail at the manifest cap with a
//! line that says so, instead of reading until memory runs out.

use assert_cmd::Command;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::Mutex;

#[allow(deprecated)]
fn takewhale(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_RETRY_BUDGET_SECS", "1")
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
    tokio::time::sleep(Duration::from_millis(100)).await;
    format!("http://{addr}")
}

/// Bytes no codec can shrink.
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// The manifest cap, and how far past it the endless answer goes before it
/// only holds the line open (so a client with no cap waits instead of
/// filling memory).
const MANIFEST_CAP: u64 = 256 * 1024 * 1024;
const PAST: u64 = 16 * 1024 * 1024;

/// A proxy that passes everything through, except that a `GET` for a
/// manifest gets zeros with no end in place of the server's answer. Counts
/// the manifest requests it answered.
async fn start_proxy(server: &str) -> (String, Arc<AtomicUsize>) {
    let upstream = server.trim_start_matches("http://").to_string();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let endless = Arc::new(AtomicUsize::new(0));
    let count = endless.clone();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            let Ok(server) = TcpStream::connect(&upstream).await else {
                continue;
            };
            let count = count.clone();
            tokio::spawn(async move {
                let (mut cr, cw) = client.into_split();
                let (mut sr, mut sw) = server.into_split();
                let cw = Arc::new(Mutex::new(cw));
                let to_client = cw.clone();
                // HTTP/1.1 without pipelining: a new request only starts once
                // the answer before it is complete, so the two writers below
                // never interleave.
                let up = async move {
                    let mut buf = vec![0u8; 64 * 1024];
                    loop {
                        let n = match cr.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        let text = String::from_utf8_lossy(&buf[..n]);
                        if text.starts_with("GET ") && text.contains("/manifests/") {
                            count.fetch_add(1, Ordering::SeqCst);
                            let mut w = to_client.lock().await;
                            let head = "HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\nConnection: close\r\n\r\n";
                            if w.write_all(head.as_bytes()).await.is_err() {
                                return;
                            }
                            let zeros = vec![0u8; 256 * 1024];
                            let mut left = MANIFEST_CAP + PAST;
                            while left > 0 {
                                let n = left.min(zeros.len() as u64) as usize;
                                if w.write_all(&zeros[..n]).await.is_err() {
                                    return;
                                }
                                left -= n as u64;
                            }
                            let _ = w.flush().await;
                            drop(w);
                            // Hold the line open until the client hangs up.
                            while cr.read(&mut buf).await.is_ok_and(|n| n > 0) {}
                            return;
                        }
                        if sw.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                    }
                };
                let down = async move {
                    let mut buf = vec![0u8; 64 * 1024];
                    loop {
                        let n = match sr.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        if cw.lock().await.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                    }
                };
                // The server side ending must not end an endless answer.
                let down = tokio::spawn(down);
                up.await;
                down.abort();
            });
        }
    });
    (url, endless)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_clone_stops_at_the_manifest_cap() {
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let server = start_test_server(repos.path().to_path_buf()).await;
    let (proxy, endless) = start_proxy(&server).await;

    let author = TempDir::new().unwrap();
    let a = author.path();
    run(a, &["init", "-q"]);
    fs::write(a.join("plate.exr"), noise(12 << 20, 77)).unwrap();
    run(a, &["add", "."]);
    run(a, &["commit", "-m", "big"]);
    run(a, &["remote", "add", "origin", &format!("{server}/media")]);
    run(a, &["push", "origin", "--all"]);

    let parent = TempDir::new().unwrap();
    let reader = parent.path().join("reader");
    let url = format!("{proxy}/media");
    let out = takewhale(parent.path())
        .args(["clone", &url, reader.to_str().unwrap()])
        .timeout(Duration::from_secs(120))
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        endless.load(Ordering::SeqCst) > 0,
        "the clone asked for a manifest through the proxy: {text}"
    );
    assert!(
        !out.status.success(),
        "the clone failed (a killed clone has no exit code): {text}"
    );
    assert!(
        out.status.code().is_some(),
        "the clone ended on its own, not by the test's time limit: {text}"
    );
    assert!(text.contains("sent more than"), "names the cap: {text}");
}
