// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #265: a stored difference over a large file that misses a piece is
//! replaced by a full copy on its next write (`blob_rebuildable` asks for
//! each piece of the manifest a chain ends at).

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

#[tokio::test]
async fn a_difference_over_a_large_file_missing_a_piece_is_written_in_full() {
    let s = store(true).await;
    let big = noise(4, 8 * PIECE);
    let (_, big_oid) = write_file(&s, "big.bin", &big).await;
    let mut small = big[..100 << 10].to_vec();
    small[3] ^= 1;
    let small_oid =
        s.db.write_delta_against_base(ObjectType::Blob, &small, "small.bin", big_oid)
            .await
            .unwrap()
            .expect("stored as a difference");
    let pieces = s.storage.list_objects("chunks/").await.unwrap();
    s.storage.delete(&pieces[0]).await.unwrap();
    s.db.clear_cache().await;
    assert!(s.db.read(&small_oid).await.is_err());

    // A plain write of the same bytes (no verify) sees the broken base.
    s.db.write(ObjectType::Blob, &small).await.unwrap();
    s.db.clear_cache().await;
    assert!(s.db.read(&small_oid).await.unwrap() == small);
    let meta = format!("deltas/{}.meta", small_oid.to_hex());
    assert!(!s.storage.exists(&meta).await.unwrap());
}
