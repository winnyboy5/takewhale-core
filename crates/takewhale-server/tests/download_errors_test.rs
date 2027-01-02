// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! S12: a storage fault while reading a manifest or a difference is 503, which
//! the client retries, not 404, which is final for it. Also: a difference is
//! not offered for a chunk that is stored in full.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode, header};
use axum::response::Response;
use takewhale_server::{AppState, create_router};
use takewhale_storage::{LocalBackend, NamespacedBackend, StorageBackend};
use takewhale_versioning::Oid;
use tempfile::TempDir;
use tower::util::ServiceExt;

async fn send(state: &Arc<AppState>, method: &str, uri: &str, body: String) -> Response {
    let request = Request::builder()
        .header("x-takewhale-protocol", "1")
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .body(Body::from(body))
        .unwrap();
    create_router(Arc::clone(state))
        .oneshot(request)
        .await
        .unwrap()
}

/// A server with one project, and that project's store.
async fn project() -> (TempDir, Arc<AppState>, Arc<dyn StorageBackend>) {
    let dir = TempDir::new().unwrap();
    let takewhale = dir.path().join("repoA").join(".takewhale");
    std::fs::create_dir_all(takewhale.join("refs/heads")).unwrap();
    let state = Arc::new(AppState::new(dir.path().to_path_buf()));
    // Writes the layout marker, before the first object.
    let opened = send(&state, "GET", "/repoA/info/refs", String::new()).await;
    assert_eq!(opened.status(), StatusCode::OK);
    let root: Arc<dyn StorageBackend> = Arc::new(LocalBackend::new(&takewhale).await.unwrap());
    let storage = Arc::new(NamespacedBackend::new(root, "repoA").unwrap());
    (dir, state, storage)
}

fn file_holding(dir: &Path, content: &[u8]) -> Option<PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        if path.is_dir() {
            file_holding(&path, content)
        } else {
            (std::fs::read(&path).ok()? == content).then_some(path)
        }
    })
}

#[tokio::test]
async fn an_unreadable_object_is_503_and_a_missing_one_404() {
    let (dir, state, storage) = project().await;
    let id = Oid::hash(b"object").to_hex();
    for (route, key) in [
        ("manifests", format!("manifests/{id}")),
        ("chunk-deltas", format!("chunk-deltas/{id}")),
    ] {
        let uri = format!("/repoA/{route}/{id}");
        let missing = send(&state, "GET", &uri, String::new()).await;
        assert_eq!(missing.status(), StatusCode::NOT_FOUND, "{route}");

        // A folder in the object's place: it is there, and reading it fails.
        let marker = format!("marker for {route}").into_bytes();
        storage.put(&key, &marker).await.unwrap();
        let path = file_holding(dir.path(), &marker).expect("the object's file");
        std::fs::remove_file(&path).unwrap();
        std::fs::create_dir(&path).unwrap();

        let broken = send(&state, "GET", &uri, String::new()).await;
        assert_eq!(broken.status(), StatusCode::SERVICE_UNAVAILABLE, "{route}");
        assert!(
            broken.headers().contains_key(header::RETRY_AFTER),
            "{route}"
        );
    }
}

/// A chunk stored only as a difference, whose `.meta` cannot be read.
#[tokio::test]
async fn an_unreadable_difference_note_is_503_on_the_chunk_route() {
    let (dir, state, storage) = project().await;
    let id = Oid::hash(b"object").to_hex();
    let uri = format!("/repoA/chunks/{id}");
    let missing = send(&state, "GET", &uri, String::new()).await;
    assert_eq!(missing.status(), StatusCode::NOT_FOUND);

    let marker = b"marker for the note".to_vec();
    storage
        .put(&format!("chunk-deltas/{id}.meta"), &marker)
        .await
        .unwrap();
    let path = file_holding(dir.path(), &marker).expect("the object's file");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();

    let broken = send(&state, "GET", &uri, String::new()).await;
    assert_eq!(broken.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert!(broken.headers().contains_key(header::RETRY_AFTER));
}

#[tokio::test]
async fn a_chunk_stored_in_full_is_not_offered_as_a_difference() {
    let (_dir, state, storage) = project().await;
    let [full, difference, base] =
        [b"full".as_slice(), b"difference", b"base"].map(|c| Oid::hash(c).to_hex());
    for id in [&full, &difference] {
        let meta = format!("base:{base}");
        storage
            .put(&format!("chunk-deltas/{id}.meta"), meta.as_bytes())
            .await
            .unwrap();
        storage
            .put(&format!("chunk-deltas/{id}"), b"payload")
            .await
            .unwrap();
    }
    storage
        .put(&format!("chunks/{full}"), b"the whole chunk")
        .await
        .unwrap();

    let asked = format!(r#"["{full}","{difference}"]"#);
    let answer = send(&state, "POST", "/repoA/chunk-deltas/check", asked).await;
    assert_eq!(answer.status(), StatusCode::OK);
    let body = to_bytes(answer.into_body(), 4096).await.unwrap();
    let offered: std::collections::HashMap<String, String> = serde_json::from_slice(&body).unwrap();
    assert_eq!(offered, [(difference, base)].into());
}
