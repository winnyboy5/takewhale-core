// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #140: client and server agree on the protocol version, else 426.
//!
//! Every transfer, ref and lock route wants `x-takewhale-protocol: 1`. A
//! request without it (a 0.9.x client) or with another number gets
//! `426 Upgrade Required` and a JSON body naming the side to upgrade. Browse,
//! sign-in, admin and health routes stay open. With auth on, the check runs
//! after sign-in, so a caller without a login learns nothing from it.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use std::sync::Arc;
use takewhale_security::auth::{ApiKeyAuth, JwtAuth, User, user::Role};
use takewhale_server::{AppState, create_router};
use tempfile::TempDir;
use tower::util::ServiceExt;

const HEADER: &str = "x-takewhale-protocol";

struct Answer {
    status: StatusCode,
    header: Option<String>,
    body: serde_json::Value,
}

async fn send(state: &Arc<AppState>, method: &str, uri: &str, headers: &[(&str, &str)]) -> Answer {
    let mut b = Request::builder().uri(uri).method(method);
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    let request = if method == "POST" {
        b.header("Content-Type", "application/json")
            .body(Body::from(r#"{"path":"a.psd","owner":"alice"}"#))
    } else {
        b.body(Body::empty())
    }
    .unwrap();
    let response = create_router(Arc::clone(state))
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let header = response
        .headers()
        .get(HEADER)
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned);
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    let body = serde_json::from_slice(&bytes).unwrap_or(serde_json::Value::Null);
    Answer {
        status,
        header,
        body,
    }
}

fn open_state() -> (Arc<AppState>, TempDir) {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("r/.takewhale/refs/heads")).unwrap();
    (Arc::new(AppState::new(dir.path().to_path_buf())), dir)
}

#[tokio::test]
async fn refs_without_the_header_is_426_and_names_the_client() {
    let (state, _dir) = open_state();
    let a = send(&state, "GET", "/r/info/refs", &[]).await;
    assert_eq!(a.status, StatusCode::UPGRADE_REQUIRED, "{}", a.body);
    assert_eq!(a.body["code"], "protocol_mismatch", "{}", a.body);
    assert_eq!(a.body["server_protocol"], 1, "{}", a.body);
    assert!(a.body["client_protocol"].is_null(), "{}", a.body);
    assert_eq!(a.body["upgrade"], "client", "{}", a.body);
    assert_eq!(a.header.as_deref(), Some("1"));
}

#[tokio::test]
async fn another_number_is_426() {
    let (state, _dir) = open_state();
    let newer = send(&state, "GET", "/r/info/refs", &[(HEADER, "2")]).await;
    assert_eq!(newer.status, StatusCode::UPGRADE_REQUIRED);
    assert_eq!(newer.body["client_protocol"], 2, "{}", newer.body);
    assert_eq!(newer.body["upgrade"], "server", "{}", newer.body);
    let older = send(&state, "GET", "/r/info/refs", &[(HEADER, "0")]).await;
    assert_eq!(older.status, StatusCode::UPGRADE_REQUIRED);
    assert_eq!(older.body["upgrade"], "client", "{}", older.body);
    let junk = send(&state, "GET", "/r/info/refs", &[(HEADER, "one")]).await;
    assert_eq!(junk.status, StatusCode::UPGRADE_REQUIRED);
    assert!(junk.body["client_protocol"].is_null(), "{}", junk.body);
}

#[tokio::test]
async fn the_same_number_gets_refs_with_the_versions() {
    let (state, _dir) = open_state();
    let a = send(&state, "GET", "/r/info/refs", &[(HEADER, "1")]).await;
    assert_eq!(a.status, StatusCode::OK, "{}", a.body);
    assert_eq!(a.body["protocol_version"], 1, "{}", a.body);
    assert_eq!(
        a.body["server_version"],
        env!("CARGO_PKG_VERSION"),
        "{}",
        a.body
    );
    assert_eq!(a.header.as_deref(), Some("1"));
}

/// The first push to a new repository reads a 404: it must still carry the
/// server's number, so the client can tell a v1 server from a 0.9.x one.
#[tokio::test]
async fn a_missing_repository_404_carries_the_server_number() {
    let (state, _dir) = open_state();
    let a = send(&state, "GET", "/new/info/refs", &[(HEADER, "1")]).await;
    assert_eq!(a.status, StatusCode::NOT_FOUND);
    assert_eq!(a.header.as_deref(), Some("1"));
}

#[tokio::test]
async fn locks_refs_update_and_transfer_routes_are_gated() {
    let (state, _dir) = open_state();
    for (method, uri) in [
        ("POST", "/r/locks"),
        ("GET", "/r/locks"),
        ("DELETE", "/r/locks/abc"),
        ("POST", "/r/refs/update"),
        ("POST", "/r/objects/want"),
        ("GET", "/r/objects/pack"),
        ("POST", "/r/chunks/check"),
        ("GET", "/r/encryption-key"),
        ("POST", "/r/packs/rebuild-index"),
        ("GET", &format!("/r/manifests/{}", "ab".repeat(32))),
        ("GET", &format!("/r/chunks/{}", "ab".repeat(32))),
    ] {
        let a = send(&state, method, uri, &[]).await;
        assert_eq!(a.status, StatusCode::UPGRADE_REQUIRED, "{method} {uri}");
        assert_eq!(a.body["code"], "protocol_mismatch", "{method} {uri}");
    }
}

#[tokio::test]
async fn browse_and_health_stay_open() {
    let (state, _dir) = open_state();
    for uri in [
        "/r/tree",
        "/r/tree/a",
        "/r/files/a.psd",
        "/healthz",
        "/health",
    ] {
        let a = send(&state, "GET", uri, &[]).await;
        assert_ne!(a.status, StatusCode::UPGRADE_REQUIRED, "{uri}");
    }
}

/// With auth on, a caller without a login sees 401 and no protocol number;
/// a signed-in caller without the header sees 426. Sign-in stays open.
#[tokio::test]
async fn the_check_runs_after_sign_in() {
    let dir = TempDir::new().unwrap();
    std::fs::create_dir_all(dir.path().join("r/.takewhale/refs/heads")).unwrap();
    let secret = "test-secret-key-for-protocol-version";
    let state = Arc::new(AppState::new_with_auth(
        dir.path().to_path_buf(),
        secret,
        Arc::new(ApiKeyAuth::new()),
    ));
    let anon = send(&state, "GET", "/r/info/refs", &[]).await;
    assert_eq!(anon.status, StatusCode::UNAUTHORIZED);
    assert_eq!(anon.header, None);

    let user = User::new(
        "someone".into(),
        "someone".into(),
        "someone@example.com".into(),
        Role::Write,
    );
    state
        .auth_service()
        .unwrap()
        .credentials_store
        .register_user(user, "render farm quiet hum")
        .await
        .unwrap();
    let token = JwtAuth::new(secret)
        .generate_token("someone", vec!["repo:read".into(), "repo:write".into()])
        .unwrap();
    let bearer = format!("Bearer {token}");
    let signed = send(&state, "GET", "/r/info/refs", &[("Authorization", &bearer)]).await;
    assert_eq!(
        signed.status,
        StatusCode::UPGRADE_REQUIRED,
        "{}",
        signed.body
    );
    let ok = send(
        &state,
        "GET",
        "/r/info/refs",
        &[("Authorization", &bearer), (HEADER, "1")],
    )
    .await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.body);

    let login = send(&state, "POST", "/auth/login", &[]).await;
    assert_ne!(login.status, StatusCode::UPGRADE_REQUIRED);
}
