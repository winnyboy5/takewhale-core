// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! What an API key may do compared with its owner, and that a repository name
//! cannot be respelled to get around its grants.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use std::path::PathBuf;
use std::sync::Arc;
use takewhale_security::auth::{ApiKeyAuth, GrantLevel, JwtAuth, User, user::Role};
use takewhale_server::{AppState, create_router};
use tempfile::TempDir;
use tower::util::ServiceExt;

const PASSWORD: &str = "render farm quiet hum";
const ALL: [&str; 4] = ["repo:read", "repo:write", "repo:admin", "user:manage"];
const NO_UPDATES: &str = r#"{"updates":[],"force":false}"#;
const NEW_PASSWORD: &str =
    r#"{"current_password":"render farm quiet hum","new_password":"slow river under old bridge"}"#;

enum Auth<'a> {
    None,
    Token(&'a str),
    Key(&'a str),
}
use Auth::{Key, Token};

struct Fx {
    state: Arc<AppState>,
    repos_dir: PathBuf,
    admin: String,
}

/// An admin and a writer, plus one real repository, `studio`.
async fn fixture() -> Fx {
    let repos_dir = TempDir::new().unwrap().keep();
    let secret = "test-secret-key-for-access-rights";
    let state = Arc::new(AppState::new_with_auth(
        repos_dir.clone(),
        secret,
        Arc::new(ApiKeyAuth::new()),
    ));
    for (id, role) in [("admin-user", Role::Admin), ("write-user", Role::Write)] {
        let user = User::new(id.into(), id.into(), format!("{id}@example.com"), role);
        state
            .auth_service()
            .unwrap()
            .credentials_store
            .register_user(user, PASSWORD)
            .await
            .unwrap();
    }
    let admin = JwtAuth::new(secret)
        .generate_token("admin-user", ALL.map(String::from).to_vec())
        .unwrap();
    let fx = Fx {
        state,
        repos_dir,
        admin,
    };
    create_repo(&fx, "studio").await;
    fx
}

async fn create_repo(fx: &Fx, name: &str) {
    let body = format!(r#"{{"name":"{name}"}}"#);
    let (status, _) = call(fx, "POST", "/admin/repos", Token(&fx.admin), Some(&body)).await;
    assert_eq!(status, StatusCode::CREATED);
}

/// A new API key as `(id, plaintext)`.
async fn key(fx: &Fx, owner: &str, permissions: &[&str]) -> (String, String) {
    let (plain, info) = fx
        .state
        .auth()
        .unwrap()
        .api_key_auth()
        .generate_key(
            owner.into(),
            "test".into(),
            permissions.iter().map(|p| p.to_string()).collect(),
        )
        .await
        .unwrap();
    (info.id, plain)
}

async fn call(
    fx: &Fx,
    method: &str,
    uri: &str,
    auth: Auth<'_>,
    body: Option<&str>,
) -> (StatusCode, String) {
    let mut b = Request::builder()
        .header("x-takewhale-protocol", "1")
        .uri(uri)
        .method(method);
    match auth {
        Auth::None => {}
        Token(t) => b = b.header("Authorization", format!("Bearer {t}")),
        Key(k) => b = b.header("X-API-Key", k),
    }
    let request = match body {
        Some(json) => b
            .header("Content-Type", "application/json")
            .body(Body::from(json.to_string())),
        None => b.body(Body::empty()),
    }
    .unwrap();
    let response = create_router(Arc::clone(&fx.state))
        .oneshot(request)
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
        .await
        .unwrap();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

async fn status(fx: &Fx, method: &str, uri: &str, auth: Auth<'_>) -> StatusCode {
    call(fx, method, uri, auth, None).await.0
}

/// The permissions of the key that `POST /auth/keys` minted.
async fn minted(fx: &Fx, auth: Auth<'_>, body: &str) -> Vec<String> {
    let (status, text) = call(fx, "POST", "/auth/keys", auth, Some(body)).await;
    assert_eq!(status, StatusCode::CREATED);
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    serde_json::from_value(json["permissions"].clone()).unwrap()
}

#[tokio::test]
async fn read_key_of_admin_can_read() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["repo:read"]).await;
    let s = status(&fx, "GET", "/studio/info/refs", Key(&k)).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn read_key_of_admin_cannot_write() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["repo:read"]).await;
    let (s, _) = call(
        &fx,
        "POST",
        "/studio/refs/update",
        Key(&k),
        Some(NO_UPDATES),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn read_key_of_admin_cannot_list_users() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["repo:read"]).await;
    let s = status(&fx, "GET", "/auth/users", Key(&k)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn read_key_cannot_mint_a_stronger_key() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["repo:read"]).await;

    let asked = r#"{"name":"more","permissions":["repo:read","repo:write","user:manage"]}"#;
    assert_eq!(minted(&fx, Key(&k), asked).await, ["repo:read"]);
    assert_eq!(
        minted(&fx, Key(&k), r#"{"name":"all"}"#).await,
        ["repo:read"]
    );

    let other = r#"{"name":"other","user_id":"write-user"}"#;
    let (s, _) = call(&fx, "POST", "/auth/keys", Key(&k), Some(other)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn key_that_manages_users_passes_on_only_its_own_rights() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["repo:read", "user:manage"]).await;
    let other = r#"{"name":"other","user_id":"write-user"}"#;
    assert_eq!(minted(&fx, Key(&k), other).await, ["repo:read"]);
}

#[tokio::test]
async fn read_key_cannot_change_the_password() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["repo:read"]).await;
    let (s, _) = call(&fx, "POST", "/auth/password", Key(&k), Some(NEW_PASSWORD)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn read_key_cannot_remove_keys() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["repo:read"]).await;
    let (id, other) = key(&fx, "admin-user", &ALL).await;

    let s = status(&fx, "DELETE", &format!("/auth/keys/{id}"), Key(&k)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let s = status(&fx, "GET", "/studio/info/refs", Key(&other)).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn full_key_keeps_working() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &ALL).await;
    let (id, _) = key(&fx, "admin-user", &["repo:read"]).await;

    let (s, _) = call(
        &fx,
        "POST",
        "/studio/refs/update",
        Key(&k),
        Some(NO_UPDATES),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    let s = status(&fx, "GET", "/auth/users", Key(&k)).await;
    assert_eq!(s, StatusCode::OK);
    let s = status(&fx, "DELETE", &format!("/auth/keys/{id}"), Key(&k)).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&fx, "POST", "/auth/password", Key(&k), Some(NEW_PASSWORD)).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn sign_in_token_keeps_working() {
    let fx = fixture().await;
    let (id, _) = key(&fx, "admin-user", &["repo:read"]).await;
    let admin = || Token(&fx.admin);

    let (s, _) = call(
        &fx,
        "POST",
        "/studio/refs/update",
        admin(),
        Some(NO_UPDATES),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(
        minted(&fx, admin(), r#"{"name":"all"}"#).await.len(),
        ALL.len()
    );
    let s = status(&fx, "DELETE", &format!("/auth/keys/{id}"), admin()).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    let (s, _) = call(&fx, "POST", "/auth/password", admin(), Some(NEW_PASSWORD)).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn write_grant_does_not_widen_a_read_key() {
    let fx = fixture().await;
    fx.state
        .grants
        .grant("write-user", "studio", GrantLevel::Write)
        .await
        .unwrap();
    let (_, read) = key(&fx, "write-user", &["repo:read"]).await;
    let (_, write) = key(&fx, "write-user", &["repo:read", "repo:write"]).await;

    let (s, _) = call(
        &fx,
        "POST",
        "/studio/refs/update",
        Key(&read),
        Some(NO_UPDATES),
    )
    .await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let s = status(&fx, "GET", "/studio/info/refs", Key(&read)).await;
    assert_eq!(s, StatusCode::OK);
    let (s, _) = call(
        &fx,
        "POST",
        "/studio/refs/update",
        Key(&write),
        Some(NO_UPDATES),
    )
    .await;
    assert_eq!(s, StatusCode::OK);
}

/// Only Windows and macOS open a folder under other capitals.
#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn other_capitals_do_not_get_around_grants() {
    let fx = fixture().await;
    fx.state
        .grants
        .grant("admin-user", "studio", GrantLevel::Admin)
        .await
        .unwrap();
    let (_, k) = key(&fx, "write-user", &["repo:read"]).await;

    let s = status(&fx, "GET", "/studio/info/refs", Key(&k)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let s = status(&fx, "GET", "/STUDIO/info/refs", Key(&k)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let s = status(&fx, "GET", "/Studio/info/refs", Token(&fx.admin)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn trailing_dot_is_refused() {
    let fx = fixture().await;
    let s = status(&fx, "GET", "/studio./info/refs", Token(&fx.admin)).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn unknown_name_auth_and_health_are_unaffected() {
    let fx = fixture().await;
    let s = status(&fx, "GET", "/nothing/info/refs", Token(&fx.admin)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let s = status(&fx, "GET", "/auth/whoami", Token(&fx.admin)).await;
    assert_eq!(s, StatusCode::OK);
    let s = status(&fx, "GET", "/health", Auth::None).await;
    assert_eq!(s, StatusCode::OK);
}

const NEW_ADMIN: &str = r#"{"username":"second","email":"second@example.com","password":"render farm quiet hum","role":"Admin"}"#;
const MAKE_ADMIN: &str = r#"{"role":"Admin"}"#;
const GRANT_ADMIN: &str = r#"{"repo":"studio","level":"admin"}"#;

/// The three ways to give an account admin rights.
async fn hand_out_admin(fx: &Fx, k: &str) -> [StatusCode; 3] {
    [
        call(fx, "POST", "/auth/users", Key(k), Some(NEW_ADMIN))
            .await
            .0,
        call(
            fx,
            "PATCH",
            "/auth/users/write-user/role",
            Key(k),
            Some(MAKE_ADMIN),
        )
        .await
        .0,
        call(
            fx,
            "POST",
            "/auth/users/write-user/grants",
            Key(k),
            Some(GRANT_ADMIN),
        )
        .await
        .0,
    ]
}

#[tokio::test]
async fn user_manage_key_cannot_hand_out_admin() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["user:manage"]).await;
    assert_eq!(hand_out_admin(&fx, &k).await, [StatusCode::FORBIDDEN; 3]);
}

#[tokio::test]
async fn full_admin_key_can_hand_out_admin() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &ALL).await;
    assert_eq!(
        hand_out_admin(&fx, &k).await,
        [StatusCode::CREATED, StatusCode::OK, StatusCode::NO_CONTENT]
    );
}

#[tokio::test]
async fn user_manage_key_of_admin_cannot_write_to_a_project() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["repo:read", "user:manage"]).await;
    let evict = r#"{"oids":[],"evict_invalid":true}"#;

    for (method, uri, body) in [
        ("POST", "/studio/refs/update", Some(NO_UPDATES)),
        ("POST", "/studio/objects/verify-integrity", Some(evict)),
        ("DELETE", "/studio/locks/missing?force=1", None),
    ] {
        let (s, _) = call(&fx, method, uri, Key(&k), body).await;
        assert_eq!(s, StatusCode::FORBIDDEN, "{method} {uri}");
    }
}

#[tokio::test]
async fn user_manage_only_key_cannot_read_a_project() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["user:manage"]).await;
    let s = status(&fx, "GET", "/studio/info/refs", Key(&k)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn whoami_reports_the_rights_of_the_key() {
    let fx = fixture().await;
    let (_, k) = key(&fx, "admin-user", &["repo:read"]).await;
    let (s, text) = call(&fx, "GET", "/auth/whoami", Key(&k), None).await;
    assert_eq!(s, StatusCode::OK);
    let json: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(json["permissions"], serde_json::json!(["repo:read"]));
}

#[tokio::test]
async fn only_a_full_key_resets_a_password() {
    let fx = fixture().await;
    let (_, narrow) = key(&fx, "admin-user", &["user:manage"]).await;
    let (_, full) = key(&fx, "admin-user", &ALL).await;
    let uri = "/auth/users/write-user/password";
    let body = r#"{"new_password":"slow river under old bridge"}"#;

    let (s, _) = call(&fx, "PATCH", uri, Key(&narrow), Some(body)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    let (s, _) = call(&fx, "PATCH", uri, Key(&full), Some(body)).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn grant_under_other_capitals_is_refused() {
    let fx = fixture().await;
    let uri = "/auth/users/write-user/grants";
    let grant = |repo| format!(r#"{{"repo":"{repo}","level":"write"}}"#);

    let (s, _) = call(&fx, "POST", uri, Token(&fx.admin), Some(&grant("STUDIO"))).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let (s, _) = call(&fx, "POST", uri, Token(&fx.admin), Some(&grant("studio"))).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn admin_routes_refuse_other_capitals() {
    let fx = fixture().await;
    let admin = || Token(&fx.admin);

    let s = status(&fx, "GET", "/admin/repos/STUDIO/grants", admin()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    let uri = "/admin/repos/STUDIO?confirm=STUDIO";
    let s = status(&fx, "DELETE", uri, admin()).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
    assert!(fx.repos_dir.join("studio/.takewhale").is_dir());
}

#[tokio::test]
async fn folders_named_like_server_routes_do_not_block_them() {
    let fx = fixture().await;
    std::fs::create_dir(fx.repos_dir.join("Auth")).unwrap();
    std::fs::create_dir(fx.repos_dir.join("Admin")).unwrap();

    let login = format!(r#"{{"identifier":"admin-user","password":"{PASSWORD}"}}"#);
    let (s, _) = call(&fx, "POST", "/auth/login", Auth::None, Some(&login)).await;
    assert_eq!(s, StatusCode::OK);
    let s = status(&fx, "GET", "/admin/repos", Token(&fx.admin)).await;
    assert_eq!(s, StatusCode::OK);
}

#[tokio::test]
async fn without_sign_in_other_capitals_reveal_no_names() {
    let fx = fixture().await;
    let existing = status(&fx, "GET", "/STUDIO/info/refs", Auth::None).await;
    let missing = status(&fx, "GET", "/NOTHING/info/refs", Auth::None).await;
    assert_eq!(existing, StatusCode::UNAUTHORIZED);
    assert_eq!(missing, StatusCode::UNAUTHORIZED);
}

/// Only Windows and macOS open a link under other capitals.
#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn other_capitals_of_a_link_name_are_refused() {
    let fx = fixture().await;
    if !link_or_skip(&fx) {
        return;
    }
    let s = status(&fx, "GET", "/MIRROR/info/refs", Token(&fx.admin)).await;
    assert_eq!(s, StatusCode::NOT_FOUND);
}

/// Links `mirror` to `studio`. Says so where no link can be made, and fails
/// there on CI, which must run these tests.
fn link_or_skip(fx: &Fx) -> bool {
    let made = link_dir(&fx.repos_dir.join("studio"), &fx.repos_dir.join("mirror"));
    if !made {
        assert!(
            std::env::var_os("CI").is_none(),
            "cannot create a directory link on CI"
        );
        // Written directly: the test harness would swallow `eprintln!`.
        use std::io::Write;
        let _ = writeln!(std::io::stderr(), "SKIPPED: cannot create a directory link");
    }
    made
}

/// A directory link, or a junction where Windows forbids symlinks.
fn link_dir(target: &std::path::Path, link: &std::path::Path) -> bool {
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(target, link).is_ok()
    }
    #[cfg(windows)]
    {
        std::os::windows::fs::symlink_dir(target, link).is_ok()
            || std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(link)
                .arg(target)
                .output()
                .is_ok_and(|o| o.status.success())
    }
}

#[tokio::test]
async fn linked_repo_with_another_name_still_works() {
    let fx = fixture().await;
    if !link_or_skip(&fx) {
        return;
    }
    let s = status(&fx, "GET", "/mirror/info/refs", Token(&fx.admin)).await;
    assert_eq!(s, StatusCode::OK);
}

/// An account with role read and a write grant: its key pushes to that project,
/// if the key itself may write.
#[tokio::test]
async fn a_write_grant_lets_a_write_key_of_a_reader_push_to_that_project_only() {
    let fx = fixture().await;
    create_repo(&fx, "other").await;
    let user = User::new(
        "read-user".into(),
        "read-user".into(),
        "read-user@example.com".into(),
        Role::Read,
    );
    fx.state
        .auth_service()
        .unwrap()
        .credentials_store
        .register_user(user, PASSWORD)
        .await
        .unwrap();
    fx.state
        .grants
        .grant("read-user", "studio", GrantLevel::Write)
        .await
        .unwrap();

    let asked = r#"{"name":"w","permissions":["repo:read","repo:write","repo:admin"]}"#;
    let token = JwtAuth::new("test-secret-key-for-access-rights")
        .generate_token("read-user", vec!["repo:read".into()])
        .unwrap();
    assert_eq!(
        minted(&fx, Token(&token), asked).await,
        ["repo:read", "repo:write"]
    );

    let (_, write) = key(&fx, "read-user", &["repo:read", "repo:write"]).await;
    let (_, read) = key(&fx, "read-user", &["repo:read"]).await;
    let push = async |repo: &str, k: &str| {
        let uri = format!("/{repo}/refs/update");
        call(&fx, "POST", &uri, Key(k), Some(NO_UPDATES)).await.0
    };
    assert_eq!(push("studio", &write).await, StatusCode::OK);
    assert_eq!(push("studio", &read).await, StatusCode::FORBIDDEN);
    assert_eq!(push("other", &write).await, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn deleting_a_project_with_an_api_key_needs_repo_admin() {
    let fx = fixture().await;
    let uri = "/admin/repos/studio?confirm=studio&force=true";
    let (_, narrow) = key(&fx, "admin-user", &["repo:read", "user:manage"]).await;
    let s = status(&fx, "DELETE", uri, Key(&narrow)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
    assert!(fx.repos_dir.join("studio").is_dir());

    let (_, full) = key(&fx, "admin-user", &ALL).await;
    assert_eq!(status(&fx, "DELETE", uri, Key(&full)).await, StatusCode::OK);
}

/// An administrator's key narrowed to reading still reads a project whose
/// grants name someone else.
#[tokio::test]
async fn a_read_key_of_an_admin_reads_but_does_not_write_a_granted_project() {
    let fx = fixture().await;
    fx.state
        .grants
        .grant("write-user", "studio", GrantLevel::Write)
        .await
        .unwrap();
    let (_, read) = key(&fx, "admin-user", &["repo:read"]).await;

    let s = status(&fx, "GET", "/studio/info/refs", Key(&read)).await;
    assert_eq!(s, StatusCode::OK);
    let uri = "/studio/refs/update";
    let (s, _) = call(&fx, "POST", uri, Key(&read), Some(NO_UPDATES)).await;
    assert_eq!(s, StatusCode::FORBIDDEN);
}
