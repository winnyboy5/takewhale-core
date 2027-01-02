// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Serving a clone holds only the objects in flight, not every small file of
//! the project. One test only: the allocator and the environment are process
//! wide.

use axum::{body::Body, http::Request};
use futures::StreamExt;
use std::sync::Arc;
use takewhale_server::{AppState, create_router};
use takewhale_storage::{LocalBackend, NamespacedBackend, StorageBackend};
use takewhale_test_utils::PeakAlloc;
use takewhale_versioning::{
    Commit, FileMode, ObjectDatabase, ObjectType, Signature, Tree, TreeEntry,
};
use tower::util::ServiceExt;

#[global_allocator]
static ALLOC: PeakAlloc = PeakAlloc::new();

const FILE: usize = 256 * 1024;

/// Peak extra heap while the server sends a clone of `files` small files.
async fn clone_peak(files: usize) -> usize {
    let dir = tempfile::tempdir().unwrap();
    let takewhale = dir.path().join("repoA/.takewhale");
    std::fs::create_dir_all(&takewhale).unwrap();
    // The server writes the layout marker when it opens the empty store; it
    // refuses a store that holds data without one.
    let app = create_router(Arc::new(AppState::new(dir.path().to_path_buf())));
    let request = Request::get("/repoA/info/refs")
        .header("x-takewhale-protocol", "1")
        .body(Body::empty())
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    assert!(response.status().is_success(), "fixture");
    let root: Arc<dyn StorageBackend> = Arc::new(LocalBackend::new(&takewhale).await.unwrap());
    let storage = Arc::new(NamespacedBackend::new(root, "repoA").unwrap());
    let db = ObjectDatabase::new(storage, 1);
    let mut tree = Tree::new();
    let mut content = vec![0u8; FILE];
    for i in 0..files {
        content[..8].copy_from_slice(&(i as u64).to_le_bytes());
        let oid = db.write(ObjectType::Blob, &content).await.unwrap();
        tree.add_entry(TreeEntry::new(
            format!("f{i:04}.bin"),
            FileMode::Regular,
            oid,
        ));
    }
    let tree_oid = tree.write(&db).await.unwrap();
    let author = Signature::now("Tester".to_string(), "t@test.io".to_string());
    let commit = Commit::new(tree_oid, author.clone(), author, "small".to_string());
    let tip = commit.write(&db).await.unwrap();
    drop(db);

    let start = ALLOC.reset();
    let want = serde_json::json!({"want": [tip.to_hex()], "have": []});
    let request = Request::post("/repoA/objects/want")
        .header("x-takewhale-protocol", "1")
        .header("content-type", "application/json")
        .body(Body::from(want.to_string()))
        .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let body = axum::body::to_bytes(response.into_body(), 4096)
        .await
        .unwrap();
    let answer: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let request = Request::get("/repoA/objects/pack")
        .header("x-takewhale-protocol", "1")
        .header("X-Request-ID", answer["request_id"].as_str().unwrap())
        .body(Body::empty())
        .unwrap();
    let response = app.oneshot(request).await.unwrap();
    assert!(response.status().is_success());
    // Drop each piece as it arrives: only the server's memory is measured.
    let mut stream = response.into_body().into_data_stream();
    let mut received = 0;
    while let Some(piece) = stream.next().await {
        received += piece.unwrap().len();
    }
    assert!(received > 0);
    ALLOC.peak_over(start)
}

#[test]
fn clone_memory_does_not_grow_with_the_number_of_small_files() {
    // The object cache is bounded separately; here it would hide the walk.
    takewhale_test_utils::set_var("TAKEWHALE_ODB_CACHE_MB", "0");
    let runtime = tokio::runtime::Runtime::new().unwrap();
    let (few, many) = runtime.block_on(async { (clone_peak(60).await, clone_peak(180).await) });
    eprintln!("PEAK few={few} many={many}");
    // 120 more files of 256 KiB are 30 MiB if the walk keeps them.
    assert!(many < few + 10 * 1024 * 1024, "few={few} many={many}");
}
