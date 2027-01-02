// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #260: a download cut part way leaves a tip whose history is not all here.
//! Such a tip must not count as held: the next `fetch`, `pull` or
//! `branch switch` downloads the rest, and `fsck` ends clean.
//!
//! A real cut, with no hook in the product: a proxy between the CLI and an
//! in-process server closes the `GET /objects/pack` answer after a set number
//! of bytes, or refuses every large-file request. Each test first checks the
//! cut state it needs (tip stored, history not), so a cut that missed fails
//! loudly instead of passing.

use assert_cmd::Command;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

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

fn fails(dir: &Path, args: &[&str]) -> String {
    let out = takewhale(dir).args(args).assert().failure();
    let o = out.get_output();
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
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

/// Bytes no codec can shrink and no two files share.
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

/// A proxy in front of the server.
/// - `pack_cut`: while non-zero, the first connection that asks for
///   `/objects/pack` is closed once that many bytes of its answer went
///   through; then it is reset to zero and `cut_done` is set.
/// - `block_data`: while set, a connection that asks for a large file's
///   manifest, pieces or packs is closed at once.
/// - `down`: while set, every connection is closed at once.
struct Proxy {
    url: String,
    pack_cut: Arc<AtomicU64>,
    cut_done: Arc<AtomicBool>,
    block_data: Arc<AtomicBool>,
    down: Arc<AtomicBool>,
}

const DATA_PATHS: [&str; 4] = ["/manifests/", "/chunks", "/chunk-deltas", "/packs/"];

async fn start_proxy(server: &str) -> Proxy {
    let upstream = server.trim_start_matches("http://").to_string();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let pack_cut = Arc::new(AtomicU64::new(0));
    let cut_done = Arc::new(AtomicBool::new(false));
    let block_data = Arc::new(AtomicBool::new(false));
    let down = Arc::new(AtomicBool::new(false));
    let (cut, done, block) = (pack_cut.clone(), cut_done.clone(), block_data.clone());
    let is_down = down.clone();
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            if is_down.load(Ordering::SeqCst) {
                continue;
            }
            let Ok(server) = TcpStream::connect(&upstream).await else {
                continue;
            };
            let (cut, done, block) = (cut.clone(), done.clone(), block.clone());
            tokio::spawn(async move {
                let (mut cr, mut cw) = client.into_split();
                let (mut sr, mut sw) = server.into_split();
                let asked = AtomicBool::new(false);
                // Either direction ending drops the whole connection.
                let up = async {
                    let mut buf = vec![0u8; 64 * 1024];
                    loop {
                        let n = match cr.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        let text = String::from_utf8_lossy(&buf[..n]);
                        if block.load(Ordering::SeqCst)
                            && DATA_PATHS.iter().any(|p| text.contains(p))
                        {
                            return;
                        }
                        if text.contains("/objects/pack ") {
                            asked.store(true, Ordering::SeqCst);
                        }
                        if sw.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                    }
                };
                let down = async {
                    let mut buf = vec![0u8; 64 * 1024];
                    let mut after_ask = 0u64;
                    loop {
                        let n = match sr.read(&mut buf).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => n,
                        };
                        let mut n = n;
                        let limit = cut.load(Ordering::SeqCst);
                        let cutting = asked.load(Ordering::SeqCst) && limit > 0;
                        if cutting && after_ask + n as u64 >= limit {
                            n = (limit - after_ask) as usize;
                        }
                        if cw.write_all(&buf[..n]).await.is_err() {
                            return;
                        }
                        if cutting {
                            after_ask += n as u64;
                            if after_ask >= limit {
                                cut.store(0, Ordering::SeqCst);
                                done.store(true, Ordering::SeqCst);
                                return;
                            }
                        }
                    }
                };
                tokio::select! {
                    _ = up => {}
                    _ = down => {}
                }
            });
        }
    });
    Proxy {
        url,
        pack_cut,
        cut_done,
        block_data,
        down,
    }
}

fn commit_files(dir: &Path, files: &[(&str, Vec<u8>)], msg: &str) {
    for (name, bytes) in files {
        let p = dir.join(name);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, bytes).unwrap();
    }
    run(dir, &["add", "."]);
    run(dir, &["commit", "-m", msg]);
}

/// Ten small files of 6000 bytes, unique to `seed`.
fn small_files(prefix: &str, seed: u64) -> Vec<(String, Vec<u8>)> {
    (0..10)
        .map(|i| (format!("{prefix}/f{i}.bin"), noise(6000, seed * 100 + i)))
        .collect()
}

fn as_refs(files: &[(String, Vec<u8>)]) -> Vec<(&str, Vec<u8>)> {
    files.iter().map(|(n, b)| (n.as_str(), b.clone())).collect()
}

fn read_ref(repo: &Path, name: &str) -> String {
    fs::read_to_string(repo.join(".takewhale").join(name))
        .unwrap()
        .trim()
        .to_string()
}

