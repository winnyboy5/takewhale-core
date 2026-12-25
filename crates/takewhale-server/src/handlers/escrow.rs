// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! DC-7/D4: the two endpoints a client uses to escrow its repository key with
//! the server, and to get it back.
//!
//! # Why this exists
//!
//! On push the client PUTs object bytes straight to the object store over
//! presigned URLs — bytes the server never sees. For an encrypted repository
//! that means the server ends up holding objects it cannot verify, register or
//! ever hand back correctly, which is why `takewhale push` refused outright
//! until this existed.
//!
//! # Authorisation
//!
//! Fetching the key requires `repo:read`, the same grant that lets a caller
//! read the repository at all. That is deliberate and it is the whole security
//! boundary of the feature: the threat model is a compromised **object store**,
//! not a compromised server or a compromised grant. Making key access a
//! separate permission would produce a reader who can pull every object and
//! decrypt none of them, which is not a useful state for anyone.
//!
//! Uploading requires `repo:write`.

use axum::Json;
use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::StatusCode;
use axum::response::IntoResponse;
use futures::stream::StreamExt;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use takewhale_compression::SmartCompressor;
use takewhale_security::auth::AuthUser;
use takewhale_security::encryption::EncryptionKey;
use takewhale_versioning::{ObjectDatabase, Oid, RefDatabase};

use crate::encryption;
use crate::handlers::{check_permission, get_or_init_storage};
use crate::state::AppState;

/// A repository key in transit.
///
/// Hex rather than raw bytes so the payload survives any proxy that decides a
/// body is text, and so a mis-sent body fails to parse instead of being stored
/// as a key nobody can reproduce.
#[derive(Debug, Serialize, Deserialize)]
pub struct RepoKeyPayload {
    /// The 32-byte repository key, hex-encoded.
    pub key: String,
}

/// Resolve the master key, or report that this server does not do escrow.
///
/// A server with encryption switched off answers 404 — the same answer an
/// older server gives for an unknown route. The client cannot tell the two
/// apart, and does not need to: in both cases the honest message is "this
/// remote does not support encrypted repositories".
fn master_or_not_found(
    state: &AppState,
) -> Result<&takewhale_security::encryption::EncryptionKey, StatusCode> {
    state
        .encryption_master
        .as_ref()
        .ok_or(StatusCode::NOT_FOUND)
}

/// Locate a repository on disk, 404 if it is not there.
fn repo_path_or_not_found(state: &AppState, repo: &str) -> Result<std::path::PathBuf, StatusCode> {
    let path = state.repos_dir.join(repo);
    if !path.exists() {
        return Err(StatusCode::NOT_FOUND);
    }
    Ok(path)
}

/// `PUT /:repo/encryption-key` — escrow this repository's key.
///
/// Idempotent on the same key, so a client that cannot tell whether its first
/// attempt landed may safely retry. A *different* key is `409 Conflict` and
/// changes nothing: every object already stored is sealed under the key on
/// disk, nothing records which key an object used, and replacing it would
/// orphan the repository silently and completely.
pub async fn put_encryption_key(
    Path(repo): Path<String>,
    State(state): State<Arc<AppState>>,
    auth_user: Option<Extension<AuthUser>>,
    body: Bytes,
) -> Result<impl IntoResponse, StatusCode> {
    check_permission(
        auth_user.as_deref(),
        "repo:write",
        state.is_auth_enabled(),
        &state.grants,
        &repo,
    )?;

    let master = master_or_not_found(&state)?;
    let repo_path = repo_path_or_not_found(&state, &repo)?;

    let payload: RepoKeyPayload = serde_json::from_slice(&body).map_err(|e| {
        tracing::warn!(repo = %repo, error = %e, "Malformed escrow payload");
        StatusCode::BAD_REQUEST
    })?;
    let key_bytes = hex::decode(payload.key.trim()).map_err(|_| {
        tracing::warn!(repo = %repo, "Escrowed key is not valid hex");
        StatusCode::BAD_REQUEST
    })?;

    // Held over check and store, so two first keys cannot both be accepted.
    let lock = Arc::clone(
        state
            .escrow_locks
            .lock()
            .await
            .entry(repo_path.clone())
            .or_default(),
    );
    let _guard = lock.lock().await;

    // With no key file (lost, or left out of a restore) the project may still
    // hold sealed data. Taking any key then would pass that data off as damaged.
    let first = !encryption::has_escrowed_key(&repo_path);
    if first
        && let Some(why) = key_refusal(&state, &repo_path, &key_bytes)
            .await
            .map_err(|e| {
                tracing::error!(repo = %repo, error = %e, "Could not check the offered key");
                StatusCode::INTERNAL_SERVER_ERROR
            })?
    {
        tracing::warn!(repo = %repo, %why, "Refused a key");
        return Ok((StatusCode::CONFLICT, why).into_response());
    }

    match encryption::store_repo_key(&repo_path, master, &key_bytes) {
        Ok(()) => {
            // A database opened before the first key has none, and would be
            // refused from now on.
            if first {
                state.odb_cache.write().await.remove(&repo_path);
            }
            tracing::info!(repo = %repo, "Repository key escrowed");
            Ok(StatusCode::NO_CONTENT.into_response())
        }
        Err(e) => {
            let msg = e.to_string();
            if msg.contains("already has a different escrowed key") {
                // Not an internal error and not the client's fault in any way
                // it can retry out of: the server is refusing to destroy data.
                tracing::warn!(repo = %repo, "Refused to replace an escrowed key");
                return Err(StatusCode::CONFLICT);
            }
            if msg.contains("must be") {
                return Err(StatusCode::BAD_REQUEST);
            }
            tracing::error!(repo = %repo, error = %msg, "Failed to escrow repository key");
            Err(StatusCode::INTERNAL_SERVER_ERROR)
        }
    }
}

