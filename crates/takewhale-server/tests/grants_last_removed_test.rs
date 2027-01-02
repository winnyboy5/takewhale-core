// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! X11: a repository whose last grant is removed, or whose only granted user is
//! deleted, does not open to every account again.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use takewhale_security::auth::user::Role;
use takewhale_security::auth::{ApiKeyAuth, JwtAuth, User};
use takewhale_server::{AppState, create_router};
use tempfile::TempDir;
use tower::util::ServiceExt;

const SECRET: &str = "test-secret-key-for-grant-tests";

async fn status(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    user: &str,
    body: &str,
) -> StatusCode {
    let token = JwtAuth::new(SECRET)
        .generate_token(user, vec!["repo:read".to_string()])
        .unwrap();
    let request = Request::builder()
        .header("x-takewhale-protocol", "1")
        .method(method)
        .uri(uri)
        .header("content-type", "application/json")
        .header("authorization", format!("Bearer {token}"))
        .body(Body::from(body.to_string()))
        .unwrap();
    create_router(Arc::clone(state))
        .oneshot(request)
        .await
        .unwrap()
        .status()
}

#[tokio::test]
async fn losing_the_last_grant_keeps_the_repo_closed() {
    let dir = TempDir::new().unwrap();
    for repo in ["revoked", "orphaned"] {
        std::fs::create_dir_all(dir.path().join(repo)).unwrap();
    }
    let state = Arc::new(AppState::new_with_auth(
        dir.path().to_path_buf(),
        SECRET,
        Arc::new(ApiKeyAuth::new()),
    ));
    for (id, role) in [
        ("boss", Role::Admin),
        ("granted", Role::Read),
        ("leaver", Role::Read),
        ("other", Role::Write),
    ] {
        let user = User::new(id.into(), id.into(), format!("{id}@example.com"), role);
        state
            .auth_service()
            .unwrap()
            .credentials_store
            .register_user(user, "render farm quiet hum")
            .await
            .unwrap();
    }

    for (user, repo) in [("granted", "revoked"), ("leaver", "orphaned")] {
        let uri = format!("/auth/users/{user}/grants");
        let body = format!(r#"{{"repo":"{repo}","level":"read"}}"#);
        let answer = status(&state, "POST", &uri, "boss", &body).await;
        assert_eq!(answer, StatusCode::NO_CONTENT);
    }
    let answer = status(
        &state,
        "DELETE",
        "/auth/users/granted/grants",
        "boss",
        r#"{"repo":"revoked"}"#,
    )
    .await;
    assert_eq!(answer, StatusCode::NO_CONTENT);
    let answer = status(&state, "DELETE", "/auth/users/leaver", "boss", "").await;
    assert_eq!(answer, StatusCode::NO_CONTENT);

    for repo in ["revoked", "orphaned"] {
        let uri = format!("/{repo}/info/refs");
        let answer = status(&state, "GET", &uri, "other", "").await;
        assert_eq!(answer, StatusCode::FORBIDDEN, "{repo}");
        let answer = status(&state, "GET", &uri, "boss", "").await;
        assert_eq!(answer, StatusCode::OK, "{repo}");
    }
}
