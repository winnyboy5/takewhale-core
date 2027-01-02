// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! `fsck --repair` restores a damaged object from the remote when neither the
//! working file nor a pack has a good copy, and says why when it cannot.

use assert_cmd::Command;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use takewhale_versioning::{ObjectDatabase, ObjectType, Oid};
use tempfile::TempDir;
use tokio::net::TcpListener;

#[allow(deprecated)]
fn takewhale() -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com");
    c
}

async fn start_test_server(repos_dir: PathBuf) -> (String, tokio::task::JoinHandle<()>) {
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

fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(files_under(&p));
        } else {
            out.push(p);
        }
    }
    out
}

fn object_files(repo: &Path) -> BTreeSet<PathBuf> {
    files_under(&repo.join(".takewhale/objects"))
        .into_iter()
        .collect()
}

fn run(repo: &Path, args: &[&str]) {
    takewhale().args(args).current_dir(repo).assert().success();
}

fn random_bytes(n: usize) -> Vec<u8> {
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn fsck(repo: &Path, args: &[&str]) -> (bool, String) {
    let out = takewhale()
        .arg("fsck")
        .args(args)
        .current_dir(repo)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

/// Commit and push `name`, damage one stored object of it, delete the working
/// file. Returns the original bytes. `pick` chooses the object file to damage.
fn pushed_and_damaged(
    repo: &Path,
    url: &str,
    name: &str,
    size: usize,
    pick: impl Fn(&[PathBuf]) -> PathBuf,
) -> Vec<u8> {
    run(repo, &["init", "-q"]);
    let data = random_bytes(size);
    std::fs::write(repo.join(name), &data).unwrap();
    let before = object_files(repo);
    run(repo, &["add", name]);
    let added: Vec<PathBuf> = object_files(repo).difference(&before).cloned().collect();
    run(repo, &["commit", "-m", "c"]);
    run(repo, &["remote", "add", "origin", url]);
    run(repo, &["push", "-u", "origin"]);

    let victim = pick(&added);
    let mut bytes = std::fs::read(&victim).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    std::fs::write(&victim, bytes).unwrap();
    std::fs::remove_file(repo.join(name)).unwrap();
    data
}

async fn repair_from_remote(name: &str, size: usize, pick: fn(&[PathBuf]) -> PathBuf) {
    let repos = TempDir::new().unwrap();
    let (base, _server) = start_test_server(repos.path().to_path_buf()).await;
    std::fs::create_dir_all(repos.path().join("r")).unwrap();
    let work = TempDir::new().unwrap();
    let repo = work.path();
    let data = pushed_and_damaged(repo, &format!("{base}/r"), name, size, pick);

    let (ok, text) = fsck(repo, &["--repair"]);
    assert!(ok, "the remote has a good copy: {text}");
    assert!(
        files_under(&repo.join(".takewhale/quarantine")).is_empty(),
        "restored, so the quarantined copy goes: {text}"
    );
    let (ok, text) = fsck(repo, &["--full"]);
    assert!(ok, "{text}");
    run(repo, &["reset", "--hard", "HEAD"]);
    assert_eq!(std::fs::read(repo.join(name)).unwrap(), data);
}

fn only_object(added: &[PathBuf]) -> PathBuf {
    assert_eq!(added.len(), 1, "fixture: add should write exactly the blob");
    added[0].clone()
}

fn a_chunk(added: &[PathBuf]) -> PathBuf {
    added
        .iter()
        .find(|p| p.components().any(|c| c.as_os_str() == "chunks"))
        .expect("fixture: file was not chunked")
        .clone()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_restores_a_damaged_blob_from_the_remote() {
    repair_from_remote("photo.bin", 64 * 1024, only_object).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_restores_a_damaged_chunk_from_the_remote() {
    repair_from_remote("big.bin", 6 * 1024 * 1024, a_chunk).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_says_so_when_the_server_cannot_be_reached() {
    let repos = TempDir::new().unwrap();
    let (base, server) = start_test_server(repos.path().to_path_buf()).await;
    std::fs::create_dir_all(repos.path().join("r")).unwrap();
    let work = TempDir::new().unwrap();
    let repo = work.path();
    pushed_and_damaged(
        repo,
        &format!("{base}/r"),
        "photo.bin",
        64 * 1024,
        only_object,
    );
    server.abort();
    // Not the stopped server's own address: another test's server may get that port.
    run(
        repo,
        &["remote", "set-url", "origin", "http://127.0.0.1:1/r"],
    );

    let (ok, text) = fsck(repo, &["--repair"]);
    assert!(!ok, "nothing could restore it: {text}");
    assert!(text.contains("could not be reached"), "{text}");
    assert!(text.contains("photo.bin"), "{text}");
    assert_eq!(files_under(&repo.join(".takewhale/quarantine")).len(), 1);
    assert!(!fsck(repo, &[]).0, "still red");
}

#[test]
fn fsck_repair_without_a_remote_says_none_is_configured() {
    let work = TempDir::new().unwrap();
    let repo = work.path();
    run(repo, &["init", "-q"]);
    let data = random_bytes(64 * 1024);
    std::fs::write(repo.join("photo.bin"), &data).unwrap();
    let before = object_files(repo);
    run(repo, &["add", "photo.bin"]);
    let added: Vec<PathBuf> = object_files(repo).difference(&before).cloned().collect();
    run(repo, &["commit", "-m", "c"]);
    let mut bytes = std::fs::read(&added[0]).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    std::fs::write(&added[0], bytes).unwrap();
    std::fs::remove_file(repo.join("photo.bin")).unwrap();

    let (ok, text) = fsck(repo, &["--repair"]);
    assert!(!ok, "{text}");
    assert!(text.contains("No remote is configured"), "{text}");
}

/// A branch whose commit is gone locally but still on the server: repair
/// removes the broken ref, fetches the commit, and puts the saved ref value back.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_puts_a_ref_back_when_the_remote_has_its_commit() {
    let repos = TempDir::new().unwrap();
    let (base, _server) = start_test_server(repos.path().to_path_buf()).await;
    std::fs::create_dir_all(repos.path().join("r")).unwrap();
    let work = TempDir::new().unwrap();
    let repo = work.path();
    run(repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "a").unwrap();
    run(repo, &["add", "a.txt"]);
    run(repo, &["commit", "-m", "a"]);
    run(repo, &["remote", "add", "origin", &format!("{base}/r")]);
    run(repo, &["push", "-u", "origin"]);
    run(repo, &["branch", "create", "feature"]);
    run(repo, &["branch", "switch", "feature"]);
    std::fs::write(repo.join("b.txt"), "b").unwrap();
    run(repo, &["add", "b.txt"]);
    let before = object_files(repo);
    run(repo, &["commit", "-m", "b"]);
    let made: Vec<PathBuf> = object_files(repo).difference(&before).cloned().collect();
    run(repo, &["push", "-u", "origin"]);
    run(repo, &["branch", "switch", "main"]);
    for f in &made {
        std::fs::remove_file(f).unwrap();
    }

    let (ok, text) = fsck(repo, &["--repair"]);
    assert!(ok, "the server has the commit: {text}");
    let (ok, text) = fsck(repo, &["--full"]);
    assert!(ok, "{text}");
    let out = takewhale()
        .args(["branch", "list"])
        .current_dir(repo)
        .output()
        .unwrap();
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("feature"),
        "the branch must be back"
    );
    assert!(
        files_under(&repo.join(".takewhale/quarantine")).is_empty(),
        "the saved ref goes once the ref is back"
    );
}

/// A damaged commit or tree has no referencing file, but the remote still
/// has it: the remote step must run for it too.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_restores_a_damaged_commit_from_the_remote() {
    let repos = TempDir::new().unwrap();
    let (base, _server) = start_test_server(repos.path().to_path_buf()).await;
    std::fs::create_dir_all(repos.path().join("r")).unwrap();
    let work = TempDir::new().unwrap();
    let repo = work.path();
    run(repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "a").unwrap();
    run(repo, &["add", "a.txt"]);
    let before = object_files(repo);
    run(repo, &["commit", "-m", "a"]);
    let made: Vec<PathBuf> = object_files(repo).difference(&before).cloned().collect();
    run(repo, &["remote", "add", "origin", &format!("{base}/r")]);
    run(repo, &["push", "-u", "origin"]);
    for f in &made {
        let mut bytes = std::fs::read(f).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        std::fs::write(f, bytes).unwrap();
    }

    let (ok, text) = fsck(repo, &["--repair"]);
    assert!(ok, "the server has them: {text}");
    let (ok, text) = fsck(repo, &["--full"]);
    assert!(ok, "{text}");
}

/// #257: a lost piece is judged by the piece, not by a file's difference of
/// the same id.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_judges_a_lost_piece_by_the_piece() {
    // `loose`: the file is a plain loose object, not a difference. `later`:
    // the server is out of reach on the first run.
    for (loose, remote_has_it, later) in [
        (false, false, false),
        (false, true, false),
        (false, true, true),
        (true, false, false),
        (true, true, false),
        (true, true, true),
    ] {
        let repos = TempDir::new().unwrap();
        let (base, _server) = start_test_server(repos.path().to_path_buf()).await;
        std::fs::create_dir_all(repos.path().join("r")).unwrap();
        let work = TempDir::new().unwrap();
        let repo = work.path();
        pushed_and_damaged(
            repo,
            &format!("{base}/r"),
            "big.bin",
            6 * 1024 * 1024,
            a_chunk,
        );
        let storage = takewhale_cli::repo::create_storage_backend(repo)
            .await
            .unwrap();
        let odb = ObjectDatabase::with_smart_compression(storage.clone(), 10);

        // Store the damaged piece's bytes as a whole file too. The piece is
        // the one that no longer reads.
        let mut id = None;
        for key in storage.list_objects("chunks/").await.unwrap() {
            let oid = Oid::from_hex(&key.replace("chunks/", "").replace('/', "")).unwrap();
            if odb.get_chunk(&oid).await.is_err() {
                id = Some(oid);
            }
        }
        let id = id.expect("fixture: a damaged piece");
        // The damaged byte flipped back gives the piece again.
        let full = format!("chunks/{}", id.to_hex());
        let damaged = storage.get(&full).await.unwrap();
        let mut good = damaged.clone();
        good[damaged.len() / 2] ^= 0xFF;
        storage.put(&full, &good).await.unwrap();
        let piece = ObjectDatabase::with_smart_compression(storage.clone(), 10)
            .get_chunk(&id)
            .await
            .unwrap();
        let base_id = odb
            .write(ObjectType::Blob, &piece[..piece.len() - 100])
            .await
            .unwrap();
        // The loose full copy of the piece would win over a new file.
        storage.delete(&full).await.unwrap();
        if loose {
            odb.write(ObjectType::Blob, &piece).await.unwrap();
        } else {
            odb.write_delta_against_base(ObjectType::Blob, &piece, "a.txt", base_id)
                .await
                .unwrap()
                .expect("stored as a difference");
        }
        storage.put(&full, &damaged).await.unwrap();
        if !remote_has_it {
            for f in files_under(repos.path()) {
                if f.components()
                    .any(|c| c.as_os_str() == "chunks" || c.as_os_str() == "packs")
                {
                    std::fs::remove_file(f).unwrap();
                }
            }
        }

        if later {
            let url = format!("{base}/r");
            run(
                repo,
                &["remote", "set-url", "origin", "http://127.0.0.1:1/r"],
            );
            let (ok, text) = fsck(repo, &["--repair"]);
            assert!(!ok, "{text}");
            run(repo, &["remote", "set-url", "origin", &url]);
        }
        let (ok, text) = fsck(repo, &["--repair"]);
        assert_eq!(ok, remote_has_it, "loose {loose}, later {later}: {text}");
        if loose {
            let kept = storage.exists(&id.to_hex()).await.unwrap();
            assert!(kept, "the file moved: {text}");
        }
        let read = ObjectDatabase::with_smart_compression(storage, 10)
            .get_chunk(&id)
            .await;
        assert_eq!(read.ok(), remote_has_it.then_some(piece), "{text}");
        if !remote_has_it {
            assert!(text.contains("big.bin"), "{text}");
            assert!(!text.contains("Restored"), "{text}");
        }
    }
}

/// #251: the branch's remote is tried, also when none is called origin, and a
/// partial clone's own remote comes before it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_follows_a_renamed_remote() {
    let repos = TempDir::new().unwrap();
    let (base, _server) = start_test_server(repos.path().to_path_buf()).await;
    for (name, partial) in [("partial", true), ("branch", false)] {
        std::fs::create_dir_all(repos.path().join(name)).unwrap();
        let work = TempDir::new().unwrap();
        let repo = work.path();
        pushed_and_damaged(
            repo,
            &format!("{base}/{name}"),
            "big.bin",
            6 * 1024 * 1024,
            a_chunk,
        );
        run(repo, &["remote", "rename", "origin", "studio"]);
        run(repo, &["remote", "add", "other", "http://127.0.0.1:1/r"]);
        let mut config = takewhale_config::Config::load(repo).await.unwrap();
        // With a partial marker, the branch's remote is the dead one.
        let tracked = if partial { "other" } else { "studio" };
        config.set_branch_upstream("main", tracked, "refs/heads/main");
        config.save(repo).unwrap();
        if partial {
            let marker = takewhale_versioning::partial::Partial {
                remote: "studio".into(),
                filter: "large".into(),
                url: None,
            };
            takewhale_versioning::partial::save(repo, &marker).unwrap();
        }

        let (ok, text) = fsck(repo, &["--repair"]);
        assert!(ok, "{name}: studio has a good copy: {text}");
    }
}

