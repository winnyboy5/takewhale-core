// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #184: a chunk, chunk delta or manifest upload bigger than its own limit is
//! refused with 413 before the handler runs, instead of being buffered up to
//! the 2 GiB request limit.
//!
//! Each body is one frame made from `vec![0; n]`, which the allocator hands
//! out as untouched zero pages, so the test does not really use the memory.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use std::sync::Arc;
use tower::ServiceExt;

async fn put(app: axum::Router, uri: &str, len: usize) -> StatusCode {
    let body = Body::from(bytes::Bytes::from(vec![0u8; len]));
    let req = Request::builder()
        .header("x-takewhale-protocol", "1")
        .method("PUT")
        .uri(uri)
        .header("x-takewhale-delta-base", "b".repeat(64))
        .body(body)
        .unwrap();
    app.oneshot(req).await.unwrap().status()
}

#[tokio::test]
async fn uploads_over_their_own_limit_are_refused_with_413() {
    let tmp = tempfile::tempdir().unwrap();
    let state = Arc::new(takewhale_server::AppState::new(tmp.path().to_path_buf()));
    let id = "a".repeat(64);
    let cases = [
        (
            format!("/repo/chunks/{id}"),
            takewhale_server::MAX_CHUNK_BODY,
        ),
        (
            format!("/repo/chunk-deltas/{id}"),
            takewhale_server::MAX_CHUNK_BODY,
        ),
        (
            format!("/repo/manifests/{id}"),
            takewhale_server::MAX_MANIFEST_BODY,
        ),
    ];
    for (uri, limit) in cases {
        let app = takewhale_server::create_router(Arc::clone(&state));
        assert_eq!(
            put(app, &uri, limit + 1).await,
            StatusCode::PAYLOAD_TOO_LARGE,
            "{uri} must refuse a body over {limit} bytes"
        );
        // A body of exactly the limit is not refused for its size. (The
        // manifest one is skipped: its handler would really read 256 MiB.)
        if limit == takewhale_server::MAX_CHUNK_BODY {
            let app = takewhale_server::create_router(Arc::clone(&state));
            assert_ne!(
                put(app, &uri, limit).await,
                StatusCode::PAYLOAD_TOO_LARGE,
                "{uri} must take a body of exactly {limit} bytes"
            );
        }
        let app = takewhale_server::create_router(Arc::clone(&state));
        assert_ne!(
            put(app, &uri, 16).await,
            StatusCode::PAYLOAD_TOO_LARGE,
            "{uri} must still take a small body"
        );
    }
}

/// #183: the upload gate is on the uploads alone. While an upload holds the
/// whole budget, downloads from the same paths are still served.
#[tokio::test]
async fn downloads_are_not_held_by_the_upload_budget() {
    let tmp = tempfile::tempdir().unwrap();
    let state = Arc::new(
        takewhale_server::AppState::new(tmp.path().to_path_buf()).with_load_limits(
            takewhale_server::overload::LoadLimits::new(1, 1, std::time::Duration::ZERO),
        ),
    );
    let id = "a".repeat(64);
    // An upload whose body never comes holds the 1 MiB budget.
    let (_keep, never) = tokio::sync::oneshot::channel::<()>();
    let body = Body::from_stream(futures::stream::once(async move {
        let _ = never.await;
        Ok::<_, std::io::Error>(bytes::Bytes::new())
    }));
    let held = Request::builder()
        .header("x-takewhale-protocol", "1")
        .method("PUT")
        .uri(format!("/repo/chunks/{id}"))
        .header("content-length", 1024 * 1024)
        .body(body)
        .unwrap();
    let app = takewhale_server::create_router(Arc::clone(&state));
    tokio::spawn(async move {
        let _ = app.oneshot(held).await;
    });
    for _ in 0..200 {
        if state.load.free_upload_mib() == 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    assert_eq!(
        state.load.free_upload_mib(),
        0,
        "the upload holds the budget"
    );

    for path in ["chunks", "chunk-deltas", "manifests"] {
        let app = takewhale_server::create_router(Arc::clone(&state));
        let req = Request::builder()
            .header("x-takewhale-protocol", "1")
            .uri(format!("/repo/{path}/{id}"))
            .body(Body::empty())
            .unwrap();
        let resp = app.oneshot(req).await.unwrap();
        assert_ne!(resp.status(), StatusCode::SERVICE_UNAVAILABLE, "GET {path}");
    }
    // And another upload is told the server is busy.
    let app = takewhale_server::create_router(Arc::clone(&state));
    assert_eq!(
        put(app, &format!("/repo/chunks/{id}"), 16).await,
        StatusCode::SERVICE_UNAVAILABLE
    );
}
