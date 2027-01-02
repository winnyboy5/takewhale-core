// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! A request must not damage or hide the data of a repository: ref names stay
//! below `refs/`, eviction needs write access, a broken branch or lock file is
//! never read as absent, and a clone works with any number of large files.

use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;
use takewhale_compression::{SmartCompressor, TypeAwareCompressor};
use takewhale_security::auth::{ApiKeyAuth, JwtAuth, User, user::Role};
use takewhale_security::encryption::EncryptionKey;
use takewhale_server::{AppState, create_router};
use takewhale_storage::{LocalBackend, NamespacedBackend, StorageBackend};
use takewhale_versioning::{
    Commit, FileMode, ObjectDatabase, ObjectType, Oid, Signature, Tree, TreeEntry,
};
use tempfile::TempDir;
use tower::util::ServiceExt;

const REPO: &str = "repoA";

struct Fixture {
    _dir: TempDir,
    state: Arc<AppState>,
    takewhale: PathBuf,
}

fn repo_dirs(dir: &TempDir) -> PathBuf {
    let takewhale = dir.path().join(REPO).join(".takewhale");
    std::fs::create_dir_all(takewhale.join("refs/heads")).unwrap();
    takewhale
}

fn no_auth() -> Fixture {
    let dir = TempDir::new().unwrap();
    let takewhale = repo_dirs(&dir);
    let state = Arc::new(AppState::new(dir.path().to_path_buf()));
    Fixture {
        _dir: dir,
        state,
        takewhale,
    }
}

/// The store the server reads: below the project's namespace, not the root.
async fn odb(takewhale: &std::path::Path) -> (Arc<dyn StorageBackend>, ObjectDatabase) {
    let root: Arc<dyn StorageBackend> = Arc::new(LocalBackend::new(takewhale).await.unwrap());
    let storage: Arc<dyn StorageBackend> = Arc::new(NamespacedBackend::new(root, REPO).unwrap());
    (Arc::clone(&storage), ObjectDatabase::new(storage, 100))
}

/// Let the server open the project's empty store, which writes its layout
/// marker: it refuses a store that holds data without one. Call this before the
/// first object is written.
async fn open_project(state: &Arc<AppState>, token: Option<&str>) {
    let (status, body) = send(state, "GET", "/repoA/info/refs", token, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "fixture: {body}");
}

/// Ask the server to check objects: the ids it finds invalid and evicts.
async fn verify(state: &Arc<AppState>, oids: &[&str], evict: bool) -> (StatusCode, Value) {
    let body = json!({"oids": oids, "evict_invalid": evict});
    send(state, "POST", "/repoA/objects/verify-integrity", None, body).await
}

async fn send(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    token: Option<&str>,
    body: Value,
) -> (StatusCode, Value) {
    let mut request = Request::builder()
        .header("x-takewhale-protocol", "1")
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    let response = create_router(Arc::clone(state))
        .oneshot(request.body(Body::from(body.to_string())).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let text = || Value::String(String::from_utf8_lossy(&bytes).into_owned());
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or_else(|_| text()),
    )
}

/// Push one ref without force and without an old id; true if it was applied.
async fn push_ref(state: &Arc<AppState>, name: &str, oid: Oid) -> bool {
    let body = json!({
        "updates": [{"name": name, "old_oid": null, "new_oid": oid.to_hex(), "delete": false}],
        "force": false,
        "force_with_lease": false,
    });
    let (status, answer) = send(state, "POST", "/repoA/refs/update", None, body).await;
    assert_eq!(status, StatusCode::OK, "{name}");
    answer["success"].as_bool().unwrap()
}

#[tokio::test]
async fn ref_update_stays_below_refs() {
    let f = no_auth();
    // The server writes config.toml itself when it opens a project, so open it
    // first and take what is there then as the content to keep.
    let (status, _) = info_refs(&f.state).await;
    assert_eq!(status, StatusCode::OK);
    let config = f.takewhale.join("config.toml");
    let before = std::fs::read_to_string(&config).unwrap();
    let oid = Oid::hash(b"tip");

    for name in ["config.toml", "refs/../config.toml", "HEAD", "objects/x"] {
        assert!(!push_ref(&f.state, name, oid).await, "{name} was accepted");
    }
    assert_eq!(std::fs::read_to_string(&config).unwrap(), before);
    assert!(!f.takewhale.join("objects/x").exists());

    assert!(push_ref(&f.state, "refs/tag-meta/v1", oid).await);
}

