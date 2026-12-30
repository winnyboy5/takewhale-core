// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #236: a clone cut off during the small files resumes with only what is
//! still missing, instead of downloading every small file again.
//!
//! A real cut, with no hook in the product: a proxy between the CLI and an
//! in-process server closes the connection part way through the
//! `GET /objects/pack` answer. It also counts the bytes each run receives.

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

/// A proxy in front of the server. `received` counts every byte the client
/// gets back. While `cut_after` is non-zero, the first connection that asks
/// for `/objects/pack` is closed once that many bytes of its answer have gone
/// through, and `cut_after` is reset to zero. While `old_server` is set, the
/// structure capability is hidden from the client, as an older server would.
struct Proxy {
    url: String,
    received: Arc<AtomicU64>,
    cut_after: Arc<AtomicU64>,
    cut_done: Arc<AtomicBool>,
    old_server: Arc<AtomicBool>,
    /// While set, every connection is closed at once.
    down: Arc<AtomicBool>,
    /// While set, the next connection that asks for the pack gets no answer
    /// until this is cleared; `holding` says one is waiting.
    hold: Arc<AtomicBool>,
    holding: Arc<AtomicBool>,
}

async fn start_proxy(server: &str) -> Proxy {
    let upstream = server.trim_start_matches("http://").to_string();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let received = Arc::new(AtomicU64::new(0));
    let cut_after = Arc::new(AtomicU64::new(0));
    let cut_done = Arc::new(AtomicBool::new(false));
    let old_server = Arc::new(AtomicBool::new(false));
    let down = Arc::new(AtomicBool::new(false));
    let is_down = down.clone();
    let hold = Arc::new(AtomicBool::new(false));
    let holding = Arc::new(AtomicBool::new(false));
    let (held, waiting) = (hold.clone(), holding.clone());
    let (rx, cut, done, old) = (
        received.clone(),
        cut_after.clone(),
        cut_done.clone(),
        old_server.clone(),
    );
    tokio::spawn(async move {
        while let Ok((client, _)) = listener.accept().await {
            if is_down.load(Ordering::SeqCst) {
                continue;
            }
            let Ok(server) = TcpStream::connect(&upstream).await else {
                continue;
            };
            let (rx, cut, done, old) = (rx.clone(), cut.clone(), done.clone(), old.clone());
            let (held, waiting) = (held.clone(), waiting.clone());
            tokio::spawn(async move {
                let (mut cr, mut cw) = client.into_split();
                let (mut sr, mut sw) = server.into_split();
                // Set once this connection has asked for the pack.
                let asked = Arc::new(AtomicBool::new(false));
                let asked_up = asked.clone();
                let up = tokio::spawn(async move {
                    let mut buf = vec![0u8; 64 * 1024];
                    loop {
                        let n = match cr.read(&mut buf).await {
                            Ok(0) | Err(_) => break,
                            Ok(n) => n,
                        };
                        if String::from_utf8_lossy(&buf[..n]).contains("/objects/pack ") {
                            asked_up.store(true, Ordering::SeqCst);
                        }
                        if sw.write_all(&buf[..n]).await.is_err() {
                            break;
                        }
                    }
                });
                let mut buf = vec![0u8; 64 * 1024];
                let mut after_ask = 0u64;
                loop {
                    let n = match sr.read(&mut buf).await {
                        Ok(0) | Err(_) => break,
                        Ok(n) => n,
                    };
                    rx.fetch_add(n as u64, Ordering::SeqCst);
                    if asked.load(Ordering::SeqCst)
                        && held.load(Ordering::SeqCst)
                        && !waiting.swap(true, Ordering::SeqCst)
                    {
                        while held.load(Ordering::SeqCst) {
                            tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
                        }
                    }
                    if old.load(Ordering::SeqCst) {
                        // Same length, so Content-Length still holds.
                        let cap = takewhale_protocol::CAPABILITY_STRUCTURE.as_bytes();
                        let mut i = 0;
                        while i + cap.len() <= n {
                            if &buf[i..i + cap.len()] == cap {
                                buf[i + cap.len() - 1] = b'x';
                            }
                            i += 1;
                        }
                    }
                    if cw.write_all(&buf[..n]).await.is_err() {
                        break;
                    }
                    if asked.load(Ordering::SeqCst) {
                        after_ask += n as u64;
                        let limit = cut.load(Ordering::SeqCst);
                        if limit > 0 && after_ask >= limit {
                            cut.store(0, Ordering::SeqCst);
                            done.store(true, Ordering::SeqCst);
                            break;
                        }
                    }
                }
                up.abort();
            });
        }
    });
    Proxy {
        url,
        received,
        cut_after,
        cut_done,
        old_server,
        down,
        hold,
        holding,
    }
}

/// Every file under `dir` outside `.takewhale`, with its bytes.
fn tree_files(dir: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut out = std::collections::BTreeMap::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == ".takewhale") {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else {
                out.insert(
                    p.strip_prefix(dir).unwrap().to_path_buf(),
                    fs::read(&p).unwrap(),
                );
            }
        }
    }
    out
}