/// #263: "the server did not have a good copy" is said only of ids the
/// server was asked for. A damaged object that no branch reaches is never
/// asked for.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_does_not_blame_the_server_for_ids_it_never_asked() {
    let repos = TempDir::new().unwrap();
    let (base, _server) = start_test_server(repos.path().to_path_buf()).await;
    std::fs::create_dir_all(repos.path().join("r")).unwrap();
    let work = TempDir::new().unwrap();
    let repo = work.path();
    run(repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), random_bytes(4096)).unwrap();
    run(repo, &["add", "a.txt"]);
    run(repo, &["commit", "-m", "c"]);
    run(repo, &["remote", "add", "origin", &format!("{base}/r")]);
    run(repo, &["push", "-u", "origin"]);

    // An object no commit reaches, damaged.
    let before = object_files(repo);
    let storage = takewhale_cli::repo::create_storage_backend(repo)
        .await
        .unwrap();
    ObjectDatabase::with_smart_compression(storage, 10)
        .write(ObjectType::Blob, &random_bytes(5000))
        .await
        .unwrap();
    let added: Vec<PathBuf> = object_files(repo).difference(&before).cloned().collect();
    let victim = only_object(&added);
    let mut bytes = std::fs::read(&victim).unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    std::fs::write(&victim, bytes).unwrap();

    let (_, text) = fsck(repo, &["--repair"]);
    assert!(text.contains("quarantine"), "fixture: {text}");
    assert!(!text.contains("did not have a good copy"), "{text}");
}