#[tokio::test]
async fn a_broken_branch_file_refuses_the_push() {
    let f = no_auth();
    let branch = f.takewhale.join("refs/heads/main");
    for broken in ["", "not an id\n"] {
        std::fs::write(&branch, broken).unwrap();
        assert!(!push_ref(&f.state, "refs/heads/main", Oid::hash(b"new")).await);
        assert_eq!(std::fs::read_to_string(&branch).unwrap(), broken);

        let (status, body) = info_refs(&f.state).await;
        assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
        assert!(body.to_string().contains("refs/heads/main"), "{body}");
    }
}

#[tokio::test]
async fn a_broken_branch_is_replaced_only_by_delete_or_explicit_force() {
    let f = no_auth();
    let branch = f.takewhale.join("refs/heads/main");
    let tip = Oid::hash(b"new").to_hex();
    // (delete, force, lease) and whether it goes through.
    for (delete, force, lease, applied) in [
        (false, false, false, false),
        (false, false, true, false),
        (true, false, true, false),
        (false, true, false, true),
        (true, false, false, true),
    ] {
        std::fs::write(&branch, "not an id\n").unwrap();
        let new_oid = if delete { "" } else { tip.as_str() };
        let body = json!({
            "updates": [{"name": "refs/heads/main", "old_oid": null,
                         "new_oid": new_oid, "delete": delete}],
            "force": force,
            "force_with_lease": lease,
        });
        let (status, answer) = send(&f.state, "POST", "/repoA/refs/update", None, body).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        assert_eq!(
            answer["success"],
            json!(applied),
            "{delete} {force} {lease}: {answer}"
        );
        if applied {
            assert_eq!(info_refs(&f.state).await.0, StatusCode::OK);
        }
    }
}

#[tokio::test]
async fn an_unreadable_head_refuses_a_delete() {
    let f = no_auth();
    assert!(push_ref(&f.state, "refs/heads/main", Oid::hash(b"tip")).await);
    std::fs::write(f.takewhale.join("HEAD"), "").unwrap();
    // The branches are still listed, so the project can be worked on.
    let (status, listed) = info_refs(&f.state).await;
    assert_eq!(status, StatusCode::OK, "{listed}");
    assert_eq!(listed["refs"][0]["name"], "refs/heads/main", "{listed}");
    let body = json!({
        "updates": [{"name": "refs/heads/main", "old_oid": null, "new_oid": "", "delete": true}],
        "force": false,
        "force_with_lease": false,
    });
    let (_, answer) = send(&f.state, "POST", "/repoA/refs/update", None, body).await;
    assert_eq!(answer["success"], json!(false), "{answer}");
    assert!(f.takewhale.join("refs/heads/main").exists());
}

async fn info_refs(state: &Arc<AppState>) -> (StatusCode, Value) {
    send(state, "GET", "/repoA/info/refs", None, Value::Null).await
}

