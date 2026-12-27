// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! D10: a chunk difference whose base is gone does not count as stored. Every
//! way of adding the chunk again must store it in full and leave it readable.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use takewhale_storage::StorageBackend;
use takewhale_storage::mock::MockBackend;
use takewhale_versioning::{ChunkStrategy, ObjectDatabase, ObjectType, Oid};

const CHUNK: usize = 256 * 1024;

fn odb(storage: &Arc<MockBackend>) -> ObjectDatabase {
    ObjectDatabase::with_optimizations(
        storage.clone(),
        100,
        Some(ChunkStrategy::Fixed { size: CHUNK }),
        false,
        0,
    )
}

/// Bytes that do not repeat from one chunk to the next.
fn content(len: usize) -> Vec<u8> {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        })
        .collect()
}

/// A difference for `id` that names a base which is not there.
async fn plant(storage: &Arc<MockBackend>, id: Oid) {
    let hex = id.to_hex();
    let missing = Oid::hash(b"a base that was never stored").to_hex();
    storage
        .put(&format!("chunk-deltas/{hex}"), b"payload")
        .await
        .unwrap();
    storage
        .put(
            &format!("chunk-deltas/{hex}.meta"),
            format!("base:{missing}").as_bytes(),
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn adding_bytes_stores_the_chunk_of_a_broken_difference() {
    let storage = Arc::new(MockBackend::new());
    let data = content(4 * CHUNK);
    plant(&storage, Oid::hash(&data[..CHUNK])).await;

    let writer = odb(&storage);
    let oid = writer
        .write_chunked(ObjectType::Blob, &data, "f.bin")
        .await
        .unwrap();
    assert!(odb(&storage).read(&oid).await.unwrap() == data);
}

#[tokio::test]
async fn adding_a_file_stores_the_chunk_of_a_broken_difference() {
    let data = content(16 * CHUNK);
    let dir = tempfile::TempDir::new().unwrap();
    let path = dir.path().join("f.bin");
    std::fs::write(&path, &data).unwrap();
    // A file is cut where its content says, not every CHUNK: ask for a real id.
    let source = Arc::new(MockBackend::new());
    let oid = odb(&source)
        .write_chunked_from_file(&path, "f.bin", None, None)
        .await
        .unwrap();
    let manifest = odb(&source)
        .get_chunk_manifest(&oid)
        .await
        .unwrap()
        .unwrap();

    let storage = Arc::new(MockBackend::new());
    plant(&storage, manifest.chunks[0].id).await;
    odb(&storage)
        .write_chunked_from_file(&path, "f.bin", None, None)
        .await
        .unwrap();
    assert!(odb(&storage).read(&oid).await.unwrap() == data);
}

#[tokio::test]
async fn adding_in_parallel_stores_the_chunk_of_a_broken_difference() {
    let storage = Arc::new(MockBackend::new());
    let data = content(4 * CHUNK);
    plant(&storage, Oid::hash(&data[CHUNK..2 * CHUNK])).await;

    let oid = odb(&storage)
        .write_chunked_parallel(ObjectType::Blob, &data, "f.bin")
        .await
        .unwrap();
    assert!(odb(&storage).read(&oid).await.unwrap() == data);
}

#[tokio::test]
async fn a_downloaded_chunk_replaces_a_broken_difference() {
    let source = Arc::new(MockBackend::new());
    let data = content(4 * CHUNK);
    let id = Oid::hash(&data[..CHUNK]);
    odb(&source)
        .write_chunked(ObjectType::Blob, &data, "f.bin")
        .await
        .unwrap();
    let wire = source
        .get(&format!("chunks/{}", id.to_hex()))
        .await
        .unwrap();

    let storage = Arc::new(MockBackend::new());
    plant(&storage, id).await;
    odb(&storage)
        .put_compressed_chunk(&id, &wire)
        .await
        .unwrap();
    assert!(odb(&storage).get_chunk(&id).await.unwrap() == data[..CHUNK]);
}