/// #262: after `gc --repack` a file's only local copy is in a pack. With the
/// working file gone and an entry of that pack damaged, `fsck --repair` moves
/// the good entries to a new pack, takes the damaged one from the server, and
/// only then moves the old pack to quarantine. Every version restores.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_mends_a_pack_whose_only_good_copy_is_on_the_server() {
    for (name, size) in [("photo.bin", 64 * 1024), ("big.bin", 6 * 1024 * 1024)] {
        let repos = TempDir::new().unwrap();
        let (base, _server) = start_test_server(repos.path().to_path_buf()).await;
        std::fs::create_dir_all(repos.path().join("r")).unwrap();
        let work = TempDir::new().unwrap();
        let repo = work.path();
        run(repo, &["init", "-q"]);
        let v1 = random_bytes(size);
        std::fs::write(repo.join(name), &v1).unwrap();
        run(repo, &["add", name]);
        run(repo, &["commit", "-m", "one"]);
        let mut v2 = v1.clone();
        v2[size / 3] ^= 0x55;
        std::fs::write(repo.join(name), &v2).unwrap();
        run(repo, &["add", name]);
        run(repo, &["commit", "-m", "two"]);
        run(repo, &["remote", "add", "origin", &format!("{base}/r")]);
        run(repo, &["push", "-u", "origin"]);
        run(repo, &["gc", "--repack", "-y"]);

        // The largest pack, damaged in the middle of its entries.
        let packs: Vec<PathBuf> = files_under(&repo.join(".takewhale/objects"))
            .into_iter()
            .filter(|p| p.components().any(|c| c.as_os_str() == "packs"))
            .filter(|p| p.extension().is_none_or(|e| e != "jsonl"))
            .collect();
        let victim = packs
            .iter()
            .max_by_key(|p| std::fs::metadata(p).unwrap().len())
            .expect("fixture: gc --repack wrote a pack")
            .clone();
        let mut bytes = std::fs::read(&victim).unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        std::fs::write(&victim, bytes).unwrap();
        std::fs::remove_file(repo.join(name)).unwrap();

        let (ok, text) = fsck(repo, &[]);
        assert!(!ok && text.contains("Pack file corrupt"), "{text}");
        let (ok, text) = fsck(repo, &["--repair"]);
        assert!(ok, "{name}: the server has a good copy: {text}");
        assert!(
            !victim.exists(),
            "{name}: the damaged pack is still there: {text}"
        );
        let (ok, text) = fsck(repo, &["--full"]);
        assert!(ok, "{name}: {text}");
        run(repo, &["reset", "--hard", "HEAD"]);
        assert_eq!(std::fs::read(repo.join(name)).unwrap(), v2, "{name} v2");
        run(repo, &["reset", "--hard", "HEAD~1"]);
        assert_eq!(std::fs::read(repo.join(name)).unwrap(), v1, "{name} v1");
    }
}