#[tokio::test]
async fn files_that_are_not_refs_are_left_out_of_the_list() {
    let f = no_auth();
    for name in [
        ".DS_Store",
        "desktop.ini",
        "Thumbs.db",
        "._main",
        "main.1.ThreadId(1).0.mgtmp",
    ] {
        std::fs::write(f.takewhale.join("refs/heads").join(name), b"\0junk").unwrap();
    }
    assert!(push_ref(&f.state, "refs/heads/main", Oid::hash(b"tip")).await);
    let (status, body) = info_refs(&f.state).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let names: Vec<_> = body["refs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["refs/heads/main"]);
}

#[tokio::test]
async fn an_unlistable_refs_folder_is_not_an_empty_project() {
    let f = no_auth();
    std::fs::remove_dir_all(f.takewhale.join("refs")).unwrap();
    std::fs::write(f.takewhale.join("refs"), b"not a folder").unwrap();
    let (status, _) = info_refs(&f.state).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}

// Elsewhere the two spellings are two refs.
#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn the_current_branch_cannot_be_deleted_under_another_case() {
    let f = no_auth();
    std::fs::write(f.takewhale.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    let oid = Oid::hash(b"tip");
    assert!(push_ref(&f.state, "refs/heads/main", oid).await);
    let body = json!({
        "updates": [{"name": "refs/heads/MAIN", "old_oid": null, "new_oid": "", "delete": true}],
        "force": false,
        "force_with_lease": false,
    });
    let (status, answer) = send(&f.state, "POST", "/repoA/refs/update", None, body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["success"], json!(false), "{answer}");
    assert!(f.takewhale.join("refs/heads/main").exists());
}

fn sealed(content: &[u8]) -> Vec<u8> {
    let key = EncryptionKey::from_bytes(vec![7; 32]).unwrap();
    SmartCompressor::new()
        .with_key(key)
        .seal_bytes(content.to_vec())
        .unwrap()
}

#[tokio::test]
async fn sealed_objects_without_a_server_key_are_never_evicted() {
    for escrowed in [true, false] {
        let f = no_auth();
        open_project(&f.state, None).await;
        let (storage, _) = odb(&f.takewhale).await;
        let oid = Oid::hash(b"secret");
        storage
            .put(&oid.to_hex(), &sealed(b"secret"))
            .await
            .unwrap();
        // Checked before the key file exists, so that a set-up fault cannot
        // pass for the refusal below.
        let (status, answer) = verify(&f.state, &[&oid.to_hex()], false).await;
        assert_eq!(status, StatusCode::OK, "fixture: {answer}");
        assert_eq!(answer["invalid"], json!([oid.to_hex()]), "fixture");
        if escrowed {
            std::fs::write(f.takewhale.join("key.json"), b"{}").unwrap();
        }

        let (status, answer) = verify(&f.state, &[&oid.to_hex()], true).await;
        if escrowed {
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR, "{answer}");
        } else {
            assert_eq!(status, StatusCode::OK);
            assert_eq!(answer["invalid"], json!([oid.to_hex()]));
            assert_eq!(answer["evicted"], json!([]));
        }
        assert!(storage.exists(&oid.to_hex()).await.unwrap(), "{escrowed}");
    }
}

#[tokio::test]
async fn an_object_that_fails_to_read_for_another_reason_is_kept() {
    let f = no_auth();
    open_project(&f.state, None).await;
    let (storage, db) = odb(&f.takewhale).await;
    let oid = db.write(ObjectType::Blob, b"a good object").await.unwrap();
    let hex = oid.to_hex();
    let (status, answer) = verify(&f.state, &[&hex], false).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["invalid"], json!([]), "fixture: {answer}");

    // A difference whose base is missing: the read fails, though the loose
    // copy is good. A new state, so nothing is served from the cache.
    let meta = format!("base:{}", Oid::hash(b"missing").to_hex());
    storage
        .put(&format!("deltas/{hex}.meta"), meta.as_bytes())
        .await
        .unwrap();
    storage
        .put(&format!("deltas/{hex}"), b"delta")
        .await
        .unwrap();
    let state = Arc::new(AppState::new(f._dir.path().to_path_buf()));
    let (_, answer) = verify(&state, &[&hex], true).await;
    assert_eq!(answer["invalid"], json!([hex]));
    assert_eq!(answer["evicted"], json!([]));
    assert!(storage.exists(&hex).await.unwrap());
}

#[tokio::test]
async fn an_unreadable_lock_line_is_not_read_as_no_locks() {
    let f = no_auth();
    std::fs::write(f.takewhale.join("locks.jsonl"), "{\"v\":1}\nnot a lock\n").unwrap();
    let (status, _) = send(&f.state, "GET", "/repoA/locks", None, Value::Null).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
}

