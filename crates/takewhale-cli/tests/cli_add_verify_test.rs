// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #265: `add --verify` reads back what is stored for the named files and
//! stores again, from the file in hand, whatever is missing or bad.

use assert_cmd::Command;
use std::fs;
use std::path::Path;
use takewhale_versioning::{ObjectDatabase, ObjectType, Oid};
use tempfile::TempDir;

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

/// `n` bytes no codec can shrink.
fn noise(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed * 2 + 1;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// A repo with `files` added and committed.
fn repo_with(files: &[(&str, &[u8])]) -> TempDir {
    let dir = TempDir::new().unwrap();
    run(dir.path(), &["init", "-q"]);
    for (name, bytes) in files {
        fs::write(dir.path().join(name), bytes).unwrap();
    }
    run(dir.path(), &["add", "."]);
    run(dir.path(), &["commit", "-m", "v1"]);
    dir
}

async fn storage(dir: &Path) -> std::sync::Arc<dyn takewhale_storage::StorageBackend> {
    takewhale_cli::repo::create_storage_backend(dir)
        .await
        .unwrap()
}

/// A loose piece key of the repo, from the middle of the listing.
async fn a_piece(dir: &Path) -> String {
    let chunks = storage(dir).await.list_objects("chunks/").await.unwrap();
    assert!(chunks.len() > 2, "expected a file in pieces: {chunks:?}");
    chunks[chunks.len() / 2].clone()
}

async fn flip(dir: &Path, key: &str) {
    let s = storage(dir).await;
    let mut bytes = s.get(key).await.unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    s.put(key, &bytes).await.unwrap();
}

fn fsck_text(dir: &Path) -> (bool, String) {
    let out = takewhale(dir).arg("fsck").output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

/// Every named file restores from HEAD byte for byte.
fn assert_restores(dir: &Path, files: &[(&str, &[u8])]) {
    for (name, bytes) in files {
        fs::remove_file(dir.join(name)).unwrap();
        run(dir, &["restore", "--source", "HEAD", "-y", name]);
        assert!(
            fs::read(dir.join(name)).unwrap() == *bytes,
            "{name} differs"
        );
    }
}

fn head(dir: &Path) -> String {
    let out = takewhale(dir).args(["log", "--oneline"]).output().unwrap();
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_verify_restores_a_missing_piece() {
    let big = noise(1, 12 << 20);
    let dir = repo_with(&[("big.bin", &big)]);
    let before = head(dir.path());
    let piece = a_piece(dir.path()).await;
    storage(dir.path()).await.delete(&piece).await.unwrap();

    // fsck names the file and the way to store it again.
    let (ok, text) = fsck_text(dir.path());
    assert!(!ok, "{text}");
    assert!(text.contains("takewhale add --verify big.bin"), "{text}");

    run(dir.path(), &["add", "--verify", "big.bin"]);
    let (ok, text) = fsck_text(dir.path());
    assert!(ok, "{text}");
    // Same content as HEAD: nothing new to commit, HEAD did not move.
    takewhale(dir.path())
        .args(["commit", "-m", "again"])
        .assert()
        .failure();
    assert_eq!(head(dir.path()), before);
    assert_restores(dir.path(), &[("big.bin", &big)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_verify_rewrites_a_piece_with_bad_bytes() {
    let big = noise(2, 12 << 20);
    let dir = repo_with(&[("big.bin", &big)]);
    let piece = a_piece(dir.path()).await;
    flip(dir.path(), &piece).await;
    // A plain add of the same bytes leaves the bad piece where it is.
    run(dir.path(), &["add", "big.bin"]);
    assert!(!fsck_text(dir.path()).0);

    run(dir.path(), &["add", "--verify", "big.bin"]);
    let (ok, text) = fsck_text(dir.path());
    assert!(ok, "{text}");
    assert_restores(dir.path(), &[("big.bin", &big)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_verify_heals_a_small_difference_over_a_broken_large_file() {
    let big = noise(3, 12 << 20);
    let mut small = big[..400 << 10].to_vec();
    small[100] ^= 1;
    let dir = repo_with(&[("big.bin", &big), ("small.bin", &small)]);
    // Store small.bin as a difference over big.bin only, as a pHash
    // nomination or gc's convert can leave it.
    {
        let s = storage(dir.path()).await;
        let odb = ObjectDatabase::with_smart_compression(s.clone(), 100);
        let small_oid = odb
            .write_delta_against_base(ObjectType::Blob, &small, "small.bin", Oid::hash(&big))
            .await
            .unwrap()
            .expect("stored as a difference");
        s.delete(&small_oid.to_hex()).await.unwrap();
    }
    let piece = a_piece(dir.path()).await;
    storage(dir.path()).await.delete(&piece).await.unwrap();

    let (ok, text) = fsck_text(dir.path());
    assert!(!ok, "{text}");
    assert!(text.contains("small.bin"), "{text}");
    assert!(text.contains("takewhale add --verify"), "{text}");

    run(dir.path(), &["add", "--verify", "small.bin", "big.bin"]);
    let (ok, text) = fsck_text(dir.path());
    assert!(ok, "{text}");
    assert_restores(dir.path(), &[("big.bin", &big), ("small.bin", &small)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_verify_heals_a_bad_small_file() {
    let one = noise(4, 300 << 10);
    let mut two = one.clone();
    two[7] ^= 1;
    let dir = repo_with(&[("one.dat", &one), ("two.dat", &two)]);
    // two.dat as a difference over one.dat; then bad bytes in one.dat's loose
    // copy and in two.dat's difference.
    {
        let s = storage(dir.path()).await;
        let odb = ObjectDatabase::with_smart_compression(s.clone(), 100);
        let two_oid = odb
            .write_delta_against_base(ObjectType::Blob, &two, "two.dat", Oid::hash(&one))
            .await
            .unwrap()
            .expect("stored as a difference");
        s.delete(&two_oid.to_hex()).await.unwrap();
    }
    flip(dir.path(), &Oid::hash(&one).to_hex()).await;
    flip(dir.path(), &format!("deltas/{}", Oid::hash(&two).to_hex())).await;
    assert!(!fsck_text(dir.path()).0);

    run(dir.path(), &["add", "--verify", "one.dat", "two.dat"]);
    let (ok, text) = fsck_text(dir.path());
    assert!(ok, "{text}");
    assert_restores(dir.path(), &[("one.dat", &one), ("two.dat", &two)]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn add_verify_heals_a_bad_piece_inside_a_pack() {
    let big = noise(5, 12 << 20);
    let dir = repo_with(&[("big.bin", &big)]);
    let s = storage(dir.path()).await;
    ObjectDatabase::with_smart_compression(s.clone(), 100)
        .repack(0, true)
        .await
        .unwrap();
    assert!(s.list_objects("chunks/").await.unwrap().is_empty());
    // Chunk packs are `packs/<id>`, each with a `.jsonl` index.
    let packs: Vec<String> = s
        .list_objects("packs/")
        .await
        .unwrap()
        .into_iter()
        .filter(|k| !k.ends_with(".jsonl") && !k.ends_with(".pack") && !k.ends_with(".idx"))
        .collect();
    assert!(!packs.is_empty(), "no piece was packed");
    flip(dir.path(), &packs[0]).await;
    let packed = s.list_objects("packs/").await.unwrap();

    run(dir.path(), &["add", "--verify", "big.bin"]);
    // Loose copies are read before the pack; the pack is left for #262.
    assert!(!s.list_objects("chunks/").await.unwrap().is_empty());
    assert_eq!(s.list_objects("packs/").await.unwrap(), packed);
    let (_, text) = fsck_text(dir.path());
    assert!(!text.contains("takewhale add --verify"), "{text}");
    assert_restores(dir.path(), &[("big.bin", &big)]);
}