/// Server repo `media` with `main` (one commit) and `feat` = main + P + T,
/// and `other` at P. Optionally a 12 MiB file in P. The reader clones through
/// the proxy (plain or partial) before anything is cut, so `feat` and
/// `other` are tracking refs that are not downloaded yet.
struct World {
    _repos: TempDir,
    server: String,
    proxy: Proxy,
    author: TempDir,
    _parent: TempDir,
    reader: PathBuf,
}

async fn world(partial: bool, big: bool) -> World {
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let server = start_test_server(repos.path().to_path_buf()).await;
    let proxy = start_proxy(&server).await;
    let author = TempDir::new().unwrap();
    let a = author.path();
    run(a, &["init", "-q"]);
    commit_files(a, &[("base.txt", b"base\n".to_vec())], "c1");
    run(a, &["branch", "create", "feat"]);
    run(a, &["branch", "switch", "feat"]);
    let mut p = small_files("p", 1);
    if big {
        p.push(("plate.exr".to_string(), noise(12 << 20, 77)));
    }
    commit_files(a, &as_refs(&p), "P");
    run(a, &["branch", "create", "other"]);
    commit_files(a, &as_refs(&small_files("t", 2)), "T");
    run(a, &["branch", "switch", "main"]);
    run(a, &["remote", "add", "origin", &format!("{server}/media")]);
    run(a, &["push", "origin", "--all"]);

    let parent = TempDir::new().unwrap();
    let reader = parent.path().join("reader");
    let url = format!("{}/media", proxy.url);
    let mut args = vec!["clone"];
    if partial {
        args.push("--partial");
    }
    args.extend([url.as_str(), reader.to_str().unwrap()]);
    run(parent.path(), &args);
    World {
        _repos: repos,
        server,
        proxy,
        author,
        _parent: parent,
        reader,
    }
}

impl World {
    fn tip(&self, branch: &str) -> String {
        read_ref(self.author.path(), &format!("refs/heads/{branch}"))
    }

    /// Run `args` in the reader with the next pack answer cut after `bytes`.
    fn cut(&self, bytes: u64, args: &[&str]) -> String {
        self.proxy.cut_done.store(false, Ordering::SeqCst);
        self.proxy.pack_cut.store(bytes, Ordering::SeqCst);
        let out = fails(&self.reader, args);
        assert!(
            self.proxy.cut_done.load(Ordering::SeqCst),
            "the proxy cut the pack: {out}"
        );
        self.proxy.pack_cut.store(0, Ordering::SeqCst);
        out
    }

    async fn stored(&self, hex: &str) -> bool {
        let storage = takewhale_cli::repo::create_storage_backend(&self.reader)
            .await
            .unwrap();
        let odb = takewhale_versioning::ObjectDatabase::with_smart_compression(storage, 16);
        odb.exists(&takewhale_versioning::Oid::from_hex(hex).unwrap())
            .await
            .unwrap()
    }

    fn incoming_empty(&self) -> bool {
        !self.reader.join(".takewhale/incoming").exists()
    }

    fn fsck_clean(&self) {
        run(&self.reader, &["fsck"]);
    }
}