#[tokio::test]
async fn eviction_needs_write_access_and_compares_parsed_ids() {
    let dir = TempDir::new().unwrap();
    let takewhale = repo_dirs(&dir);
    let secret = "test-secret-key-for-data-safety";
    let state = Arc::new(AppState::new_with_auth(
        dir.path().to_path_buf(),
        secret,
        Arc::new(ApiKeyAuth::new()),
    ));
    let jwt = JwtAuth::new(secret);
    let mut tokens = Vec::new();
    for (id, role, rights) in [
        ("reader", Role::Read, &["repo:read"][..]),
        ("writer", Role::Write, &["repo:read", "repo:write"][..]),
    ] {
        let user = User::new(
            id.to_string(),
            id.to_string(),
            format!("{id}@example.com"),
            role,
        );
        state
            .auth_service()
            .unwrap()
            .credentials_store
            .register_user(user, "render farm quiet hum")
            .await
            .unwrap();
        let rights = rights.iter().map(|r| r.to_string()).collect();
        tokens.push(jwt.generate_token(id, rights).unwrap());
    }
    let (reader, writer) = (tokens[0].as_str(), tokens[1].as_str());

    open_project(&state, Some(reader)).await;
    let (_, db) = odb(&takewhale).await;
    let oid = db.write(ObjectType::Blob, b"a good object").await.unwrap();
    // Read back through the server first, so a wrong fixture fails here.
    let lower = json!({"oids": [oid.to_hex()], "evict_invalid": false});
    let uri = "/repoA/objects/verify-integrity";
    let (status, answer) = send(&state, "POST", uri, Some(reader), lower).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["invalid"], json!([]), "fixture: {answer}");
    let upper = oid.to_hex().to_uppercase();
    let evict = json!({"oids": [upper], "evict_invalid": true});

    let (status, _) = send(&state, "POST", uri, Some(reader), evict.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    let chunk_body = json!({"chunk_ids": [], "evict_invalid": true});
    let (status, _) = send(
        &state,
        "POST",
        "/repoA/chunks/verify-integrity",
        Some(reader),
        chunk_body,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    // Without eviction, reading is enough.
    let look = json!({"oids": [upper], "evict_invalid": false});
    let (status, _) = send(&state, "POST", uri, Some(reader), look).await;
    assert_eq!(status, StatusCode::OK);

    let (status, answer) = send(&state, "POST", uri, Some(writer), evict).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(answer["invalid"], json!([]));
    assert_eq!(answer["evicted"], json!([]));
    let (_, db) = odb(&takewhale).await;
    assert_eq!(db.read(&oid).await.unwrap(), b"a good object");
}

#[tokio::test]
async fn a_clone_lists_ten_thousand_large_files() {
    let dir = TempDir::new().unwrap();
    let takewhale = repo_dirs(&dir);
    let state = Arc::new(AppState::new(dir.path().to_path_buf()));
    open_project(&state, None).await;
    let (storage, db) = odb(&takewhale).await;

    // The walk only asks whether a manifest exists, so an empty one is enough
    // to make a file "large" without writing 10,000 large files.
    let oid_of = |i: u32| Oid::hash(&i.to_le_bytes());
    for start in (0..10_000u32).step_by(64) {
        let mut writes = tokio::task::JoinSet::new();
        for i in start..(start + 64).min(10_000) {
            let (storage, key) = (Arc::clone(&storage), oid_of(i).to_hex());
            writes.spawn(async move { storage.put(&format!("manifests/{key}"), b"-").await });
        }
        while let Some(done) = writes.join_next().await {
            done.unwrap().unwrap();
        }
    }
    let mut tree = Tree::new();
    for i in 0..10_000u32 {
        tree.add_entry(TreeEntry::new(
            format!("f{i:05}.bin"),
            FileMode::Regular,
            oid_of(i),
        ));
    }
    let tree_oid = tree.write(&db).await.unwrap();
    let author = Signature::now("Tester".to_string(), "t@test.io".to_string());
    let commit = Commit::new(tree_oid, author.clone(), author, "many".to_string());
    let tip = commit.write(&db).await.unwrap();

    // Read back through the server first, so a wrong fixture fails here.
    let stored = [tip.to_hex(), tree_oid.to_hex()];
    let (_, answer) = verify(&state, &[&stored[0], &stored[1]], false).await;
    assert_eq!(answer["invalid"], json!([]), "fixture: {answer}");
    let first = Oid::hash(&0u32.to_le_bytes()).to_hex();
    let uri = format!("/{REPO}/manifests/{first}");
    let (status, _) = send(&state, "GET", &uri, None, Value::Null).await;
    assert_eq!(status, StatusCode::OK, "fixture: manifest not found");
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/{REPO}", listener.local_addr().unwrap());
    let app = create_router(state);
    let server = tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    takewhale_protocol::ensure_crypto_provider();
    let client_dir = TempDir::new().unwrap();
    let (_, client_db) = odb(client_dir.path()).await;
    let large = takewhale_protocol::ProtocolClient::new(url)
        .download_pack_streaming(&client_db, vec![tip.to_hex()], vec![])
        .await
        .unwrap();
    server.abort();

    assert_eq!(large.len(), 10_000);
    assert!(client_db.exists(&tree_oid).await.unwrap());
}

/// A server with a master key whose project holds the repository key `[9; 32]`.
fn keyed() -> Fixture {
    let dir = TempDir::new().unwrap();
    let takewhale = repo_dirs(&dir);
    let master = || EncryptionKey::from_bytes(vec![1; 32]).unwrap();
    takewhale_server::encryption::store_repo_key(&dir.path().join(REPO), &master(), &[9; 32])
        .unwrap();
    let state =
        Arc::new(AppState::new(dir.path().to_path_buf()).with_encryption_master(Some(master())));
    Fixture {
        _dir: dir,
        state,
        takewhale,
    }
}

/// `sealed` uses `[7; 32]`, not the key this server holds: nothing shows the
/// objects are damaged, so they are reported and kept.
#[tokio::test]
async fn good_objects_under_another_key_are_never_evicted() {
    let f = keyed();
    open_project(&f.state, None).await;
    let (storage, _) = odb(&f.takewhale).await;
    let oids: Vec<String> = [&b"one"[..], &b"two"[..]]
        .iter()
        .map(|c| Oid::hash(c).to_hex())
        .collect();
    storage.put(&oids[0], &sealed(b"one")).await.unwrap();
    storage.put(&oids[1], &sealed(b"two")).await.unwrap();

    let (status, answer) = verify(&f.state, &[&oids[0], &oids[1]], true).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["invalid"].as_array().unwrap().len(), 2, "{answer}");
    assert_eq!(answer["evicted"], json!([]));
    for oid in &oids {
        assert!(storage.exists(oid).await.unwrap());
    }
}