/// A pushed repository: 3 versions of 120 small files in 6 folders (each
/// version changes a third of them), and one large file if `large`.
async fn pushed_repo(large: bool) -> (String, TempDir) {
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let server = start_test_server(repos.path().to_path_buf()).await;
    let src = TempDir::new().unwrap();
    run(src.path(), &["init", "-q"]);
    for v in 0..3u64 {
        for i in 0..120u64 {
            if v > 0 && i % 3 != v {
                continue;
            }
            let dir = src.path().join(format!("shots/s{}", i % 6));
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join(format!("f{i}.bin")), noise(6000, v * 1000 + i)).unwrap();
        }
        if v == 0 && large {
            fs::write(src.path().join("plate.exr"), noise(12 << 20, 77)).unwrap();
        }
        run(src.path(), &["add", "."]);
        run(src.path(), &["commit", "-m", &format!("v{v}")]);
    }
    run(
        src.path(),
        &["remote", "add", "origin", &format!("{server}/media")],
    );
    run(src.path(), &["push", "origin", "--all"]);
    (server, repos)
}

/// The object files a clone stored (named by their 64-hex id), sorted.
fn object_files(repo: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![repo.join(".takewhale")];
    while let Some(d) = stack.pop() {
        let Ok(rd) = fs::read_dir(&d) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                stack.push(p);
            } else if p
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.len() == 64 && n.bytes().all(|b| b.is_ascii_hexdigit()))
                && p.components().any(|c| c.as_os_str() == "objects")
            {
                out.push(p);
            }
        }
    }
    out.sort();
    out
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_clone_resumes_with_only_what_is_missing() {
    let (server, _repos) = pushed_repo(false).await;
    let proxy = start_proxy(&server).await;
    let url = format!("{}/media", proxy.url);
    let parent = TempDir::new().unwrap();

    // An uninterrupted clone, for the bytes and the files to compare with.
    let full = parent.path().join("full");
    run(parent.path(), &["clone", &url, full.to_str().unwrap()]);
    let full_bytes = proxy.received.swap(0, Ordering::SeqCst);

    // Cut half way through the pack answer.
    let cut = parent.path().join("cut");
    proxy.cut_after.store(full_bytes / 2, Ordering::SeqCst);
    takewhale(parent.path())
        .args(["clone", &url, cut.to_str().unwrap()])
        .assert()
        .failure();
    assert!(
        proxy.cut_done.load(Ordering::SeqCst),
        "the proxy cut the pack"
    );
    let cut_bytes = proxy.received.swap(0, Ordering::SeqCst);
    assert!(
        cut.join(".takewhale").exists(),
        "the interrupted clone is kept"
    );

    assert!(
        cut.join(".takewhale/CLONE_IN_PROGRESS").exists(),
        "the cut clone can be resumed"
    );

    // Damage the tip version (always stored first) and two other objects
    // the first attempt stored, so none of them may be trusted on resume.
    let stored = object_files(&cut);
    assert!(
        stored.len() > 10,
        "{} objects stored before the cut",
        stored.len()
    );
    let tip = fs::read_to_string(full.join(".takewhale/refs/heads/main")).unwrap();
    let mut damage: Vec<&PathBuf> = vec![
        stored
            .iter()
            .find(|p| p.ends_with(tip.trim()))
            .expect("the tip version was stored before the cut"),
    ];
    for p in [&stored[stored.len() / 3], &stored[2 * stored.len() / 3]] {
        if !damage.contains(&p) {
            damage.push(p);
        }
    }
    for p in &damage {
        let mut bytes = fs::read(p).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xff;
        fs::write(p, bytes).unwrap();
    }

    // Resume.
    let out = takewhale(parent.path())
        .env("RUST_LOG", "takewhale_protocol=info,takewhale_cli=info")
        .args(["clone", &url, cut.to_str().unwrap()])
        .output()
        .unwrap();
    let log =
        String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
    for l in log.lines().filter(|l| l.contains("resume:")) {
        println!("{l}");
    }
    assert!(out.status.success(), "{log}");
    let damaged = format!("damaged={} ", damage.len());
    assert!(
        log.lines()
            .any(|l| l.contains("resume: asking only") && l.contains(&damaged)),
        "{damaged}: {log}"
    );
    let resume_bytes = proxy.received.swap(0, Ordering::SeqCst);

    run(&cut, &["fsck"]);
    assert_eq!(
        tree_files(&cut),
        tree_files(&full),
        "same files as an uninterrupted clone"
    );
    println!("full clone {full_bytes} B, cut after {cut_bytes} B, resume {resume_bytes} B");
    // Before #236 the resume received everything again (at least the full
    // clone's bytes). Now about what the cut left out, plus the versions and
    // folders if any were missing, plus two damaged objects.
    assert!(
        resume_bytes < full_bytes * 3 / 4,
        "resume received {resume_bytes} B of a {full_bytes} B clone"
    );
}

