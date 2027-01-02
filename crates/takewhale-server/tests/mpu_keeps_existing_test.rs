// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! N4: completing a multipart upload never replaces a stored object. GCS has
//! no write-once condition there, so the server has to look.

#![allow(clippy::unwrap_used)]

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use takewhale_server::{AppState, create_router};
use takewhale_storage::{LocalBackend, MpuCompletedPart, StorageBackend};
use takewhale_versioning::Oid;
use tempfile::TempDir;
use tower::util::ServiceExt;

/// A backend whose multipart completion replaces the object, as GCS does.
#[derive(Debug)]
struct Overwrites(LocalBackend, Faults);

#[derive(Debug, Default)]
struct Faults {
    /// `exists` cannot answer.
    unsure: AtomicBool,
    /// Keys whose upload was aborted.
    aborted: Mutex<Vec<String>>,
}

#[async_trait::async_trait]
impl StorageBackend for Overwrites {
    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
        self.0.get(key).await
    }
    async fn put(&self, key: &str, data: &[u8]) -> anyhow::Result<()> {
        self.0.put(key, data).await
    }
    async fn exists(&self, key: &str) -> anyhow::Result<bool> {
        anyhow::ensure!(!self.1.unsure.load(Ordering::SeqCst), "no answer");
        self.0.exists(key).await
    }
    async fn head(&self, key: &str) -> anyhow::Result<Option<u64>> {
        self.0.head(key).await
    }
    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        self.0.delete(key).await
    }
    async fn list_objects(&self, prefix: &str) -> anyhow::Result<Vec<String>> {
        self.0.list_objects(prefix).await
    }
    async fn complete_presigned_mpu(
        &self,
        key: &str,
        _upload_id: &str,
        _parts: Vec<MpuCompletedPart>,
    ) -> anyhow::Result<()> {
        self.0.put(key, b"the second upload").await
    }
    async fn abort_presigned_mpu(&self, key: &str, _upload_id: &str) -> anyhow::Result<()> {
        self.1.aborted.lock().unwrap().push(key.to_string());
        Ok(())
    }
}

#[tokio::test]
async fn a_second_upload_leaves_the_stored_object_as_it_is() {
    let dir = TempDir::new().unwrap();
    let repo = dir.path().join("repoA");
    std::fs::create_dir_all(repo.join(".takewhale")).unwrap();
    let backend = Arc::new(Overwrites(
        LocalBackend::new(dir.path().join("store")).await.unwrap(),
        Faults::default(),
    ));
    let state = Arc::new(AppState::new(dir.path().to_path_buf()));
    state
        .storage_backends
        .write()
        .await
        .insert(repo, Arc::clone(&backend) as Arc<dyn StorageBackend>);

    let id = Oid::hash(b"pack").to_hex();
    for (route, key) in [("packs", "packs"), ("chunks", "chunks")] {
        let key = format!("{key}/{id}");
        let complete = || async {
            let body = format!(
                r#"{{"chunk_id":"{id}","upload_id":"u","parts":[{{"part_number":1,"etag":"e"}}]}}"#
            );
            let request = Request::builder()
                .header("x-takewhale-protocol", "1")
                .method("POST")
                .uri(format!("/repoA/{route}/mpu/complete"))
                .header("content-type", "application/json")
                .body(Body::from(body))
                .unwrap();
            create_router(Arc::clone(&state))
                .oneshot(request)
                .await
                .unwrap()
                .status()
        };

        // Nothing there yet: completed as usual.
        assert_eq!(complete().await, StatusCode::NO_CONTENT, "{route}");
        assert_eq!(backend.get(&key).await.unwrap(), b"the second upload");

        backend.put(&key, b"the good one").await.unwrap();
        assert_eq!(complete().await, StatusCode::NO_CONTENT, "{route}");
        assert_eq!(backend.get(&key).await.unwrap(), b"the good one", "{route}");
        assert_eq!(backend.1.aborted.lock().unwrap().pop(), Some(key.clone()));

        backend.1.unsure.store(true, Ordering::SeqCst);
        assert_eq!(complete().await, StatusCode::SERVICE_UNAVAILABLE, "{route}");
        assert_eq!(backend.get(&key).await.unwrap(), b"the good one", "{route}");
        assert!(backend.1.aborted.lock().unwrap().is_empty(), "{route}");
        backend.1.unsure.store(false, Ordering::SeqCst);
    }
}