async fn offer_key(state: &Arc<AppState>, byte: u8) -> StatusCode {
    let body = json!({"key": format!("{byte:02x}").repeat(32)});
    send(state, "PUT", "/repoA/encryption-key", None, body)
        .await
        .0
}

/// A server with a master key and no key file for the project, as after the
/// file was lost.
fn key_file_lost() -> Fixture {
    let f = keyed();
    std::fs::remove_file(f.takewhale.join("key.json")).unwrap();
    f
}

#[tokio::test]
async fn a_plain_object_without_a_branch_refuses_a_key() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    let (_, db) = odb(&f.takewhale).await;
    db.write(ObjectType::Blob, b"plain").await.unwrap();

    assert_eq!(offer_key(&f.state, 9).await, StatusCode::CONFLICT);
    assert!(!f.takewhale.join("key.json").exists(), "nothing changes");
}

#[tokio::test]
async fn without_a_branch_a_loose_sealed_object_decides() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    let (storage, _) = odb(&f.takewhale).await;
    storage
        .put(&Oid::hash(b"one").to_hex(), &sealed(b"one"))
        .await
        .unwrap();

    assert_eq!(offer_key(&f.state, 9).await, StatusCode::CONFLICT);
    assert_eq!(offer_key(&f.state, 7).await, StatusCode::NO_CONTENT);
}