/// #236 with a large file whose manifest is there but one of whose pieces is
/// not (a manifest can land before the last pieces of a clone that is cut):
/// the resumed clone must not take the file as complete. The interrupted
/// state is made by hand from a finished clone: marker back, branch refs and
/// working tree gone, some small files and one piece of the large file gone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_completes_a_large_file_whose_manifest_landed_first() {
    let (server, _repos) = pushed_repo(true).await;
    let url = format!("{server}/media");
    let parent = TempDir::new().unwrap();
    let reference = parent.path().join("reference");
    run(parent.path(), &["clone", &url, reference.to_str().unwrap()]);
    let cut = parent.path().join("cut");
    run(parent.path(), &["clone", &url, cut.to_str().unwrap()]);

    let meta = cut.join(".takewhale");
    fs::write(
        meta.join("CLONE_IN_PROGRESS"),
        format!("url={url}\nbranch=main\n"),
    )
    .unwrap();
    for e in fs::read_dir(&cut).unwrap().flatten() {
        if e.file_name() != ".takewhale" {
            let p = e.path();
            if p.is_dir() {
                fs::remove_dir_all(&p).unwrap();
            } else {
                fs::remove_file(&p).unwrap();
            }
        }
    }
    let _ = fs::remove_file(meta.join("refs/heads/main"));
    let _ = fs::remove_dir_all(meta.join("refs/remotes/origin"));
    let storage = takewhale_cli::repo::create_storage_backend(&cut)
        .await
        .unwrap();
    assert!(
        !storage.list_objects("manifests/").await.unwrap().is_empty(),
        "the large file is stored in pieces"
    );
    let chunks = storage.list_objects("chunks/").await.unwrap();
    storage.delete(&chunks[chunks.len() / 2]).await.unwrap();
    drop(storage);
    // Damage a chain of three versions (v2, v1, v0): each is found only once
    // the one after it is fetched again, so this takes three structure
    // fetches.
    let chain = {
        let storage = takewhale_cli::repo::create_storage_backend(&reference)
            .await
            .unwrap();
        let odb = takewhale_versioning::ObjectDatabase::with_smart_compression(storage, 100);
        let parent_of = |oid| {
            let odb = &odb;
            async move {
                takewhale_versioning::Commit::read(odb, &oid)
                    .await
                    .unwrap()
                    .parents[0]
            }
        };
        let v2 = takewhale_versioning::Oid::from_hex(
            fs::read_to_string(reference.join(".takewhale/refs/heads/main"))
                .unwrap()
                .trim(),
        )
        .unwrap();
        let v1 = parent_of(v2).await;
        let v0 = parent_of(v1).await;
        [v2, v1, v0].map(|oid| oid.to_hex())
    };
    let objects = object_files(&cut);
    for hex in &chain {
        let p = objects
            .iter()
            .find(|p| p.ends_with(hex))
            .expect("every version is stored");
        let mut bytes = fs::read(p).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xff;
        fs::write(p, bytes).unwrap();
    }
    for p in objects
        .iter()
        .filter(|p| !chain.iter().any(|h| p.ends_with(h)))
        .step_by(5)
    {
        fs::remove_file(p).unwrap();
    }
    let storage = takewhale_cli::repo::create_storage_backend(&cut)
        .await
        .unwrap();
    assert!(
        !storage.list_objects("manifests/").await.unwrap().is_empty(),
        "the large file's manifest is kept"
    );
    drop(storage);

    let out = takewhale(parent.path())
        .env("RUST_LOG", "takewhale_protocol=info")
        .args(["clone", &url, cut.to_str().unwrap()])
        .output()
        .unwrap();
    let log =
        String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{log}");
    // The three damaged versions are found and the large file is fetched
    // again even though its manifest was kept.
    assert!(
        log.lines().any(|l| l.contains("resume: asking only")
            && l.contains("damaged=3 ")
            && l.trim_end().ends_with("large=1")),
        "{log}"
    );
    run(&cut, &["fsck"]);
    assert_eq!(tree_files(&cut), tree_files(&reference));
}

/// #257: a piece of a large file that is on disk but damaged (a cut write, a
/// bad sector) is read back by the resumed clone, dropped and fetched again,
/// so the clone ends fsck-clean. Before, the piece only had to exist.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_fetches_again_a_damaged_piece_of_a_large_file() {
    let (server, _repos) = pushed_repo(true).await;
    let url = format!("{server}/media");
    let parent = TempDir::new().unwrap();
    let reference = parent.path().join("reference");
    run(parent.path(), &["clone", &url, reference.to_str().unwrap()]);
    let cut = parent.path().join("cut");
    run(parent.path(), &["clone", &url, cut.to_str().unwrap()]);

    let meta = cut.join(".takewhale");
    fs::write(
        meta.join("CLONE_IN_PROGRESS"),
        format!("url={url}\nbranch=main\n"),
    )
    .unwrap();
    for e in fs::read_dir(&cut).unwrap().flatten() {
        if e.file_name() != ".takewhale" {
            let p = e.path();
            if p.is_dir() {
                fs::remove_dir_all(&p).unwrap();
            } else {
                fs::remove_file(&p).unwrap();
            }
        }
    }
    let _ = fs::remove_file(meta.join("refs/heads/main"));
    let _ = fs::remove_dir_all(meta.join("refs/remotes/origin"));
    let storage = takewhale_cli::repo::create_storage_backend(&cut)
        .await
        .unwrap();
    let chunks = storage.list_objects("chunks/").await.unwrap();
    let victim = &chunks[chunks.len() / 2];
    let mut bytes = storage.get(victim).await.unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    storage.put(victim, &bytes).await.unwrap();
    drop(storage);

    run(parent.path(), &["clone", &url, cut.to_str().unwrap()]);
    run(&cut, &["fsck"]);
    assert_eq!(tree_files(&cut), tree_files(&reference));
}

