// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #253: a push or a clone of a whole history plans the transfer once and
//! sends each piece once. Before, each version checked and sent alone, so a
//! piece shared by several versions crossed the wire several times and a
//! difference whose base went up in another version was sent whole.
//!
//! The bytes are counted by a proxy between the CLI and an in-process server
//! (every byte, both ways, headers too). Each test first checks that the
//! local store holds piece differences, or it would prove nothing.

use assert_cmd::Command;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

const MIB: usize = 1 << 20;
const VERSIONS: usize = 9;

#[allow(deprecated)]
fn takewhale(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_RETRY_BUDGET_SECS", "1")
        .current_dir(dir);
    c
}

/// Runs and returns stdout + stderr.
fn run_env(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> String {
    let mut c = takewhale(dir);
    for (k, v) in env {
        c.env(k, v);
    }
    let out = c.args(args).assert().success();
    let o = out.get_output();
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn run(dir: &Path, args: &[&str]) -> String {
    run_env(dir, args, &[])
}

async fn start_test_server(repos_dir: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(takewhale_server::AppState::new(repos_dir));
    let app = takewhale_server::create_router(state);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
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

/// A proxy that counts every byte in both directions (`wire`).
/// With `cut_pack` = n > 0, the n-th pack upload (`PUT .../packs/<id>`) is
/// closed after `cut_after` bytes, and the proxy then goes `down`: every
/// connection, open or new, is closed at its next read, so the push fails.
struct Proxy {
    url: String,
    wire: Arc<AtomicU64>,
    cut_pack: Arc<AtomicU64>,
    cut_after: Arc<AtomicU64>,
    cut_done: Arc<AtomicBool>,
    down: Arc<AtomicBool>,
}

async fn start_proxy(server: &str) -> Proxy {
    let upstream = server.trim_start_matches("http://").to_string();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let wire = Arc::new(AtomicU64::new(0));
    let cut_pack = Arc::new(AtomicU64::new(0));
    let cut_after = Arc::new(AtomicU64::new(0));
    let cut_done = Arc::new(AtomicBool::new(false));
    let down = Arc::new(AtomicBool::new(false));
    let pack_puts = Arc::new(AtomicU64::new(0));
    let p = Proxy {
        url,
        wire: wire.clone(),
        cut_pack: cut_pack.clone(),
        cut_after: cut_after.clone(),
        cut_done: cut_done.clone(),
        down: down.clone(),
    };
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            if down.load(Ordering::SeqCst) {
                continue;
            }
            let Ok(server) = TcpStream::connect(&upstream).await else {
                continue;
            };
            let (wire, cut_pack, cut_after, cut_done, down, pack_puts) = (
                wire.clone(),
                cut_pack.clone(),
                cut_after.clone(),
                cut_done.clone(),
                down.clone(),
                pack_puts.clone(),
            );
            tokio::spawn(async move {
                let (mut cr, mut cw) = client.into_split();
                let (mut sr, mut sw) = server.into_split();
                let up = async {
                    let mut buf = vec![0u8; 64 * 1024];
                    // Bytes sent since this connection started the pack to cut.
                    let mut cutting: Option<u64> = None;
                    loop {
                        let n = match cr.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        if down.load(Ordering::SeqCst) {
                            return;
                        }
                        let text = String::from_utf8_lossy(&buf[..n.min(512)]);
                        if cutting.is_none()
                            && text.starts_with("PUT ")
                            && text.contains("/packs/")
                            && !text.contains("/packs/mpu")
                        {
                            let nth = pack_puts.fetch_add(1, Ordering::SeqCst) + 1;
                            if nth == cut_pack.load(Ordering::SeqCst) {
                                cutting = Some(0);
                            }
                        }
                        let mut n = n;
                        if let Some(sent) = cutting {
                            let limit = cut_after.load(Ordering::SeqCst);
                            if sent + n as u64 >= limit {
                                n = (limit - sent) as usize;
                                let _ = sw.write_all(&buf[..n]).await;
                                wire.fetch_add(n as u64, Ordering::SeqCst);
                                down.store(true, Ordering::SeqCst);
                                cut_done.store(true, Ordering::SeqCst);
                                return;
                            }
                            cutting = Some(sent + n as u64);
                        }
                        wire.fetch_add(n as u64, Ordering::SeqCst);
                        if sw.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                    }
                };
                let back = async {
                    let mut buf = vec![0u8; 64 * 1024];
                    loop {
                        let n = match sr.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        if down.load(Ordering::SeqCst) {
                            return;
                        }
                        wire.fetch_add(n as u64, Ordering::SeqCst);
                        if cw.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                    }
                };
                tokio::select! {
                    _ = up => {}
                    _ = back => {}
                }
            });
        }
    });
    p
}

