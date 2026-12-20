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