/// #236: against a server without the structure mode, a resumed clone still
/// completes the old way, fetching everything again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_clone_resumes_from_an_older_server() {
    let (server, _repos) = pushed_repo(false).await;
    let proxy = start_proxy(&server).await;
    proxy.old_server.store(true, Ordering::SeqCst);
    let url = format!("{}/media", proxy.url);
    let parent = TempDir::new().unwrap();
    let full = parent.path().join("full");
    run(parent.path(), &["clone", &url, full.to_str().unwrap()]);
    let full_bytes = proxy.received.swap(0, Ordering::SeqCst);

    let cut = parent.path().join("cut");
    proxy.cut_after.store(full_bytes / 2, Ordering::SeqCst);
    takewhale(parent.path())
        .args(["clone", &url, cut.to_str().unwrap()])
        .assert()
        .failure();
    assert!(
        proxy.cut_done.load(Ordering::SeqCst),
        "the proxy cut the pack"
    );
    assert!(
        cut.join(".takewhale/CLONE_IN_PROGRESS").exists(),
        "the cut clone can be resumed"
    );

    let out = takewhale(parent.path())
        .env("RUST_LOG", "takewhale_protocol=info")
        .args(["clone", &url, cut.to_str().unwrap()])
        .output()
        .unwrap();
    let log =
        String::from_utf8_lossy(&out.stderr).to_string() + &String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{log}");
    assert!(
        !log.contains("resume:"),
        "the older server has no structure mode: {log}"
    );
    run(&cut, &["fsck"]);
    assert_eq!(tree_files(&cut), tree_files(&full));
}

/// Push a new version of the large file, so the first one is history that a
/// partial clone leaves out.
fn push_new_plate(url: &str) {
    let parent = TempDir::new().unwrap();
    let author = parent.path().join("author");
    run(parent.path(), &["clone", url, author.to_str().unwrap()]);
    fs::write(author.join("plate.exr"), noise(12 << 20, 78)).unwrap();
    run(&author, &["add", "plate.exr"]);
    run(&author, &["commit", "-m", "new plate"]);
    run(&author, &["push", "origin", "--all"]);
}

async fn manifests(repo: &Path) -> Vec<String> {
    let storage = takewhale_cli::repo::create_storage_backend(repo)
        .await
        .unwrap();
    let mut keys = storage.list_objects("manifests/").await.unwrap();
    keys.sort();
    keys
}

/// #236: a cut partial clone resumes too: it fetches the rest, and the large
/// files it leaves out stay left out.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_partial_clone_resumes_with_only_what_is_missing() {
    let (server, _repos) = pushed_repo(true).await;
    push_new_plate(&format!("{server}/media"));
    let proxy = start_proxy(&server).await;
    let url = format!("{}/media", proxy.url);
    let parent = TempDir::new().unwrap();

    let full = parent.path().join("full");
    run(
        parent.path(),
        &["clone", "--partial", &url, full.to_str().unwrap()],
    );
    let full_bytes = proxy.received.swap(0, Ordering::SeqCst);

    // Cut in the small files.
    let cut = parent.path().join("cut");
    proxy.cut_after.store(400_000, Ordering::SeqCst);
    let args = ["clone", "--partial", &url, cut.to_str().unwrap()];
    takewhale(parent.path()).args(args).assert().failure();
    assert!(proxy.cut_done.load(Ordering::SeqCst), "the pack was cut");
    let stored = object_files(&cut).len();
    assert!(stored > 10, "{stored} objects stored before the cut");
    proxy.received.swap(0, Ordering::SeqCst);

    run(parent.path(), &args);
    let resume_bytes = proxy.received.swap(0, Ordering::SeqCst);
    println!("partial clone {full_bytes} B, resume {resume_bytes} B");
    assert!(
        resume_bytes + 200_000 < full_bytes,
        "resume received {resume_bytes} B of a {full_bytes} B partial clone"
    );
    assert_eq!(
        manifests(&cut).await,
        manifests(&full).await,
        "the old version of the large file stays left out"
    );
    assert_eq!(object_files(&cut).len(), object_files(&full).len());
    run(&cut, &["fsck"]);
    assert_eq!(tree_files(&cut), tree_files(&full));
}

/// #236: the same command without `--partial` makes the cut clone a full one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_partial_clone_resumes_as_a_full_one_without_the_flag() {
    let (server, _repos) = pushed_repo(true).await;
    push_new_plate(&format!("{server}/media"));
    let proxy = start_proxy(&server).await;
    let url = format!("{}/media", proxy.url);
    let parent = TempDir::new().unwrap();
    let full = parent.path().join("full");
    run(parent.path(), &["clone", &url, full.to_str().unwrap()]);

    let cut = parent.path().join("cut");
    proxy.cut_after.store(400_000, Ordering::SeqCst);
    takewhale(parent.path())
        .args(["clone", "--partial", &url, cut.to_str().unwrap()])
        .assert()
        .failure();
    assert!(proxy.cut_done.load(Ordering::SeqCst), "the pack was cut");

    run(parent.path(), &["clone", &url, cut.to_str().unwrap()]);
    assert_eq!(manifests(&cut).await, manifests(&full).await);
    assert!(takewhale_versioning::partial::load_promised(&cut).is_empty());
    assert!(!takewhale_versioning::partial::is_partial(&cut));
    run(&cut, &["fsck"]);
    assert_eq!(tree_files(&cut), tree_files(&full));
}