/// #264: `m.safetensors` in several versions, each stored as differences
/// over the one before, pushed. The server keeps no branch, so only a
/// request by id reaches a piece, and it holds each edited piece only as a
/// difference (its `GET /chunks/<id>` answers 409).
struct Chain {
    _repos: TempDir,
    _server: tokio::task::JoinHandle<()>,
    work: TempDir,
    server_dir: PathBuf,
    /// The bytes of each version, oldest first.
    versions: Vec<Vec<u8>>,
    /// The longest local chain: a piece of the last version, the bases it
    /// rests on, and last the full piece of the first version.
    chain: Vec<Oid>,
}

fn safetensors(weights: &[u8]) -> Vec<u8> {
    let header = format!(
        r#"{{"w":{{"dtype":"F32","shape":[{}],"data_offsets":[0,{}]}}}}"#,
        weights.len() / 4,
        weights.len()
    );
    let mut out = (header.len() as u64).to_le_bytes().to_vec();
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(weights);
    out
}

async fn chain_of_differences(n_versions: usize) -> Chain {
    let repos = TempDir::new().unwrap();
    let (base, handle) = start_test_server(repos.path().to_path_buf()).await;
    let server_dir = repos.path().join("r");
    std::fs::create_dir_all(&server_dir).unwrap();
    let work = TempDir::new().unwrap();
    let repo = work.path();
    run(repo, &["init", "-q"]);
    // Float weights with a few low bytes changed: each version is stored as
    // differences over the one before.
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    let mut w = Vec::with_capacity(6 << 20);
    for _ in 0..(6usize << 20) / 4 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let f = ((x >> 40) as f32 / 16_777_216.0) - 0.5;
        w.extend_from_slice(&f.to_le_bytes());
    }
    let mut versions = Vec::new();
    for v in 0..n_versions {
        if v > 0 {
            for i in (v..w.len() / 4).step_by(50) {
                w[i * 4] ^= 0x5a;
            }
        }
        let content = safetensors(&w);
        std::fs::write(repo.join("m.safetensors"), &content).unwrap();
        takewhale()
            .env("TAKEWHALE_TENSOR_DELTA", "1")
            .args(["add", "m.safetensors"])
            .current_dir(repo)
            .assert()
            .success();
        run(repo, &["commit", "-m", &format!("v{v}")]);
        versions.push(content);
        // Each version is pushed over the one before: the server keeps the
        // edited pieces as differences.
        if v == 0 {
            run(repo, &["remote", "add", "origin", &format!("{base}/r")]);
        }
        run(repo, &["push", "origin", "--all"]);
    }
    std::fs::remove_dir_all(server_dir.join(".takewhale/refs/heads")).unwrap();

    let storage = takewhale_cli::repo::create_storage_backend(repo)
        .await
        .unwrap();
    let mut bases = std::collections::HashMap::new();
    for key in storage.list_objects("chunk-deltas/").await.unwrap() {
        let Some(hex) = key.strip_prefix("chunk-deltas/") else {
            continue;
        };
        let Some(hex) = hex.strip_suffix(".meta") else {
            continue;
        };
        let meta = String::from_utf8(storage.get(&key).await.unwrap()).unwrap();
        let base = meta.trim().trim_start_matches("base:");
        let base = Oid::from_hex(base.split(':').next().unwrap()).unwrap();
        bases.insert(Oid::from_hex(hex).unwrap(), base);
    }
    let chain = bases
        .keys()
        .map(|top| {
            let mut chain = vec![*top];
            while let Some(b) = bases.get(chain.last().unwrap()) {
                chain.push(*b);
            }
            chain
        })
        .max_by_key(Vec::len)
        .expect("fixture: no piece is stored as a difference");
    assert_eq!(
        chain.len(),
        n_versions,
        "fixture: each version's piece rests on the one before"
    );
    let server = server_store(&server_dir).await;
    for id in &chain[..n_versions - 1] {
        let key = format!("chunk-deltas/{}.meta", id.to_hex());
        assert!(
            server.exists(&key).await.unwrap(),
            "fixture: the server holds {id} as a difference"
        );
    }
    Chain {
        _repos: repos,
        _server: handle,
        work,
        server_dir,
        versions,
        chain,
    }
}