const OTHER_KEY: &str =
    "this project already holds data sealed with another key; the original key is needed";

const PLAIN_DATA: &str =
    "this project already holds unencrypted data; only an empty project can take a key";

/// What one stored object says about an offered key.
#[derive(Clone, Copy, PartialEq)]
enum Told {
    Plain,
    Opens,
    Shut,
    Nothing,
}

/// `stored` is the object's loose copy, if one was read. A packed object has
/// none, and `odb` still reads it.
async fn told(
    stored: Option<Vec<u8>>,
    oid: &Oid,
    odb: &ObjectDatabase,
    compressor: &SmartCompressor,
) -> Told {
    match stored {
        Some(data) if takewhale_compression::is_sealed(&data) => {
            if compressor.open_bytes(&data).is_ok() {
                Told::Opens
            } else {
                Told::Shut
            }
        }
        // Plain only if it reads back under its own id: damage says nothing.
        _ if odb.read(oid).await.is_ok() => Told::Plain,
        _ => Told::Nothing,
    }
}

/// Why `key_bytes` must not become the project's key, or `None` if it may.
///
/// Only a help against a mistake, since nothing is ever deleted for not
/// opening. The branch and tag tips are asked, and up to 8 loose objects if no
/// tip says anything. A sealed one that opens accepts the key, whatever else is
/// plain. With none, plain data refuses it, and so does sealed data.
// ponytail: a plain project holding only chunks (first push interrupted), or
// only packs and no readable ref, is not noticed. Sample chunks and packs too
// if that ever happens.
async fn key_refusal(
    state: &AppState,
    repo_path: &std::path::Path,
    key_bytes: &[u8],
) -> anyhow::Result<Option<String>> {
    // A key of the wrong length is refused by `store_repo_key`.
    let Ok(key) = EncryptionKey::from_bytes(key_bytes.to_vec()) else {
        return Ok(None);
    };
    let compressor = SmartCompressor::new().with_key(key);
    let failed = |status: StatusCode| anyhow::anyhow!("cannot open the storage: {status}");
    let storage = get_or_init_storage(state, repo_path)
        .await
        .map_err(failed)?;
    // There is no key file, so this reads plain objects only. Not the cached
    // database: it may still hold the key that was lost.
    let odb = ObjectDatabase::with_smart_compression(Arc::clone(&storage), 100);
    let refdb = RefDatabase::new(repo_path.join(".takewhale"));
    let mut names = refdb.list("heads").await?;
    names.extend(refdb.list("tags").await?);

    let mut tips = futures::stream::iter(names)
        .map(|name| {
            let (refdb, storage, odb, compressor) = (&refdb, &storage, &odb, &compressor);
            async move {
                let oid = refdb.read_if_exists(&name).await.ok()??.oid?;
                let stored = storage.get(&oid.to_hex()).await.ok();
                Some(told(stored, &oid, odb, compressor).await)
            }
        })
        .buffer_unordered(16);
    let (mut opens, mut plain, mut shut) = (false, false, false);
    while let Some(tip) = tips.next().await {
        match tip {
            Some(Told::Plain) => plain = true,
            Some(Told::Opens) => opens = true,
            Some(Told::Shut) => shut = true,
            Some(Told::Nothing) | None => {}
        }
    }

    if !opens && !plain && !shut {
        // Failing to list or read is an error, never "empty".
        let keys = storage.list_objects("").await?;
        let loose = keys
            .iter()
            .filter_map(|k| Oid::from_hex(k).ok().map(|oid| (k, oid)));
        // Several, so one damaged object does not turn the right key away.
        for (name, oid) in loose.take(8) {
            let stored = storage.get(name).await?;
            match told(Some(stored), &oid, &odb, &compressor).await {
                Told::Plain => plain = true,
                Told::Opens => {
                    opens = true;
                    break;
                }
                Told::Shut => shut = true,
                Told::Nothing => {}
            }
        }
    }
    let why = if opens {
        None
    } else if plain {
        Some(PLAIN_DATA)
    } else {
        shut.then_some(OTHER_KEY)
    };
    Ok(why.map(str::to_string))
}

/// `GET /:repo/encryption-key` — fetch this repository's escrowed key.
///
/// Requires `repo:read`. 404 when the repository is not encrypted, which is
/// also what an unencrypted repository looks like from the client's side —
/// there is nothing to hand back and nothing to say.
pub async fn get_encryption_key(
    Path(repo): Path<String>,
    State(state): State<Arc<AppState>>,
    auth_user: Option<Extension<AuthUser>>,
) -> Result<impl IntoResponse, StatusCode> {
    check_permission(
        auth_user.as_deref(),
        "repo:read",
        state.is_auth_enabled(),
        &state.grants,
        &repo,
    )?;

    let master = master_or_not_found(&state)?;
    let repo_path = repo_path_or_not_found(&state, &repo)?;

    let key = encryption::load_repo_key_bytes(&repo_path, master)
        .map_err(|e| {
            tracing::error!(repo = %repo, error = %e, "Failed to unwrap escrowed key");
            StatusCode::INTERNAL_SERVER_ERROR
        })?
        .ok_or(StatusCode::NOT_FOUND)?;

    tracing::info!(repo = %repo, "Repository key released to an authorised client");
    Ok(Json(RepoKeyPayload {
        key: hex::encode(&*key),
    }))
}