impl Proxy {
    /// Wire bytes used by `f`.
    fn count<T>(&self, f: impl FnOnce() -> T) -> (T, u64) {
        self.wire.store(0, Ordering::SeqCst);
        let t = f();
        (t, self.wire.load(Ordering::SeqCst))
    }
}

fn dir_size(p: &Path) -> u64 {
    let mut total = 0;
    let Ok(rd) = fs::read_dir(p) else { return 0 };
    for e in rd.flatten() {
        let md = e.metadata().unwrap();
        if md.is_dir() {
            total += dir_size(&e.path());
        } else {
            total += md.len();
        }
    }
    total
}

fn store_size(repo: &Path) -> u64 {
    dir_size(&repo.join(".takewhale"))
}

/// The local store holds piece differences (else the tests prove nothing).
fn holds_differences(repo: &Path) -> bool {
    let objects = repo.join(".takewhale").join("objects");
    fs::read_dir(&objects)
        .into_iter()
        .flatten()
        .flatten()
        .any(|e| {
            let d = e.path().join("chunk-deltas");
            fs::read_dir(d)
                .map(|mut r| r.next().is_some())
                .unwrap_or(false)
        })
}

/// A few small in-place edits, seeded by `step`.
fn edit(data: &mut [u8], step: u64) {
    for k in 0..3u64 {
        let seed = step * 10 + k + 1;
        let at = (seed.wrapping_mul(0x2545_F491_4F6C_DD1D) as usize) % (data.len() - 64);
        data[at..at + 48].copy_from_slice(&noise(48, seed + 1000));
    }
}

fn save(dir: &Path, data: &[u8], msg: &str) {
    fs::write(dir.join("big.bin"), data).unwrap();
    run(dir, &["add", "."]);
    run(dir, &["commit", "-q", "-m", msg]);
}

/// An author repo with `VERSIONS` versions of one 24 MiB file; returns the
/// BLAKE3 ids of the versions, oldest first.
fn history(dir: &Path) -> Vec<String> {
    run(dir, &["init", "-q"]);
    let mut data = noise(24 * MIB, 253);
    let mut ids = Vec::new();
    for v in 0..VERSIONS {
        if v > 0 {
            edit(&mut data, v as u64);
        }
        save(dir, &data, &format!("v{v}"));
        ids.push(takewhale_versioning::Oid::hash(&data).to_hex());
    }
    assert!(
        holds_differences(dir),
        "fixture: the local store holds no piece differences"
    );
    ids
}

/// Every version restored in `repo` matches its id.
fn every_version_matches(repo: &Path, ids: &[String]) {
    for (back, want) in ids.iter().rev().enumerate() {
        let rev = if back == 0 {
            "HEAD".to_string()
        } else {
            format!("HEAD~{back}")
        };
        run(repo, &["restore", "--source", &rev, "-y", "--", "big.bin"]);
        let got = takewhale_versioning::Oid::hash(&fs::read(repo.join("big.bin")).unwrap());
        assert_eq!(&got.to_hex(), want, "version {rev} restores byte for byte");
    }
}