async fn point_branch(takewhale: &std::path::Path, oid: Oid) {
    takewhale_versioning::RefDatabase::new(takewhale)
        .write(&takewhale_versioning::Ref::new_direct(
            "refs/heads/main".to_string(),
            oid,
        ))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_lost_key_file_accepts_only_the_key_that_opens_the_tips() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    let (storage, _) = odb(&f.takewhale).await;
    let tip = Oid::hash(b"tip");
    point_branch(&f.takewhale, tip).await;
    storage.put(&tip.to_hex(), &sealed(b"tip")).await.unwrap();
    assert_eq!(offer_key(&f.state, 9).await, StatusCode::CONFLICT);
    assert_eq!(offer_key(&f.state, 7).await, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_damaged_loose_object_does_not_refuse_the_right_key() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    let (storage, _) = odb(&f.takewhale).await;
    let mut ids = [Oid::hash(b"one").to_hex(), Oid::hash(b"two").to_hex()];
    ids.sort();
    // The damaged one is listed first.
    let mut damaged = sealed(b"one");
    *damaged.last_mut().unwrap() ^= 1;
    storage.put(&ids[0], &damaged).await.unwrap();
    storage.put(&ids[1], &sealed(b"two")).await.unwrap();

    assert_eq!(offer_key(&f.state, 9).await, StatusCode::CONFLICT);
    assert_eq!(offer_key(&f.state, 7).await, StatusCode::NO_CONTENT);
}

/// The project's database was opened with its key, which is then lost.
#[tokio::test]
async fn a_lost_key_is_taken_back_without_a_restart() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    assert_eq!(offer_key(&f.state, 7).await, StatusCode::NO_CONTENT);
    let (storage, _) = odb(&f.takewhale).await;
    let oid = Oid::hash(b"one").to_hex();
    storage.put(&oid, &sealed(b"one")).await.unwrap();
    // Opens the project's database with the key.
    assert_eq!(verify(&f.state, &[&oid], false).await.0, StatusCode::OK);
    std::fs::remove_file(f.takewhale.join("key.json")).unwrap();

    assert_eq!(offer_key(&f.state, 7).await, StatusCode::NO_CONTENT);
}

/// A project that was given its key over plain data: an old plain tag beside a
/// newer sealed branch.
#[tokio::test]
async fn a_sealed_tip_beside_a_plain_one_takes_its_key_back() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    let (storage, db) = odb(&f.takewhale).await;
    let old = db.write(ObjectType::Blob, b"old plain").await.unwrap();
    takewhale_versioning::RefDatabase::new(&f.takewhale)
        .write(&takewhale_versioning::Ref::new_direct(
            "refs/tags/v1".to_string(),
            old,
        ))
        .await
        .unwrap();
    let new = Oid::hash(b"new");
    storage.put(&new.to_hex(), &sealed(b"new")).await.unwrap();
    point_branch(&f.takewhale, new).await;

    assert_eq!(offer_key(&f.state, 9).await, StatusCode::CONFLICT);
    assert_eq!(offer_key(&f.state, 7).await, StatusCode::NO_CONTENT);
}

/// The same among loose objects, when no tip says anything.
#[tokio::test]
async fn a_sealed_loose_object_beside_a_plain_one_takes_its_key_back() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    let (storage, db) = odb(&f.takewhale).await;
    let plain = db.write(ObjectType::Blob, b"old plain").await.unwrap();
    // An id listed after the plain one, so the plain one is asked first.
    let (later, content) = (0u32..)
        .map(|i| i.to_be_bytes())
        .map(|c| (Oid::hash(&c), c))
        .find(|(id, _)| id.to_hex() > plain.to_hex())
        .unwrap();
    storage
        .put(&later.to_hex(), &sealed(&content))
        .await
        .unwrap();

    assert_eq!(offer_key(&f.state, 9).await, StatusCode::CONFLICT);
    assert_eq!(offer_key(&f.state, 7).await, StatusCode::NO_CONTENT);
}

