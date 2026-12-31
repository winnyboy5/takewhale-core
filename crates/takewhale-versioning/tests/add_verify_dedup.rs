// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #265: what `add --verify` asks of the object database. `verify_stored`
//! drops a large file's bad or missing pieces, so the write that follows
//! stores them again from the file, and says when a whole object must be
//! stored again.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use takewhale_storage::{LocalBackend, StorageBackend};
use takewhale_versioning::{ChunkStrategy, ObjectDatabase, ObjectType, Oid};
use tempfile::TempDir;

const PIECE: usize = 256 * 1024;

fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed * 2 + 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

struct Store {
    dir: TempDir,
    storage: Arc<LocalBackend>,
    db: ObjectDatabase,
}

async fn store(delta: bool) -> Store {
    let dir = TempDir::new().unwrap();
    let storage = Arc::new(LocalBackend::new(dir.path().join("objects")).await.unwrap());
    let db = ObjectDatabase::with_optimizations(
        storage.clone(),
        10_000_000,
        Some(ChunkStrategy::Fixed { size: PIECE }),
        delta,
        0,
    );
    Store { dir, storage, db }
}

/// `bytes` written to a file and stored through the streaming writer.
async fn write_file(s: &Store, name: &str, bytes: &[u8]) -> (std::path::PathBuf, Oid) {
    let path = s.dir.path().join(name);
    std::fs::write(&path, bytes).unwrap();
    let oid =
        s.db.write_chunked_from_file(&path, name, None, None)
            .await
            .unwrap();
    (path, oid)
}

async fn flip(s: &Store, key: &str) {
    let mut bytes = s.storage.get(key).await.unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    s.storage.put(key, &bytes).await.unwrap();
    s.db.clear_cache().await;
}

#[tokio::test]
async fn a_missing_and_a_bad_piece_are_stored_again_from_the_file() {
    let s = store(false).await;
    let data = noise(1, 8 * PIECE);
    let (path, oid) = write_file(&s, "f.bin", &data).await;
    let pieces = s.storage.list_objects("chunks/").await.unwrap();
    assert!(pieces.len() >= 3, "{pieces:?}");
    s.storage.delete(&pieces[0]).await.unwrap();
    flip(&s, &pieces[pieces.len() - 1]).await;

    assert!(
        !s.db.verify_stored(&oid, &path, false).await.unwrap(),
        "not a whole object"
    );
    // The bad copy was dropped: the write stores it again, with the missing one.
    s.db.write_chunked_from_file(&path, "f.bin", None, None)
        .await
        .unwrap();
    s.db.clear_cache().await;
    assert!(s.db.read(&oid).await.unwrap() == data);
    // Nothing more to heal.
    assert_eq!(s.storage.list_objects("chunks/").await.unwrap(), pieces);
    assert!(!s.db.verify_stored(&oid, &path, false).await.unwrap());
}

#[tokio::test]
async fn a_healthy_large_file_is_left_alone() {
    let s = store(false).await;
    let (path, oid) = write_file(&s, "f.bin", &noise(2, 4 * PIECE)).await;
    let before = s.storage.list_objects("chunks/").await.unwrap();
    assert!(!s.db.verify_stored(&oid, &path, false).await.unwrap());
    assert_eq!(s.storage.list_objects("chunks/").await.unwrap(), before);
}

#[tokio::test]
async fn a_bad_whole_object_is_stored_again() {
    let s = store(true).await;
    let one = noise(3, 64 << 10);
    let mut two = one.clone();
    two[9] ^= 1;
    let one_oid = s.db.write(ObjectType::Blob, &one).await.unwrap();
    let two_oid =
        s.db.write_delta_against_base(ObjectType::Blob, &two, "two.dat", one_oid)
            .await
            .unwrap()
            .expect("stored as a difference");
    // A whole object is read back from storage; the file is not read.
    let path = s.dir.path().join("unused");
    assert!(!s.db.verify_stored(&one_oid, &path, true).await.unwrap());
    assert!(!s.db.verify_stored(&two_oid, &path, true).await.unwrap());

    flip(&s, &format!("deltas/{}", two_oid.to_hex())).await;
    flip(&s, &one_oid.to_hex()).await;
    for (oid, bytes) in [(one_oid, &one), (two_oid, &two)] {
        // The streaming path holds no whole file and checks manifests only.
        assert!(!s.db.verify_stored(&oid, &path, false).await.unwrap());
        assert!(
            s.db.verify_stored(&oid, &path, true).await.unwrap(),
            "{oid} is bad"
        );
        assert_eq!(s.db.store_again(bytes).await.unwrap(), oid);
        s.db.clear_cache().await;
        assert!(s.db.read(&oid).await.unwrap() == *bytes);
        assert!(!s.db.verify_stored(&oid, &path, true).await.unwrap());
    }
    // The difference went once the full copy read back.
    let payload = format!("deltas/{}", two_oid.to_hex());
    assert!(!s.storage.exists(&payload).await.unwrap());
    assert!(!s.storage.exists(&format!("{payload}.meta")).await.unwrap());
}

/// A bad piece kept only in a pack is stored loose from the file (a loose
/// copy is read first); the pack is left as it is, for `fsck --repair`.
#[tokio::test]
async fn a_bad_piece_inside_a_pack_is_stored_again_loose() {
    let s = store(false).await;
    let data = noise(5, 8 * PIECE);
    let (path, oid) = write_file(&s, "f.bin", &data).await;
    s.db.repack(0, true).await.unwrap();
    assert!(s.storage.list_objects("chunks/").await.unwrap().is_empty());
    let packs: Vec<String> = s
        .storage
        .list_objects("packs/")
        .await
        .unwrap()
        .into_iter()
        // Chunk packs are `packs/<id>`, each with a `.jsonl` index.
        .filter(|k| !k.ends_with(".jsonl"))
        .collect();
    assert!(!packs.is_empty(), "nothing was packed");
    flip(&s, &packs[0]).await;
    let packed = s.storage.list_objects("packs/").await.unwrap();

    assert!(!s.db.verify_stored(&oid, &path, false).await.unwrap());
    assert_eq!(s.storage.list_objects("packs/").await.unwrap(), packed);
    let loose = s.storage.list_objects("chunks/").await.unwrap();
    assert!(!loose.is_empty(), "nothing stored again");
    s.db.clear_cache().await;
    assert!(s.db.read(&oid).await.unwrap() == data);
    // Healed: a second check stores nothing more.
    assert!(!s.db.verify_stored(&oid, &path, false).await.unwrap());
    assert_eq!(s.storage.list_objects("chunks/").await.unwrap(), loose);
}

/// A file that no longer holds the piece is refused, and nothing changes.
#[tokio::test]
async fn a_bad_packed_piece_is_not_stored_from_a_changed_file() {
    let s = store(false).await;
    let (path, oid) = write_file(&s, "f.bin", &noise(6, 8 * PIECE)).await;
    s.db.repack(0, true).await.unwrap();
    let pack = s
        .storage
        .list_objects("packs/")
        .await
        .unwrap()
        .into_iter()
        .find(|k| !k.ends_with(".jsonl"))
        .unwrap();
    flip(&s, &pack).await;
    std::fs::write(&path, noise(7, 8 * PIECE)).unwrap();
    let before = s.storage.list_objects("").await.unwrap();

    assert!(s.db.verify_stored(&oid, &path, false).await.is_err());
    assert_eq!(s.storage.list_objects("").await.unwrap(), before);
}
