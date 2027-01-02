// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #183: a server over its load limits answers 503 with Retry-After, and a
//! real push and clone wait that out and still finish, byte for byte.

use assert_cmd::Command;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tempfile::TempDir;
use tokio::net::TcpListener;

#[allow(deprecated)]
fn takewhale() -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com");
    c
}

fn run(dir: &Path, args: &[&str]) {
    takewhale().args(args).current_dir(dir).assert().success();
}

/// `n` bytes no codec can shrink.
fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed
        .wrapping_mul(6364136223846793005)
        .wrapping_add(1442695040888963407);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// Start a request that takes a share of a load limit and keeps it until
/// `release` fires: it declares a `len`-byte body and sends it only then.
fn hold(url: String, method: reqwest::Method, len: usize) -> tokio::sync::oneshot::Sender<()> {
    takewhale_protocol::ensure_crypto_provider();
    let (release, wait) = tokio::sync::oneshot::channel::<()>();
    let body = futures::stream::once(async move {
        let _ = wait.await;
        Ok::<_, std::io::Error>(axum::body::Bytes::from(vec![b'x'; len]))
    });
    tokio::spawn(async move {
        let _ = reqwest::Client::new()
            .request(method, url)
            .header(reqwest::header::CONTENT_LENGTH, len)
            .header(
                takewhale_protocol::PROTOCOL_HEADER,
                takewhale_protocol::PROTOCOL_VERSION.to_string(),
            )
            .body(reqwest::Body::wrap_stream(body))
            .send()
            .await;
    });
    release
}

/// Wait (at most 10 s) until `cond` holds.
async fn until(what: &str, cond: impl Fn() -> bool) {
    for _ in 0..200 {
        if cond() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("timed out waiting until {what}");
}

/// Run `args` in `dir` while another request holds the share it needs. The
/// share is freed only once the server has answered the command busy, so the
/// command must wait that out to succeed.
async fn run_while_busy(
    state: &takewhale_server::AppState,
    dir: &Path,
    args: &[&str],
    release: tokio::sync::oneshot::Sender<()>,
) {
    let before = state.load.busy_answers();
    let (dir, args) = (
        dir.to_path_buf(),
        args.iter().map(|a| a.to_string()).collect::<Vec<_>>(),
    );
    let cmd = tokio::task::spawn_blocking(move || {
        takewhale().args(&args).current_dir(&dir).assert().success();
    });
    for _ in 0..600 {
        if state.load.busy_answers() > before || cmd.is_finished() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert!(
        state.load.busy_answers() > before,
        "the command must have been answered busy"
    );
    let _ = release.send(());
    cmd.await.unwrap();
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_busy_server_is_waited_out_by_push_and_clone() {
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    // One pack job and 1 MiB of upload bodies at a time, and no waiting for
    // a share: any overlap is answered busy.
    let state = Arc::new(
        takewhale_server::AppState::new(repos.path().to_path_buf()).with_load_limits(
            takewhale_server::overload::LoadLimits::new(1, 1, Duration::ZERO),
        ),
    );
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/media", listener.local_addr().unwrap());
    let app = takewhale_server::create_router(Arc::clone(&state));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let source = TempDir::new().unwrap();
    run(source.path(), &["init", "-q"]);
    let data = noise(7, 12 * 1024 * 1024);
    fs::write(source.path().join("scene.bin"), &data).unwrap();
    for i in 0..6 {
        fs::write(source.path().join(format!("note{i}.txt")), format!("{i}\n")).unwrap();
    }
    run(source.path(), &["add", "."]);
    run(source.path(), &["commit", "-m", "v1"]);
    run(source.path(), &["remote", "add", "origin", &url]);

    // Another upload holds the whole upload budget until the push has been
    // answered busy.
    let base = url.clone();
    let release = hold(
        format!("{base}/chunks/{}", "a".repeat(64)),
        reqwest::Method::PUT,
        1024 * 1024,
    );
    until("the upload budget is taken", || {
        state.load.free_upload_mib() == 0
    })
    .await;
    run_while_busy(&state, source.path(), &["push", "origin", "main"], release).await;

    // Another pack upload holds the only pack share until the clone's pack
    // download has been answered busy.
    let release = hold(format!("{base}/objects/pack"), reqwest::Method::POST, 64);
    until("the pack share is taken", || {
        state.load.free_pack_jobs() == 0
    })
    .await;
    let parent = TempDir::new().unwrap();
    let copy = parent.path().join("copy");
    run_while_busy(
        &state,
        parent.path(),
        &["clone", &url, copy.to_str().unwrap()],
        release,
    )
    .await;
    assert_eq!(fs::read(copy.join("scene.bin")).unwrap(), data);
}
