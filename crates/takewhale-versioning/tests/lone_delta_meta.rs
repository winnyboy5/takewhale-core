// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy
#![allow(clippy::unwrap_used)]

//! A chunk difference whose payload is gone does not count as the chunk, even
//! with its `.meta` and its base still there.

use std::sync::Arc;
use takewhale_storage::StorageBackend;
use takewhale_storage::mock::MockBackend;
use takewhale_versioning::{ChunkStrategy, ObjectDatabase, ObjectType, Oid};

const CHUNK: usize = 256 * 1024;

#[tokio::test]
async fn adding_again_over_a_lone_meta_stores_the_chunk() {
    let storage = Arc::new(MockBackend::new());
    let odb = || {
        ObjectDatabase::with_optimizations(
            storage.clone(),
            100,
            Some(ChunkStrategy::Fixed { size: CHUNK }),
            false,
            0,
        )
    };
    let data: Vec<u8> = (0..4 * CHUNK as u32).map(|i| (i % 251) as u8).collect();
    let id = Oid::hash(&data[..CHUNK]);
    let base = Oid::hash(b"base");
    storage
        .put(&format!("chunks/{}", base.to_hex()), b"base")
        .await
        .unwrap();
    storage
        .put(
            &format!("chunk-deltas/{}.meta", id.to_hex()),
            format!("base:{}", base.to_hex()).as_bytes(),
        )
        .await
        .unwrap();

    assert!(!odb().chunk_readable(&id).await.unwrap());
    let oid = odb()
        .write_chunked(ObjectType::Blob, &data, "f.bin")
        .await
        .unwrap();
    assert!(odb().read(&oid).await.unwrap() == data);
}
