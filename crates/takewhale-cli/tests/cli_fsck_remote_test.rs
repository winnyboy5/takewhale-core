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