/// #257: a piece a cut partial clone holds is damaged. With the large file's
/// manifest there, the clone download reads it back; without it (cut while the
/// checkout was fetching), the on-demand fetch does.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_partial_resume_fetches_again_a_damaged_piece() {
    let (server, _repos) = pushed_repo(true).await;
    let url = format!("{server}/media");
    for manifest_held in [true, false] {
        let parent = TempDir::new().unwrap();
        let cut = parent.path().join("cut");
        let args = ["clone", "--partial", &url, cut.to_str().unwrap()];
        run(parent.path(), &args);
        let reference = tree_files(&cut);

        let meta = cut.join(".takewhale");
        fs::write(
            meta.join("CLONE_IN_PROGRESS"),
            format!("url={url}\nbranch=main\n"),
        )
        .unwrap();
        for e in fs::read_dir(&cut).unwrap().flatten() {
            if e.file_name() != ".takewhale" {
                let p = e.path();
                if p.is_dir() {
                    fs::remove_dir_all(&p).unwrap();
                } else {
                    fs::remove_file(&p).unwrap();
                }
            }
        }
        let _ = fs::remove_file(meta.join("refs/heads/main"));
        let _ = fs::remove_dir_all(meta.join("refs/remotes/origin"));
        let held = manifests(&cut).await;
        let storage = takewhale_cli::repo::create_storage_backend(&cut)
            .await
            .unwrap();
        if !manifest_held {
            for key in held {
                storage.delete(&key).await.unwrap();
            }
        }
        let chunks = storage.list_objects("chunks/").await.unwrap();
        let victim = &chunks[chunks.len() / 2];
        let mut bytes = storage.get(victim).await.unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xff;
        storage.put(victim, &bytes).await.unwrap();
        drop(storage);

        let out = takewhale(parent.path()).args(args).output().unwrap();
        assert!(
            out.status.success(),
            "manifest held: {manifest_held}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        run(&cut, &["fsck"]);
        assert_eq!(tree_files(&cut), reference);
    }
}

/// #236: a resume that fails before the download keeps the earlier one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_that_cannot_reach_the_server_keeps_the_clone() {
    let (server, _repos) = pushed_repo(false).await;
    let proxy = start_proxy(&server).await;
    let url = format!("{}/media", proxy.url);
    let parent = TempDir::new().unwrap();
    let cut = parent.path().join("cut");
    let args = ["clone", &url, cut.to_str().unwrap()];
    proxy.cut_after.store(300_000, Ordering::SeqCst);
    takewhale(parent.path()).args(args).assert().failure();
    assert!(proxy.cut_done.load(Ordering::SeqCst), "the pack was cut");
    let stored = object_files(&cut);
    assert!(stored.len() > 10, "{} objects stored", stored.len());

    proxy.down.store(true, Ordering::SeqCst);
    let out = takewhale(parent.path()).args(args).output().unwrap();
    assert!(!out.status.success());
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("kept partial clone"), "{text}");
    assert_eq!(object_files(&cut), stored);
    assert!(cut.join(".takewhale/CLONE_IN_PROGRESS").exists());

    proxy.down.store(false, Ordering::SeqCst);
    proxy.received.store(0, Ordering::SeqCst);
    run(parent.path(), &args);
    let resumed = proxy.received.swap(0, Ordering::SeqCst);
    let full = parent.path().join("full");
    run(parent.path(), &["clone", &url, full.to_str().unwrap()]);
    let all = proxy.received.load(Ordering::SeqCst);
    assert!(resumed + 100_000 < all, "resume {resumed} B of {all} B");
    run(&cut, &["fsck"]);
    assert_eq!(tree_files(&cut), tree_files(&full));
}

/// Everything in a clone's control folder but its lock files.
fn state(clone: &Path) -> std::collections::BTreeMap<PathBuf, Vec<u8>> {
    let mut files = tree_files(&clone.join(".takewhale"));
    files.retain(|p, _| p.extension().is_none_or(|e| e != "lock"));
    files
}

/// `takewhale` with its at-rest master in `keyfile`: no OS keychain.
fn keyed(dir: &Path, keyfile: &Path) -> Command {
    let mut c = takewhale(dir);
    c.env("TAKEWHALE_ENCRYPTION_KEYFILE", keyfile)
        .env("TAKEWHALE_NO_KEYRING", "1");
    c
}

fn keyfile(dir: &Path, byte: u8) -> PathBuf {
    let path = dir.join(format!("master-{byte}"));
    fs::write(&path, format!("{byte:02x}").repeat(32)).unwrap();
    path
}