struct World {
    repos: TempDir,
    proxy: Proxy,
    author: TempDir,
    parent: TempDir,
    ids: Vec<String>,
}

async fn world() -> World {
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let server = start_test_server(repos.path().to_path_buf()).await;
    let proxy = start_proxy(&server).await;
    let author = TempDir::new().unwrap();
    let ids = history(author.path());
    run(
        author.path(),
        &["remote", "add", "origin", &format!("{}/media", proxy.url)],
    );
    World {
        repos,
        proxy,
        author,
        parent: TempDir::new().unwrap(),
        ids,
    }
}

impl World {
    fn a(&self) -> &Path {
        self.author.path()
    }
    fn clone_dir(&self) -> PathBuf {
        self.parent.path().join("clone")
    }
    fn clone(&self) -> String {
        let url = format!("{}/media", self.proxy.url);
        let dest = self.clone_dir();
        run(self.parent.path(), &["clone", &url, dest.to_str().unwrap()])
    }
    fn server_size(&self) -> u64 {
        dir_size(&self.repos.path().join("media"))
    }
}

fn ratio(a: u64, b: u64) -> f64 {
    a as f64 / b as f64
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_push_of_nine_versions_sends_each_piece_once() {
    let w = world().await;
    let local = store_size(w.a());
    let (out, wire) = w
        .proxy
        .count(|| run(w.a(), &["push", "-u", "origin", "main"]));
    let server = w.server_size();
    eprintln!(
        "#253 push: local {local} B, wire {wire} B ({:.2}x), server {server} B ({:.2}x)",
        ratio(wire, local),
        ratio(server, local)
    );
    assert!(
        !out.contains("degrading to full-chunk"),
        "no difference is sent whole: {out}"
    );
    assert!(
        ratio(wire, local) <= 1.2,
        "push wire {wire} B is at most 1.2x the local store {local} B"
    );
    assert!(
        ratio(server, local) <= 1.1,
        "server store {server} B is at most 1.1x the local store {local} B"
    );
    w.clone();
    every_version_matches(&w.clone_dir(), &w.ids);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_clone_of_nine_versions_fetches_each_piece_once() {
    let w = world().await;
    let local = store_size(w.a());
    run(w.a(), &["push", "-u", "origin", "main"]);
    let (_, wire) = w.proxy.count(|| w.clone());
    let stored = store_size(&w.clone_dir());
    eprintln!(
        "#253 clone: local {local} B, wire {wire} B ({:.2}x), clone store {stored} B ({:.2}x)",
        ratio(wire, local),
        ratio(stored, local)
    );
    assert!(
        ratio(wire, local) <= 1.2,
        "clone wire {wire} B is at most 1.2x the local store {local} B"
    );
    assert!(
        ratio(stored, local) <= 1.1,
        "clone store {stored} B is at most 1.1x the local store {local} B"
    );
    every_version_matches(&w.clone_dir(), &w.ids);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn one_new_version_costs_the_same() {
    let w = world().await;
    run(w.a(), &["push", "-u", "origin", "main"]);
    w.clone();
    // A tenth version that rewrites 4 MiB in place.
    let mut data = fs::read(w.a().join("big.bin")).unwrap();
    data[8 * MIB..12 * MIB].copy_from_slice(&noise(4 * MIB, 10));
    let before = store_size(w.a());
    save(w.a(), &data, "v10");
    let own = store_size(w.a()) - before;
    let (_, push) = w.proxy.count(|| run(w.a(), &["push", "origin", "main"]));
    let (_, pull) = w.proxy.count(|| run(&w.clone_dir(), &["pull"]));
    eprintln!("#253 one version: stored {own} B, push wire {push} B, pull wire {pull} B");
    assert!(
        ratio(push, own) <= 1.05,
        "one-version push {push} B within 5 % of its stored {own} B"
    );
    assert!(
        ratio(pull, own) <= 1.05,
        "one-version pull {pull} B within 5 % of its stored {own} B"
    );
    let got = takewhale_versioning::Oid::hash(&fs::read(w.clone_dir().join("big.bin")).unwrap());
    assert_eq!(got, takewhale_versioning::Oid::hash(&data));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_push_resumes_without_resending() {
    let w = world().await;
    let local = store_size(w.a());
    // Small packs, one at a time, so the third pack is cut after two landed.
    let env = [
        ("TAKEWHALE_PACK_BYTES", "4194304"),
        ("TAKEWHALE_PACK_UPLOAD_CONCURRENCY", "1"),
    ];
    w.proxy.cut_pack.store(3, Ordering::SeqCst);
    w.proxy.cut_after.store(MIB as u64, Ordering::SeqCst);
    w.proxy.wire.store(0, Ordering::SeqCst);
    let mut c = takewhale(w.a());
    for (k, v) in env {
        c.env(k, v);
    }
    c.args(["push", "-u", "origin", "main"]).assert().failure();
    assert!(
        w.proxy.cut_done.load(Ordering::SeqCst),
        "the proxy cut the third pack"
    );
    let server_main = w.repos.path().join("media/.takewhale/refs/heads/main");
    assert!(
        !server_main.exists(),
        "the failed push left no branch on the server"
    );
    w.proxy.cut_pack.store(0, Ordering::SeqCst);
    w.proxy.down.store(false, Ordering::SeqCst);
    run_env(w.a(), &["push", "-u", "origin", "main"], &env);
    assert!(server_main.exists(), "the resumed push set the branch");
    let wire = w.proxy.wire.load(Ordering::SeqCst);
    eprintln!(
        "#253 cut push: local {local} B, both pushes {wire} B ({:.2}x)",
        ratio(wire, local)
    );
    assert!(
        ratio(wire, local) <= 1.35,
        "a cut push and its resume send {wire} B, at most 1.35x the local store {local} B"
    );
    w.clone();
    run(&w.clone_dir(), &["fsck"]);
    every_version_matches(&w.clone_dir(), &w.ids);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_piece_shared_by_two_branches_goes_once() {
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let server = start_test_server(repos.path().to_path_buf()).await;
    let proxy = start_proxy(&server).await;
    let author = TempDir::new().unwrap();
    let a = author.path();
    run(a, &["init", "-q"]);
    let base = noise(24 * MIB, 77);
    save(a, &base, "base");
    for (i, name) in ["a", "b"].iter().enumerate() {
        run(a, &["branch", "create", name]);
        run(a, &["branch", "switch", name]);
        let mut data = base.clone();
        edit(&mut data, 40 + i as u64);
        save(a, &data, name);
        run(a, &["branch", "switch", "main"]);
    }
    run(
        a,
        &["remote", "add", "origin", &format!("{}/media", proxy.url)],
    );
    let local = store_size(a);
    let (_, push) = proxy.count(|| run(a, &["push", "origin", "--all"]));
    let reader = TempDir::new().unwrap();
    let r = reader.path();
    run(r, &["init", "-q"]);
    run(
        r,
        &["remote", "add", "origin", &format!("{}/media", proxy.url)],
    );
    let (_, fetch) = proxy.count(|| run(r, &["fetch", "origin", "--all"]));
    eprintln!(
        "#253 branches: local {local} B, push --all {push} B ({:.2}x), fetch --all {fetch} B ({:.2}x)",
        ratio(push, local),
        ratio(fetch, local)
    );
    assert!(
        ratio(push, local) <= 1.2,
        "push --all {push} B at most 1.2x the local store {local} B"
    );
    assert!(
        ratio(fetch, local) <= 1.2,
        "fetch --all {fetch} B at most 1.2x the local store {local} B"
    );
    run(r, &["fsck"]);
}