/// The cut leaves `tip` stored without its history, and `fsck` sees it.
async fn assert_cut_state(w: &World, tip: &str) {
    assert!(w.stored(tip).await, "the tip arrived before the cut");
    let out = fails(&w.reader, &["fsck"]);
    assert!(out.contains("missing"), "fsck sees the gap: {out}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cut_after_the_tip_commit_is_fetched_again() {
    let w = world(false, false).await;
    let t = w.tip("feat");
    w.cut(1500, &["fetch", "origin", "feat"]);
    assert_cut_state(&w, &t).await;

    run(&w.reader, &["fetch", "origin", "feat"]);
    assert_eq!(read_ref(&w.reader, "refs/remotes/origin/feat"), t);
    w.fsck_clean();
    assert!(w.incoming_empty(), "a finished download clears its tip");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn cut_after_the_metadata_pack_before_the_pieces_is_fetched_again() {
    let w = world(false, true).await;
    let t = w.tip("feat");
    w.proxy.block_data.store(true, Ordering::SeqCst);
    fails(&w.reader, &["fetch", "origin", "feat"]);
    w.proxy.block_data.store(false, Ordering::SeqCst);
    assert_cut_state(&w, &t).await;
    let big = takewhale_versioning::Oid::hash(&noise(12 << 20, 77)).to_hex();
    assert!(!w.stored(&big).await, "the large file did not arrive");

    run(&w.reader, &["fetch", "origin", "feat"]);
    w.fsck_clean();
    assert!(w.stored(&big).await);
    assert!(w.incoming_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn another_branch_at_the_cut_tips_parent_is_fetched() {
    let w = world(false, false).await;
    let p = w.tip("other");
    w.cut(2500, &["fetch", "origin", "feat"]);
    assert_cut_state(&w, &p).await;

    run(&w.reader, &["fetch", "origin", "other"]);
    // `other` is whole now: it opens with the server out of reach.
    w.proxy.down.store(true, Ordering::SeqCst);
    run(&w.reader, &["branch", "switch", "other"]);
    for (name, bytes) in &small_files("p", 1) {
        assert_eq!(&fs::read(w.reader.join(name)).unwrap(), bytes, "{name}");
    }
    w.proxy.down.store(false, Ordering::SeqCst);
    run(&w.reader, &["fetch", "origin", "feat"]);
    w.fsck_clean();
    assert!(w.incoming_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tag_on_a_cut_tip_brings_its_history() {
    let w = world(false, false).await;
    let t = w.tip("feat");
    w.cut(1500, &["fetch", "origin", "feat"]);
    assert_cut_state(&w, &t).await;

    // A tag at T, made after the cut.
    let a = w.author.path();
    run(a, &["tag", "create", "v1", &t]);
    run(a, &["push", "origin", "--tags"]);
    run(&w.reader, &["fetch"]);
    assert_eq!(read_ref(&w.reader, "refs/tags/v1"), t);
    w.fsck_clean();
    assert!(w.incoming_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_fetch_in_a_partial_clone_is_fetched_again() {
    let w = world(true, true).await;
    let t = w.tip("feat");
    w.cut(1500, &["fetch", "origin", "feat"]);
    assert_cut_state(&w, &t).await;

    run(&w.reader, &["fetch", "origin", "feat"]);
    w.fsck_clean();
    assert!(
        w.incoming_empty(),
        "a file the partial clone leaves on the server counts as here"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_branch_switch_downloads_the_rest_next_time() {
    let w = world(false, false).await;
    let t = w.tip("feat");
    w.cut(1500, &["branch", "switch", "feat"]);
    assert!(w.stored(&t).await, "the tip arrived before the cut");

    run(&w.reader, &["branch", "switch", "feat"]);
    for (name, bytes) in small_files("t", 2).iter().chain(&small_files("p", 1)) {
        assert_eq!(&fs::read(w.reader.join(name)).unwrap(), bytes, "{name}");
    }
    w.fsck_clean();
    assert!(w.incoming_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_cut_fsck_repair_is_finished_by_the_next_pull() {
    let w = world(false, false).await;
    // main gets a second version that replaces a file, so the old file's
    // copy is in no working tree: only the server can give it back.
    let old = noise(6000, 999);
    let a = w.author.path();
    commit_files(a, &[("swap.bin", old.clone())], "c2");
    commit_files(a, &[("swap.bin", noise(6000, 998))], "c3");
    run(a, &["push", "origin", "--all"]);
    run(&w.reader, &["pull", "origin"]);
    let hex = takewhale_versioning::Oid::hash(&old).to_hex();
    let storage = takewhale_cli::repo::create_storage_backend(&w.reader)
        .await
        .unwrap();
    storage.delete(&hex).await.unwrap();
    drop(storage);
    assert!(!w.stored(&hex).await);

    w.cut(1500, &["fsck", "--repair"]);
    assert!(!w.stored(&hex).await, "the cut came before the old file");

    run(&w.reader, &["pull", "origin"]);
    assert!(
        w.stored(&hex).await,
        "pull fetched what the cut repair lacked"
    );
    w.fsck_clean();
    assert!(w.incoming_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_server_that_moved_on_after_the_cut_still_sends_the_cut_history() {
    let w = world(false, false).await;
    let t = w.tip("feat");
    w.cut(1500, &["fetch", "origin", "feat"]);
    assert_cut_state(&w, &t).await;

    // The server's feat moves from T to T2.
    let a = w.author.path();
    run(a, &["branch", "switch", "feat"]);
    commit_files(a, &as_refs(&small_files("t2", 3)), "T2");
    run(a, &["push", "origin", "--all"]);
    let t2 = w.tip("feat");
    let _ = &w.server;

    run(&w.reader, &["fetch", "origin", "feat"]);
    assert_eq!(read_ref(&w.reader, "refs/remotes/origin/feat"), t2);
    w.fsck_clean();
    assert!(w.incoming_empty(), "T is complete now and cleared");
}

/// A listed tip whose object is absent may belong to a download another
/// process has just started (listed, tip not stored yet). While a download
/// holds `chunks.lock`, the re-test keeps it; once the lock is free, it goes.
#[test]
fn an_absent_listed_tip_is_kept_while_a_download_runs() {
    let dir = TempDir::new().unwrap();
    let repo = dir.path();
    run(repo, &["init", "-q"]);
    commit_files(repo, &[("a.txt", b"a\n".to_vec())], "c1");
    let absent = "ab".repeat(32);
    let incoming = repo.join(".takewhale/incoming");
    fs::write(&incoming, format!("{absent}\n")).unwrap();

    // Another process's download: shared `chunks.lock`.
    let lock = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(repo.join(".takewhale/chunks.lock"))
        .unwrap();
    lock.try_lock_shared().unwrap();
    let _ = takewhale(repo).arg("fsck").output().unwrap();
    assert!(
        fs::read_to_string(&incoming)
            .unwrap_or_default()
            .contains(&absent),
        "kept while a download holds chunks.lock"
    );

    drop(lock);
    let _ = takewhale(repo).arg("fsck").output().unwrap();
    assert!(!incoming.exists(), "cleared once no download runs");
}
