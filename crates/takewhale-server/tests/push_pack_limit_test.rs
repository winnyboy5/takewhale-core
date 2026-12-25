// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! N9: the limit on packs uploaded at once is for the whole push, not for each
//! large file. Each pack being uploaded is held in memory.
//!
//! Its own test binary: it sets process-wide environment variables.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::extract::Request;
use axum::http::Method;
use axum::middleware::{Next, from_fn};
use takewhale_protocol::ProtocolClient;
use takewhale_storage::LocalBackend;
use takewhale_versioning::chunking::{ChunkManifest, ChunkRef, ChunkType};
use takewhale_versioning::{ObjectDatabase, Oid};
use tempfile::TempDir;

const CHUNK: usize = 1024 * 1024;

/// Bytes that do not compress, different for each `seed`.
fn noise(seed: u64) -> Vec<u8> {
    let mut x = seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1;
    // A text start, so no byte is read as a compression header.
    let mut data = b"NOISE".to_vec();
    data.resize_with(CHUNK, || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 24) as u8
    });
    data
}

#[tokio::test(flavor = "multi_thread")]
async fn packs_in_flight_are_limited_across_files() {
    takewhale_test_utils::set_var("TAKEWHALE_PACK_BYTES", "1048576");
    takewhale_test_utils::set_var("TAKEWHALE_PACK_UPLOAD_CONCURRENCY", "2");

    let client_dir = TempDir::new().unwrap();
    let odb = ObjectDatabase::new(
        Arc::new(LocalBackend::new(client_dir.path()).await.unwrap()),
        100,
    );
    let mut files = Vec::new();
    for file in 0..4u64 {
        let mut chunks = Vec::new();
        for n in 0..3u64 {
            let data = noise(file * 10 + n + 1);
            let id = Oid::hash(&data);
            odb.put_compressed_chunk(&id, &data).await.unwrap();
            chunks.push(ChunkRef {
                id,
                offset: n * CHUNK as u64,
                size: CHUNK,
                chunk_type: ChunkType::Generic,
                codec_hint: Default::default(),
            });
        }
        let oid = Oid::hash(&file.to_le_bytes());
        let manifest = ChunkManifest {
            chunks,
            total_size: 3 * CHUNK as u64,
            filename: Some(format!("{file}.bin")),
        };
        odb.put_manifest(&oid, &manifest).await.unwrap();
        files.push(oid);
    }

    let server_dir = TempDir::new().unwrap();
    std::fs::create_dir_all(server_dir.path().join("repo").join(".takewhale")).unwrap();
    let state = Arc::new(takewhale_server::AppState::new(
        server_dir.path().to_path_buf(),
    ));
    let (now, most, seen) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicUsize::new(0)),
    );
    let counters = (Arc::clone(&now), Arc::clone(&most), Arc::clone(&seen));
    let app = takewhale_server::create_router(state).layer(from_fn(
        move |request: Request, next: Next| {
            let (now, most, seen) = counters.clone();
            async move {
                let pack =
                    request.method() == Method::PUT && request.uri().path().contains("/packs/");
                if !pack {
                    return next.run(request).await;
                }
                seen.fetch_add(1, Ordering::SeqCst);
                most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                // Long enough for every other upload allowed to arrive.
                tokio::time::sleep(std::time::Duration::from_millis(300)).await;
                let response = next.run(request).await;
                now.fetch_sub(1, Ordering::SeqCst);
                response
            }
        },
    ));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/repo", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    takewhale_protocol::ensure_crypto_provider();
    ProtocolClient::new(url)
        .upload_chunked_objects(&odb, &files, |_, _| {})
        .await
        .unwrap();

    assert!(seen.load(Ordering::SeqCst) >= 12, "packs were not used");
    assert_eq!(most.load(Ordering::SeqCst), 2);
}