/// The tips decide, which the sealed object beside them shows.
#[tokio::test]
async fn a_plain_tip_refuses_a_key() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    let (storage, db) = odb(&f.takewhale).await;
    let tip = db.write(ObjectType::Blob, b"plain tip").await.unwrap();
    point_branch(&f.takewhale, tip).await;
    storage
        .put(&Oid::hash(b"one").to_hex(), &sealed(b"one"))
        .await
        .unwrap();

    assert_eq!(offer_key(&f.state, 9).await, StatusCode::CONFLICT);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn of_two_first_keys_only_one_is_stored() {
    // Repeated: without the lock the two only sometimes overlap.
    for _ in 0..20 {
        let f = key_file_lost();
        open_project(&f.state, None).await;

        let (a, b) = tokio::join!(
            tokio::spawn({
                let state = Arc::clone(&f.state);
                async move { offer_key(&state, 9).await }
            }),
            tokio::spawn({
                let state = Arc::clone(&f.state);
                async move { offer_key(&state, 7).await }
            }),
        );
        let mut answers = [a.unwrap(), b.unwrap()];
        answers.sort();
        assert_eq!(answers, [StatusCode::NO_CONTENT, StatusCode::CONFLICT]);
    }
}

/// The database opened before there was a key must not stay in use.
#[tokio::test]
async fn the_first_key_takes_effect_without_a_restart() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    let oid = Oid::hash(b"one").to_hex();
    // Opens the project's database while there is no key.
    assert_eq!(verify(&f.state, &[&oid], false).await.0, StatusCode::OK);

    assert_eq!(offer_key(&f.state, 7).await, StatusCode::NO_CONTENT);
    let (status, answer) = verify(&f.state, &[&oid], false).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
}

/// The delta's base does not open: neither it nor the object's own loose copy
/// is removed.
#[tokio::test]
async fn a_damaged_delta_base_deletes_nothing() {
    let f = keyed();
    open_project(&f.state, None).await;
    let (storage, _) = odb(&f.takewhale).await;
    let key = EncryptionKey::from_bytes(vec![9; 32]).unwrap();
    let compressor = SmartCompressor::new().with_key(key);
    let seal = |c: &[u8]| compressor.seal_bytes(c.to_vec()).unwrap();
    let [object, base] = [&b"object"[..], &b"base"[..]].map(|c| Oid::hash(c).to_hex());
    storage.put(&object, &seal(b"object")).await.unwrap();
    let mut damaged = seal(b"base");
    *damaged.last_mut().unwrap() ^= 0xFF;
    storage.put(&base, &damaged).await.unwrap();
    storage
        .put(
            &format!("deltas/{object}"),
            &compressor
                .compress_typed(
                    &takewhale_versioning::DeltaEncoder::encode(b"base", b"object").to_bytes(),
                    takewhale_compression::ObjectType::Unknown,
                )
                .unwrap(),
        )
        .await
        .unwrap();
    storage
        .put(
            &format!("deltas/{object}.meta"),
            format!("base:{base}:depth:1").as_bytes(),
        )
        .await
        .unwrap();

    let (status, answer) = verify(&f.state, &[&object, &base], true).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["evicted"], json!([]), "{answer}");
    assert!(storage.exists(&object).await.unwrap());
    assert!(storage.exists(&base).await.unwrap());
}

/// One damaged tip must not lock out the key the other tip is sealed with.
#[tokio::test]
async fn a_damaged_tip_beside_a_good_one_accepts_only_the_right_key() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    let (storage, _) = odb(&f.takewhale).await;
    let (good, bad) = (Oid::hash(b"good"), Oid::hash(b"bad"));
    storage.put(&good.to_hex(), &sealed(b"good")).await.unwrap();
    let mut damaged = sealed(b"bad");
    *damaged.last_mut().unwrap() ^= 0xFF;
    storage.put(&bad.to_hex(), &damaged).await.unwrap();
    point_branch(&f.takewhale, good).await;
    std::fs::write(
        f.takewhale.join("refs/heads/other"),
        std::fs::read(f.takewhale.join("refs/heads/main")).unwrap(),
    )
    .unwrap();
    point_branch(&f.takewhale, bad).await;

    assert_eq!(offer_key(&f.state, 9).await, StatusCode::CONFLICT);
    assert_eq!(offer_key(&f.state, 7).await, StatusCode::NO_CONTENT);
}

