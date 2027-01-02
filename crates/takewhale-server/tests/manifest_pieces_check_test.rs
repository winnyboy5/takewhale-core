// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #253 (P4): with `TAKEWHALE_CHECK_MANIFEST_PIECES=1` the server refuses a
//! manifest that names a piece it cannot read (424 `pieces_missing`) and
//! stores nothing. The switch is off by default, and then any manifest is
//! stored as before. One test: the switch is process wide.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use takewhale_protocol::ProtocolClient;
use takewhale_server::{AppState, create_router};
use takewhale_storage::{LocalBackend, NamespacedBackend, StorageBackend};
use takewhale_versioning::chunking::{ChunkManifest, ChunkRef, ChunkType};
use takewhale_versioning::{ObjectDatabase, Oid};
use tempfile::TempDir;
use tower::util::ServiceExt;

const SWITCH: &str = "TAKEWHALE_CHECK_MANIFEST_PIECES";

async fn put_manifest(state: &Arc<AppState>, id: &Oid, body: Vec<u8>) -> (StatusCode, String) {
    let request = Request::builder()
        .header("x-takewhale-protocol", "1")
        .method("PUT")
        .uri(format!("/repoA/manifests/{}", id.to_hex()))
        .body(Body::from(body))
        .unwrap();
    let response = create_router(Arc::clone(state))
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, String::from_utf8_lossy(&body).into_owned())
}

fn piece(id: Oid, offset: u64, size: usize) -> ChunkRef {
    ChunkRef {
        id,
        offset,
        size,
        chunk_type: ChunkType::Generic,
        codec_hint: Default::default(),
    }
}

fn manifest(pieces: Vec<ChunkRef>) -> ChunkManifest {
    let total = pieces.iter().map(|p| p.size as u64).sum();
    ChunkManifest {
        chunks: pieces,
        total_size: total,
        filename: Some("file.bin".to_string()),
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_manifest_naming_a_missing_piece_is_refused_only_with_the_switch() {
    let dir = TempDir::new().unwrap();
    let takewhale = dir.path().join("repoA").join(".takewhale");
    std::fs::create_dir_all(takewhale.join("refs/heads")).unwrap();
    let state = Arc::new(AppState::new(dir.path().to_path_buf()));
    let app = create_router(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/repoA", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    takewhale_protocol::ensure_crypto_provider();
    // Writes the layout marker, before the first object.
    let opened = create_router(Arc::clone(&state))
        .oneshot(
            Request::builder()
                .header("x-takewhale-protocol", "1")
                .uri("/repoA/info/refs")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(opened.status(), StatusCode::OK);
    let root: Arc<dyn StorageBackend> = Arc::new(LocalBackend::new(&takewhale).await.unwrap());

    // One file of one piece, pushed the normal way: the piece is there.
    let ours = TempDir::new().unwrap();
    let db = ObjectDatabase::new(Arc::new(LocalBackend::new(ours.path()).await.unwrap()), 100);
    let content = b"a piece the server holds ".repeat(64);
    let held = Oid::hash(&content);
    db.put_compressed_chunk(&held, &content).await.unwrap();
    let file = Oid::hash(b"file id");
    db.put_manifest(&file, &manifest(vec![piece(held, 0, content.len())]))
        .await
        .unwrap();
    ProtocolClient::new(url)
        .upload_chunked_objects(&db, &[file], |_, _| {})
        .await
        .unwrap();
    let storage = NamespacedBackend::new(root, "repoA").unwrap();

    let gone = Oid::hash(b"a piece the server never got");
    let bad_id = Oid::hash(b"bad manifest");
    let bad = manifest(vec![piece(held, 0, content.len()), piece(gone, 0, 10)])
        .to_bytes()
        .unwrap();
    let good_id = Oid::hash(b"good manifest");
    let good = manifest(vec![piece(held, 0, content.len())])
        .to_bytes()
        .unwrap();
    let stored = |id: Oid| {
        let storage = &storage;
        async move {
            storage
                .exists(&format!("manifests/{}", id.to_hex()))
                .await
                .unwrap()
        }
    };

    // Switch on: refused, nothing stored; all pieces there: stored.
    takewhale_test_utils::set_var(SWITCH, "1");
    let (status, body) = put_manifest(&state, &bad_id, bad.clone()).await;
    assert_eq!(status, StatusCode::FAILED_DEPENDENCY, "{body}");
    assert!(body.contains("pieces_missing"), "{body}");
    assert!(!stored(bad_id).await, "a refused manifest is not stored");
    let (status, body) = put_manifest(&state, &good_id, good).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(stored(good_id).await);

    // Switch off (the default): stored unchecked, as before.
    takewhale_test_utils::remove_var(SWITCH);
    let (status, body) = put_manifest(&state, &bad_id, bad).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(stored(bad_id).await);
}