/// The server's store of the repository in `server_dir`.
async fn server_store(server_dir: &Path) -> Arc<dyn takewhale_storage::StorageBackend> {
    let inner: Arc<dyn takewhale_storage::StorageBackend> = Arc::new(
        takewhale_storage::LocalBackend::new(server_dir.join(".takewhale"))
            .await
            .unwrap(),
    );
    let ns = takewhale_storage::sanitize_namespace("r");
    Arc::new(takewhale_storage::NamespacedBackend::new(inner, ns).unwrap())
}

/// Remove the local copy of `ids` (differences, payload and `.meta`).
async fn drop_local(repo: &Path, ids: &[Oid]) {
    let storage = takewhale_cli::repo::create_storage_backend(repo)
        .await
        .unwrap();
    for id in ids {
        let key = format!("chunk-deltas/{}", id.to_hex());
        storage.delete(&format!("{key}.meta")).await.unwrap();
        storage.delete(&key).await.unwrap();
        assert!(
            !storage
                .exists(&format!("chunks/{}", id.to_hex()))
                .await
                .unwrap()
        );
    }
}

/// A difference of `target` over `base`, as a server stores and sends it.
fn difference(base: &[u8], target: &[u8]) -> Vec<u8> {
    takewhale_compression::Compressor::compress(
        &takewhale_compression::ZlibCompressor::default_level(),
        &takewhale_versioning::DeltaEncoder::encode(base, target).to_bytes(),
    )
    .unwrap()
}