/// A tip that is missing, plain or damaged says nothing about a key.
#[tokio::test]
async fn a_tip_that_says_nothing_does_not_refuse_a_key() {
    let f = key_file_lost();
    open_project(&f.state, None).await;
    let (storage, _) = odb(&f.takewhale).await;
    let tip = Oid::hash(b"tip");
    point_branch(&f.takewhale, tip).await;
    storage.put(&tip.to_hex(), b"not an object").await.unwrap();

    assert_eq!(offer_key(&f.state, 9).await, StatusCode::NO_CONTENT);
}

/// A chunk in a one-entry pack does not open. It stays listed until the upload
/// of the same chunk has put a copy that verifies in its place.
#[tokio::test]
async fn uploading_a_chunk_again_replaces_its_damaged_pack_entry() {
    let f = keyed();
    open_project(&f.state, None).await;
    let (storage, _) = odb(&f.takewhale).await;
    let content = b"the only chunk of its pack";
    let chunk = Oid::hash(content).to_hex();
    let compressor =
        SmartCompressor::new().with_key(EncryptionKey::from_bytes(vec![9; 32]).unwrap());
    let good = compressor
        .compress_typed(content, takewhale_compression::ObjectType::Unknown)
        .unwrap();
    let mut pack = vec![0u8; 5];
    pack.extend_from_slice(&good);
    *pack.last_mut().unwrap() ^= 0xFF;
    storage.put("packs/ab12", &pack).await.unwrap();
    let manifest = f.takewhale.join("packs/ab/ab12.jsonl");
    std::fs::create_dir_all(manifest.parent().unwrap()).unwrap();
    let line = json!({"chunk_oid": chunk, "pack_oid": "ab12", "offset": 0, "length": pack.len()});
    std::fs::write(&manifest, format!("{line}\n")).unwrap();

    let body = json!({"chunk_ids": [chunk], "evict_invalid": true});
    let uri = "/repoA/chunks/verify-integrity";
    let (status, answer) = send(&f.state, "POST", uri, None, body).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["invalid"], json!([chunk]), "{answer}");
    assert_eq!(answer["evicted"], json!([]), "{answer}");

    let request = Request::builder()
        .header("x-takewhale-protocol", "1")
        .method("PUT")
        .uri(format!("/repoA/chunks/{chunk}"))
        .body(Body::from(good))
        .unwrap();
    let response = create_router(Arc::clone(&f.state))
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(std::fs::read_to_string(&manifest).unwrap(), "");
}

/// An object a server without a key holds only as a sealed delta: uploading it
/// again must not leave an unsealed copy beside it.
#[tokio::test]
async fn a_sealed_delta_is_not_stored_unsealed_without_a_key() {
    let f = no_auth();
    open_project(&f.state, None).await;
    let (storage, _) = odb(&f.takewhale).await;
    let content = b"held as a delta".to_vec();
    let oid = Oid::hash(&content);
    let hex = oid.to_hex();
    let delta = format!("deltas/{hex}");
    storage.put(&delta, &sealed(b"delta")).await.unwrap();
    let meta = format!("base:{}:depth:1", Oid::hash(b"base").to_hex());
    storage
        .put(&format!("{delta}.meta"), meta.as_bytes())
        .await
        .unwrap();
    let (status, answer) = verify(&f.state, &[&hex], true).await;
    assert_eq!(status, StatusCode::OK, "{answer}");
    assert_eq!(answer["invalid"], json!([hex]), "{answer}");

    let mut pack = takewhale_versioning::PackWriter::new();
    pack.add_object(oid, ObjectType::Blob, &content);
    let request = Request::builder()
        .header("x-takewhale-protocol", "1")
        .method("POST")
        .uri("/repoA/objects/pack")
        .body(Body::from(pack.finalize()))
        .unwrap();
    let response = create_router(Arc::clone(&f.state))
        .oneshot(request)
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert!(!storage.exists(&hex).await.unwrap(), "stored unsealed");
    assert!(storage.exists(&format!("{delta}.meta")).await.unwrap());
}