async fn start_escrow_server(repos_dir: PathBuf) -> String {
    let master = takewhale_security::encryption::EncryptionKey::from_bytes(vec![0xa7; 32]).unwrap();
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = takewhale_server::AppState::new(repos_dir).with_encryption_master(Some(master));
    let app = takewhale_server::create_router(Arc::new(state));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

/// A server with an escrow and one pushed repository, encrypted or not.
async fn escrow_repo(work: &Path, key: Option<&Path>) -> (String, TempDir) {
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let server = start_escrow_server(repos.path().to_path_buf()).await;
    push_files(work, &server, key);
    (server, repos)
}

/// Push a new repository to `<server>/media`, encrypted under `key` if given.
fn push_files(work: &Path, server: &str, key: Option<&Path>) {
    let src = TempDir::new().unwrap();
    let master = key.map_or_else(|| keyfile(work, 0x11), Path::to_path_buf);
    let run = |args: &[&str]| {
        keyed(src.path(), &master).args(args).assert().success();
    };
    run(&["init", "-q"]);
    if key.is_some() {
        run(&["key", "init"]);
    }
    for i in 0..120u64 {
        fs::write(src.path().join(format!("f{i}.bin")), noise(6000, i)).unwrap();
    }
    run(&["add", "."]);
    run(&["commit", "-m", "v0"]);
    run(&["remote", "add", "origin", &format!("{server}/media")]);
    run(&["push", "origin", "--all"]);
}

/// Clone `url` into `cut`, stopped in the pack.
async fn cut_clone(work: &Path, proxy: &Proxy, key: &Path, cut: &Path) -> String {
    let url = format!("{}/media", proxy.url);
    proxy.cut_after.store(300_000, Ordering::SeqCst);
    keyed(work, key)
        .args(["clone", &url, cut.to_str().unwrap()])
        .assert()
        .failure();
    assert!(proxy.cut_done.load(Ordering::SeqCst), "the pack was cut");
    assert!(object_files(cut).len() > 10);
    url
}

/// #236: the key the first attempt stored is used again.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cut_encrypted_clone_resumes() {
    let work = TempDir::new().unwrap();
    let key = keyfile(work.path(), 0x11);
    let (server, _repos) = escrow_repo(work.path(), Some(&key)).await;
    let proxy = start_proxy(&server).await;
    let cut = work.path().join("cut");
    let url = cut_clone(work.path(), &proxy, &key, &cut).await;
    let key_file = fs::read(cut.join(".takewhale/encryption-key")).unwrap();

    keyed(work.path(), &key)
        .args(["clone", &url, cut.to_str().unwrap()])
        .assert()
        .success();
    assert_eq!(
        fs::read(cut.join(".takewhale/encryption-key")).unwrap(),
        key_file
    );
    keyed(&cut, &key).args(["fsck"]).assert().success();
    let full = work.path().join("full");
    keyed(work.path(), &key)
        .args(["clone", &url, full.to_str().unwrap()])
        .assert()
        .success();
    assert_eq!(tree_files(&cut), tree_files(&full));
}

/// #236: a key that is not the server's, or cannot be opened, stops the
/// resume and changes nothing.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_with_the_wrong_key_changes_nothing() {
    let work = TempDir::new().unwrap();
    let key = keyfile(work.path(), 0x11);
    let (server, _repos) = escrow_repo(work.path(), Some(&key)).await;
    let proxy = start_proxy(&server).await;
    let cut = work.path().join("cut");
    let url = cut_clone(work.path(), &proxy, &key, &cut).await;
    let args = ["clone", &url, cut.to_str().unwrap()];
    let refused = |master: &Path, says: &str| {
        let before = state(&cut);
        let out = keyed(work.path(), master).args(args).output().unwrap();
        let text = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && text.contains(says),
            "{says}: {text}"
        );
        assert!(state(&cut) == before, "{says}");
    };

    // A master that does not open the stored key.
    refused(&keyfile(work.path(), 0x22), "could not unlock");

    // Another repository's key in its place.
    let other = work.path().join("other");
    fs::create_dir_all(&other).unwrap();
    keyed(&other, &key).args(["init", "-q"]).assert().success();
    keyed(&other, &key).args(["key", "init"]).assert().success();
    fs::copy(
        other.join(".takewhale/encryption-key"),
        cut.join(".takewhale/encryption-key"),
    )
    .unwrap();
    refused(&key, "DIFFERENT");
}

/// #236: the server takes no key for a project holding plain data, but the
/// project can be deleted and made again, encrypted, at the same address.
/// Resuming would then mix plain and sealed objects.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_plain_clone_is_not_resumed_under_a_new_key() {
    let work = TempDir::new().unwrap();
    let key = keyfile(work.path(), 0x11);
    let (server, repos) = escrow_repo(work.path(), None).await;
    let proxy = start_proxy(&server).await;
    let cut = work.path().join("cut");
    let url = cut_clone(work.path(), &proxy, &key, &cut).await;
    fs::remove_dir_all(repos.path().join("media")).unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    push_files(work.path(), &server, Some(&key));

    let before = state(&cut);
    let out = keyed(work.path(), &key)
        .args(["clone", &url, cut.to_str().unwrap()])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{text}");
    assert!(text.contains("but no encryption key"), "{text}");
    assert!(state(&cut) == before, "{text}");
}