/// #264: the kept difference on top of the chain lost its base here; the
/// server holds that base only as a difference, over `hops - 1` more pieces
/// it holds only as differences, down to the full first piece. The asked base
/// is rebuilt from the server's chain and stored in full; the file reads
/// again.
async fn rebuilds_from_the_servers_differences(hops: usize) {
    let c = chain_of_differences(3).await;
    let repo = c.work.path();
    let (asked, first) = (c.chain[1], c.chain[2]);
    if hops > 1 {
        // Between the asked piece and the first, pieces that only the
        // server holds, each a small edit of the one below.
        let odb = ObjectDatabase::with_smart_compression(
            takewhale_cli::repo::create_storage_backend(repo)
                .await
                .unwrap(),
            10,
        );
        let mut below = odb.get_chunk(&first).await.unwrap();
        let mut below_id = first;
        let server = server_store(&c.server_dir).await;
        for i in 1..hops {
            let mut piece = below.clone();
            piece[i * 997] ^= 0x5a;
            let id = Oid::hash(&piece);
            let key = format!("chunk-deltas/{}", id.to_hex());
            server.put(&key, &difference(&below, &piece)).await.unwrap();
            let meta = format!("base:{}", below_id.to_hex());
            server
                .put(&format!("{key}.meta"), meta.as_bytes())
                .await
                .unwrap();
            (below, below_id) = (piece, id);
        }
        let key = format!("chunk-deltas/{}", asked.to_hex());
        let asked_bytes = odb.get_chunk(&asked).await.unwrap();
        server
            .put(&key, &difference(&below, &asked_bytes))
            .await
            .unwrap();
        let meta = format!("base:{}", below_id.to_hex());
        server
            .put(&format!("{key}.meta"), meta.as_bytes())
            .await
            .unwrap();
    }
    drop_local(repo, &[asked]).await;
    std::fs::remove_file(repo.join("m.safetensors")).unwrap();

    let (ok, text) = fsck(repo, &["--repair"]);
    assert!(ok, "hops {hops}: the server holds the chain: {text}");
    let (ok, text) = fsck(repo, &["--full"]);
    assert!(ok, "hops {hops}: {text}");
    let storage = takewhale_cli::repo::create_storage_backend(repo)
        .await
        .unwrap();
    let full = format!("chunks/{}", asked.to_hex());
    assert!(
        storage.exists(&full).await.unwrap(),
        "stored in full: {text}"
    );
    for (back, version) in c.versions.iter().rev().enumerate() {
        let source = if back == 0 {
            "HEAD".to_string()
        } else {
            format!("HEAD~{back}")
        };
        let restore = [
            "restore",
            "--yes",
            "--source",
            &source,
            "--",
            "m.safetensors",
        ];
        run(repo, &restore);
        let read = std::fs::read(repo.join("m.safetensors")).unwrap();
        assert!(
            read == *version,
            "hops {hops}: {source} restores other bytes"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_fetches_a_piece_the_server_holds_only_as_a_difference() {
    rebuilds_from_the_servers_differences(1).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_follows_a_chain_of_three_differences_on_the_server() {
    rebuilds_from_the_servers_differences(3).await;
}

/// #264: the server's difference names a base it does not rest on: nothing
/// is stored, and the piece is named.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_refuses_a_bad_base_from_the_server() {
    let c = chain_of_differences(3).await;
    let repo = c.work.path();
    let asked = c.chain[1];
    drop_local(repo, &[asked]).await;
    // Another piece of the first version, which reads here.
    let storage = takewhale_cli::repo::create_storage_backend(repo)
        .await
        .unwrap();
    let other = storage
        .list_objects("chunks/")
        .await
        .unwrap()
        .into_iter()
        .map(|k| Oid::from_hex(&k.replace("chunks/", "").replace('/', "")).unwrap())
        .find(|id| *id != c.chain[2])
        .expect("fixture: the first version has more than one piece");
    let meta = format!("chunk-deltas/{}.meta", asked.to_hex());
    let base = format!("base:{}", other.to_hex());
    let server = server_store(&c.server_dir).await;
    server.put(&meta, base.as_bytes()).await.unwrap();
    std::fs::remove_file(repo.join("m.safetensors")).unwrap();
    let before = object_files(repo);

    let (ok, text) = fsck(repo, &["--repair"]);
    assert!(!ok, "{text}");
    assert!(
        text.contains(&asked.to_string()),
        "the piece is named: {text}"
    );
    assert!(text.contains("could not be rebuilt"), "{text}");
    assert!(
        !storage
            .exists(&format!("chunks/{}", asked.to_hex()))
            .await
            .unwrap(),
        "nothing stored: {text}"
    );
    // The kept difference stays in place.
    let top = format!("chunk-deltas/{}", c.chain[0].to_hex());
    assert!(
        storage.exists(&format!("{top}.meta")).await.unwrap(),
        "{text}"
    );
    assert!(object_files(repo).is_subset(&before), "{text}");
}

/// #264: the server's differences lead back to each other: the walk stops
/// and names the piece.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_stops_at_a_loop_of_differences_on_the_server() {
    let c = chain_of_differences(3).await;
    let repo = c.work.path();
    let (top, asked) = (c.chain[0], c.chain[1]);
    drop_local(repo, &[asked]).await;
    let meta = format!("chunk-deltas/{}.meta", asked.to_hex());
    let base = format!("base:{}", top.to_hex());
    let server = server_store(&c.server_dir).await;
    server.put(&meta, base.as_bytes()).await.unwrap();
    std::fs::remove_file(repo.join("m.safetensors")).unwrap();

    let out = takewhale()
        .args(["fsck", "--repair"])
        .current_dir(repo)
        .timeout(std::time::Duration::from_secs(120))
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "{text}");
    assert!(text.contains("lead back"), "the loop is named: {text}");
    assert!(text.contains(&asked.to_string()), "{text}");
}

/// A server that answers 401 to everything and logs each request's
/// (path, `Authorization` header).
async fn refusing_server() -> (String, Arc<std::sync::Mutex<Vec<(String, String)>>>) {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let log = seen.clone();
    let app = axum::Router::new().fallback(move |req: axum::extract::Request| {
        let auth = req
            .headers()
            .get("authorization")
            .map(|v| v.to_str().unwrap().to_string())
            .unwrap_or_default();
        log.lock()
            .unwrap()
            .push((req.uri().path().to_string(), auth));
        async { axum::http::StatusCode::UNAUTHORIZED }
    });
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (url, seen)
}

/// #269 (I11): a refused env token is the user's own and is never retried
/// without it: one `info/refs`, one plain line.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn fsck_repair_with_a_refused_env_token_asks_once() {
    let repos = TempDir::new().unwrap();
    let (base, server) = start_test_server(repos.path().to_path_buf()).await;
    std::fs::create_dir_all(repos.path().join("r")).unwrap();
    let work = TempDir::new().unwrap();
    let repo = work.path();
    pushed_and_damaged(
        repo,
        &format!("{base}/r"),
        "photo.bin",
        64 * 1024,
        only_object,
    );
    server.abort();
    let (refusing, seen) = refusing_server().await;
    run(
        repo,
        &["remote", "set-url", "origin", &format!("{refusing}/r")],
    );

    let out = takewhale()
        .args(["fsck", "--repair"])
        .env("TAKEWHALE_TOKEN", "bad")
        .env("TAKEWHALE_NO_KEYRING", "1")
        .current_dir(repo)
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!out.status.success(), "nothing could restore it: {text}");
    assert_eq!(text.matches("refused the login").count(), 1, "{text}");
    let asked: Vec<String> = seen
        .lock()
        .unwrap()
        .iter()
        .filter(|(path, _)| path.ends_with("/info/refs"))
        .map(|(_, auth)| auth.clone())
        .collect();
    assert_eq!(asked, ["Bearer bad"], "asked once, with the user's token");
}
