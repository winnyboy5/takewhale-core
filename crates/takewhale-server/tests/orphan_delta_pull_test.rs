// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! D10: a download does not skip a chunk whose local difference has no base.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use takewhale_protocol::ProtocolClient;
use takewhale_server::{AppState, create_router};
use takewhale_storage::{LocalBackend, StorageBackend};
use takewhale_versioning::chunking::{ChunkManifest, ChunkRef, ChunkType};
use takewhale_versioning::{ObjectDatabase, Oid};
use tempfile::TempDir;
use tower::util::ServiceExt;

struct Server {
    _dir: TempDir,
    url: String,
}

async fn server() -> Server {
    let dir = TempDir::new().unwrap();
    let takewhale = dir.path().join("repoA").join(".takewhale");
    std::fs::create_dir_all(takewhale.join("refs/heads")).unwrap();
    let state = Arc::new(AppState::new(dir.path().to_path_buf()));
    let app = create_router(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/repoA", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    // Writes the layout marker, before the first object.
    let opened = send(&state, "GET", "/repoA/info/refs", &[], Vec::new()).await;
    assert_eq!(opened.0, StatusCode::OK);
    takewhale_protocol::ensure_crypto_provider();
    Server { _dir: dir, url }
}

async fn send(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    headers: &[(&str, String)],
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let mut request = Request::builder()
        .header("x-takewhale-protocol", "1")
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    let response = create_router(Arc::clone(state))
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, body.to_vec())
}

async fn client_db(dir: &TempDir) -> ObjectDatabase {
    let storage = LocalBackend::new(dir.path()).await.unwrap();
    ObjectDatabase::new(Arc::new(storage), 100)
}

/// A file of one chunk, listed in `db` under the id of its content.
async fn file_of_chunk(db: &ObjectDatabase, content: &[u8]) -> Oid {
    let id = Oid::hash(content);
    let manifest = ChunkManifest {
        chunks: vec![ChunkRef {
            id,
            offset: 0,
            size: content.len(),
            chunk_type: ChunkType::Generic,
            codec_hint: Default::default(),
        }],
        total_size: content.len() as u64,
        filename: Some("file.bin".to_string()),
    };
    db.put_manifest(&id, &manifest).await.unwrap();
    id
}

async fn pull_over_orphans(files: usize) {
    let server = server().await;
    let ours = TempDir::new().unwrap();
    let db = client_db(&ours).await;
    let theirs = TempDir::new().unwrap();
    let local = LocalBackend::new(theirs.path()).await.unwrap();

    let mut wanted = Vec::new();
    for n in 0..files {
        let content = format!("file {n} of the pull; ").repeat(64).into_bytes();
        db.put_compressed_chunk(&Oid::hash(&content), &content)
            .await
            .unwrap();
        let id = file_of_chunk(&db, &content).await;
        let base = format!("base:{}", Oid::hash(b"a base that is gone").to_hex());
        let key = format!("chunk-deltas/{}", id.to_hex());
        local.put(&key, b"payload").await.unwrap();
        local
            .put(&format!("{key}.meta"), base.as_bytes())
            .await
            .unwrap();
        wanted.push((id, content));
    }
    let ids: Vec<Oid> = wanted.iter().map(|(id, _)| *id).collect();

    let client = ProtocolClient::new(server.url.clone());
    client
        .upload_chunked_objects(&db, &ids, |_, _| {})
        .await
        .unwrap();
    let clone = client_db(&theirs).await;
    client
        .download_chunked_objects(&clone, &ids, |_, _, _| {})
        .await
        .unwrap();
    for (id, content) in wanted {
        assert_eq!(clone.read(&id).await.unwrap(), content);
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn one_file_is_downloaded_over_an_orphaned_difference() {
    pull_over_orphans(1).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn several_files_are_downloaded_over_orphaned_differences() {
    pull_over_orphans(2).await;
}