/// #236: a second resume of the same clone is refused while one runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_resume_is_refused_while_one_holds_the_clone() {
    let (server, _repos) = pushed_repo(false).await;
    let proxy = start_proxy(&server).await;
    let url = format!("{}/media", proxy.url);
    let parent = TempDir::new().unwrap();
    let cut = parent.path().join("cut");
    let args = ["clone", &url, cut.to_str().unwrap()];
    proxy.cut_after.store(100_000, Ordering::SeqCst);
    takewhale(parent.path()).args(args).assert().failure();
    assert!(proxy.cut_done.load(Ordering::SeqCst), "fixture: not cut");

    // What the running resume holds.
    let held = fs::File::create(cut.join(".takewhale/command.lock")).unwrap();
    held.lock().unwrap();
    let before = object_files(&cut);
    let out = takewhale(parent.path()).args(args).assert().failure();
    let err = String::from_utf8_lossy(&out.get_output().stderr).to_string();
    assert!(err.contains("Another takewhale command"), "{err}");
    assert_eq!(object_files(&cut), before, "it changed the clone");

    drop(held);
    takewhale(parent.path()).args(args).assert().success();
}

/// #236: a resume that waited out another run does not write into the clone
/// that run has finished.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_stops_when_the_clone_was_finished_while_it_waited() {
    let (server, _repos) = pushed_repo(false).await;
    let proxy = start_proxy(&server).await;
    let url = format!("{}/media", proxy.url);
    let parent = TempDir::new().unwrap();
    let cut = parent.path().join("cut");
    let args = ["clone", &url, cut.to_str().unwrap()];
    proxy.cut_after.store(100_000, Ordering::SeqCst);
    takewhale(parent.path()).args(args).assert().failure();
    assert!(proxy.cut_done.load(Ordering::SeqCst), "fixture: not cut");

    // The first run: it holds the lock while the second one reads the marker.
    let held = fs::File::create(cut.join(".takewhale/command.lock")).unwrap();
    held.lock().unwrap();
    let mut second = std::process::Command::new(env!("CARGO_BIN_EXE_takewhale"))
        .env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .current_dir(parent.path())
        .args(args)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    // "Cloning into" is printed right before the marker is read. The second
    // after it covers that read; the wait for the lock is 10 s.
    let mut stdout = std::io::BufReader::new(second.stdout.take().unwrap());
    let mut line = String::new();
    while !line.contains("Cloning into") {
        line.clear();
        let read = std::io::BufRead::read_line(&mut stdout, &mut line).unwrap();
        assert!(read > 0, "the second run ended early");
    }
    tokio::time::sleep(tokio::time::Duration::from_secs(1)).await;
    // It finishes, the user edits a file, and it lets go.
    let edited = cut.join("shots/s0/f0.bin");
    fs::create_dir_all(edited.parent().unwrap()).unwrap();
    fs::write(&edited, "edited since").unwrap();
    fs::remove_file(cut.join(".takewhale/CLONE_IN_PROGRESS")).unwrap();
    drop(held);

    let out = second.wait_with_output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(!out.status.success(), "{err}");
    assert!(err.contains("finished or removed by another run"), "{err}");
    assert_eq!(fs::read(&edited).unwrap(), b"edited since");
    assert!(cut.join(".takewhale/config.toml").exists());
}

/// #236: a second run is refused while the first, fresh clone still runs.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_second_run_is_refused_while_a_fresh_clone_runs() {
    let (server, _repos) = pushed_repo(false).await;
    let proxy = start_proxy(&server).await;
    let url = format!("{}/media", proxy.url);
    let parent = TempDir::new().unwrap();
    let dir = parent.path().join("c");
    let args = ["clone", &url, dir.to_str().unwrap()];
    proxy.hold.store(true, Ordering::SeqCst);
    let mut first = takewhale(parent.path());
    first.args(args);
    let first = std::thread::spawn(move || first.output().unwrap());
    while !proxy.holding.load(Ordering::SeqCst) {
        assert!(!first.is_finished(), "fixture: not held");
        tokio::time::sleep(tokio::time::Duration::from_millis(50)).await;
    }

    let second = takewhale(parent.path()).args(args).output().unwrap();
    proxy.hold.store(false, Ordering::SeqCst);
    let first = first.join().unwrap();
    let err = String::from_utf8_lossy(&second.stderr).to_string();
    assert!(!second.status.success(), "{err}");
    assert!(err.contains("Another takewhale command"), "{err}");
    let err = String::from_utf8_lossy(&first.stderr).to_string();
    assert!(first.status.success(), "{err}");
    run(&dir, &["fsck"]);
}

/// A fresh clone that fails before any data still removes its folder.
#[test]
fn a_fresh_clone_that_fails_early_leaves_no_folder() {
    let parent = TempDir::new().unwrap();
    let dir = parent.path().join("c");
    takewhale(parent.path())
        .args(["clone", "http://127.0.0.1:1/media", dir.to_str().unwrap()])
        .assert()
        .failure();
    assert!(!dir.exists());
}

// ---- #274: a key file from another project -------------------------------

/// Put the key file of a fresh project (same master) over `repo`'s own.
fn swap_in_another_projects_key(work: &Path, master: &Path, repo: &Path) {
    let other = work.join("other");
    fs::create_dir_all(&other).unwrap();
    keyed(&other, master)
        .args(["init", "-q"])
        .assert()
        .success();
    keyed(&other, master)
        .args(["key", "init"])
        .assert()
        .success();
    fs::copy(
        other.join(".takewhale/encryption-key"),
        repo.join(".takewhale/encryption-key"),
    )
    .unwrap();
}

/// Runs `args` in `dir` and expects "wrong key file" with `clone`'s control
/// folder byte for byte as it was.
fn stops_on_wrong_key(dir: &Path, master: &Path, clone: &Path, args: &[&str]) {
    let before = state(clone);
    let out = keyed(dir, master).args(args).output().unwrap();
    let text = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{args:?} succeeded: {text}");
    assert!(text.contains("wrong key file"), "{args:?}: {text}");
    assert!(state(clone) == before, "{args:?} changed the clone: {text}");
}

/// #274: a resumed clone against a server that holds no key (so the key is
/// compared with nothing on the server), with another project's key file in
/// the clone, stops before it touches what is stored. The clone is pointed at
/// a second server over the same repositories that has no escrow.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_resume_with_a_swapped_key_and_no_key_on_the_server_changes_nothing() {
    let work = TempDir::new().unwrap();
    let key = keyfile(work.path(), 0x11);
    let (server, repos) = escrow_repo(work.path(), Some(&key)).await;
    let proxy = start_proxy(&server).await;
    let cut = work.path().join("cut");
    cut_clone(work.path(), &proxy, &key, &cut).await;
    let plain = format!(
        "{}/media",
        start_test_server(repos.path().to_path_buf()).await
    );
    fs::write(
        cut.join(".takewhale/CLONE_IN_PROGRESS"),
        format!("url={plain}\nbranch=main\n"),
    )
    .unwrap();
    swap_in_another_projects_key(work.path(), &key, &cut);
    stops_on_wrong_key(
        work.path(),
        &key,
        &cut,
        &["clone", &plain, cut.to_str().unwrap()],
    );
}

/// #274: `pull` with another project's key file stops at the store, before
/// it asks the server anything; the same pull with the project's own key works.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pull_with_a_swapped_key_writes_nothing() {
    let work = TempDir::new().unwrap();
    let key = keyfile(work.path(), 0x11);
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let server = start_escrow_server(repos.path().to_path_buf()).await;
    let src = work.path().join("src");
    fs::create_dir_all(&src).unwrap();
    let run_src = |args: &[&str]| keyed(&src, &key).args(args).assert().success();
    run_src(&["init", "-q"]);
    run_src(&["key", "init"]);
    fs::write(src.join("a.bin"), noise(6000, 1)).unwrap();
    run_src(&["add", "."]);
    run_src(&["commit", "-m", "v0"]);
    run_src(&["remote", "add", "origin", &format!("{server}/media")]);
    run_src(&["push", "origin", "--all"]);
    let (clone, right) = (work.path().join("clone"), work.path().join("right"));
    for dir in [&clone, &right] {
        keyed(work.path(), &key)
            .args(["clone", &format!("{server}/media"), dir.to_str().unwrap()])
            .assert()
            .success();
    }
    fs::write(src.join("b.bin"), noise(6000, 2)).unwrap();
    run_src(&["add", "."]);
    run_src(&["commit", "-m", "v1"]);
    run_src(&["push", "origin", "--all"]);

    swap_in_another_projects_key(work.path(), &key, &clone);
    stops_on_wrong_key(&clone, &key, &clone, &["pull"]);
    // The same pull with the project's own key brings the new version.
    keyed(&right, &key).args(["pull"]).assert().success();
    assert_eq!(fs::read(right.join("b.bin")).unwrap(), noise(6000, 2));
}

/// #274: in a partial clone, reading an older version downloads its large
/// file on demand. With another project's key file nothing is downloaded.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_on_demand_download_with_a_swapped_key_writes_nothing() {
    let work = TempDir::new().unwrap();
    let key = keyfile(work.path(), 0x11);
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let server = start_escrow_server(repos.path().to_path_buf()).await;
    let src = work.path().join("src");
    fs::create_dir_all(&src).unwrap();
    let run_src = |args: &[&str]| keyed(&src, &key).args(args).assert().success();
    run_src(&["init", "-q"]);
    run_src(&["key", "init"]);
    for v in 0..2u64 {
        fs::write(src.join("plate.exr"), noise(12 << 20, 70 + v)).unwrap();
        run_src(&["add", "."]);
        run_src(&["commit", "-m", &format!("v{v}")]);
    }
    run_src(&["remote", "add", "origin", &format!("{server}/media")]);
    run_src(&["push", "origin", "--all"]);
    let part = work.path().join("part");
    keyed(work.path(), &key)
        .args([
            "clone",
            "--partial",
            &format!("{server}/media"),
            part.to_str().unwrap(),
        ])
        .assert()
        .success();

    swap_in_another_projects_key(work.path(), &key, &part);
    stops_on_wrong_key(
        &part,
        &key,
        &part,
        &["restore", "--source", "HEAD~1", "-y", "plate.exr"],
    );
}
