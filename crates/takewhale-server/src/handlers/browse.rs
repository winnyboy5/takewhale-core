// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

use super::*;

// ============================================================================
// Raw File Serving Endpoints — HTTP "Download Raw" equivalent
// ============================================================================

/// Query parameters shared by file and tree endpoints
#[derive(serde::Deserialize)]
pub struct RefQueryParams {
    #[serde(rename = "ref", default = "default_ref_head")]
    ref_name: String,
}

/// JSON shape for a single entry in a tree listing response
#[derive(serde::Serialize)]
pub struct TreeEntryResponse {
    pub(super) name: String,
    pub(super) mode: String,
    pub(super) oid: String,
    #[serde(rename = "type")]
    pub(super) entry_type: String,
    /// Blob size in bytes; `None` for directories or an unreadable blob.
    pub(super) size: Option<u64>,
}

/// JSON response body for `GET /{repo}/tree[/{path}]`
#[derive(serde::Serialize)]
pub struct TreeListResponse {
    #[serde(rename = "ref")]
    pub(super) ref_name: String,
    pub(super) commit: String,
    pub(super) path: String,
    pub(super) entries: Vec<TreeEntryResponse>,
}

/// GET /{repo}/files/{*path}?ref=HEAD
///
/// Download a file from committed state. Streams chunked blobs via O(64KB) duplex
/// channel — memory usage is independent of file size.
pub async fn download_file_by_path(
    Path((repo, file_path)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    auth_user: Option<Extension<AuthUser>>,
    axum::extract::Query(params): axum::extract::Query<RefQueryParams>,
) -> Result<axum::response::Response<axum::body::Body>, StatusCode> {
    tracing::info!("GET /{}/files/{} ref={}", repo, file_path, params.ref_name);

    crate::security::validate_repo_name(&repo).map_err(|_| StatusCode::BAD_REQUEST)?;
    validate_file_path(&file_path)?;
    check_permission(
        auth_user.as_deref(),
        "repo:read",
        state.is_auth_enabled(),
        &state.grants,
        &repo,
    )?;

    let repo_path = state.repos_dir.join(&repo);
    if !repo_path.exists() {
        return Err(StatusCode::NOT_FOUND);
    }

    let odb = Arc::new(get_or_init_odb(&state, &repo_path).await?);
    let refdb = RefDatabase::new(repo_path.join(".takewhale"));

    let blob_oid = resolve_path_to_blob(&odb, &refdb, &params.ref_name, &file_path).await?;
    let filename = file_path
        .split('/')
        .next_back()
        .unwrap_or("file")
        .to_string();

    let manifest_opt = odb
        .get_chunk_manifest(&blob_oid)
        .await
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?;

    use axum::http::header;
    use axum::response::Response;

    if let Some(manifest) = manifest_opt {
        // The whole-file check below runs on the last chunk, so a zero-chunk
        // manifest would skip it; it can only be the empty blob.
        if manifest.chunks.is_empty() && blob_oid != Oid::hash(b"") {
            tracing::error!(oid = %blob_oid, "Zero-chunk manifest for a non-empty blob");
            return Err(StatusCode::INTERNAL_SERVER_ERROR);
        }
        // Chunked blob: stream via duplex channel — O(64KB) memory regardless of file size.
        let total_size = manifest.total_size;
        // #115: a default push leaves a large file's chunks only in cloud
        // packs, known through `pack_index`. The ODB asks this source only when
        // a chunk (or its delta chain's base) is neither loose nor in a local
        // pack, and checks its bytes like any other. Browse is read-only, so a
        // corrupt entry fails the download and nothing is evicted.
        {
            let idx = state.pack_index.read().await;
            if !idx.contains_key(&repo) {
                drop(idx);
                load_jsonl_index(&state, &repo, &repo_path).await?;
            }
        }
        let source = crate::handlers::packed_read::CloudPackChunkSource::new(
            Arc::clone(&state),
            repo.clone(),
            get_or_init_storage(&state, &repo_path).await?,
            Arc::new(crate::handlers::repo_compressor(&state, &repo_path)?),
        )
        .read_first();
        let (writer, reader) = duplex(64 * 1024);
        let odb_clone = Arc::clone(&odb);

        tokio::spawn(async move {
            use tokio::io::AsyncWriteExt;
            let mut w = writer;
            // Whole-file check: per-chunk hashes cannot see a reordered or
            // omitted manifest entry. The last chunk is withheld until the
            // hash matches, so a bad file ends short of Content-Length and the
            // client sees a failed download instead of a clean one.
            let mut hasher = takewhale_versioning::hash::Hasher::new();
            let last = manifest.chunks.len().saturating_sub(1);
            for (idx, chunk_ref) in manifest.chunks.iter().enumerate() {
                match odb_clone
                    .get_chunk_with_source(&chunk_ref.id, Some(&source))
                    .await
                {
                    Ok(data) => {
                        hasher.update(&data);
                        if idx == last
                            && Oid::from_bytes(std::mem::take(&mut hasher).finalize()) != blob_oid
                        {
                            tracing::error!(
                                oid = %blob_oid,
                                "Chunked file failed whole-object verification; aborting download"
                            );
                            return;
                        }
                        if w.write_all(&data).await.is_err() {
                            tracing::warn!("Client disconnected during chunked file download");
                            return;
                        }
                    }
                    Err(e) => {
                        tracing::error!(
                            error = %e,
                            chunk_id = %chunk_ref.id,
                            "Failed to read chunk during file download"
                        );
                        return;
                    }
                }
            }
            // Dropping writer closes the duplex channel, signalling EOF to reader.
        });

        let stream = ReaderStream::new(reader);
        let body = axum::body::Body::from_stream(stream);
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .header(header::CONTENT_LENGTH, total_size)
            .header(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{}\"", filename),
            )
            .header("X-Takewhale-OID", blob_oid.to_hex())
            .header("X-Takewhale-Chunked", "true")
            .body(body)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
    } else {
        // Non-chunked blob: read whole (#184). Its size is only known once
        // read, so every such read takes a turn first. A small one gives it
        // back at once; a big one keeps it until its body has been sent.
        let Some(turn) = whole_read_turn(&WHOLE_READS, TURN_WAIT).await else {
            return Response::builder()
                .status(StatusCode::SERVICE_UNAVAILABLE)
                .header(header::RETRY_AFTER, "5")
                .body(axum::body::Body::from(
                    "the server is busy sending other large files; try again shortly",
                ))
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR);
        };
        let data = odb
            .read(&blob_oid)
            .await
            .map_err(|_| StatusCode::NOT_FOUND)?;
        let size = data.len();
        let keep = (size as u64 > u64::from(MAX_PACK_ENTRY_BYTES)).then_some(turn);
        let body = guarded_body(Bytes::from(data), keep, SEND_LIMIT);
        Response::builder()
            .status(StatusCode::OK)
            .header(header::CONTENT_TYPE, "application/octet-stream")
            .header(header::CONTENT_LENGTH, size)
            .header(
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{}\"", filename),
            )
            .header("X-Takewhale-OID", blob_oid.to_hex())
            .header("X-Takewhale-Chunked", "false")
            .body(body)
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
    }
}

/// #184: how many whole-file reads may run at once. Each holds its file in
/// memory, so this bounds their total.
const WHOLE_READ_TURNS: usize = 8;
/// How long a read waits for a turn before the client is told to retry.
const TURN_WAIT: std::time::Duration = std::time::Duration::from_secs(30);
/// How long a big file's body may keep its turn, so a client that stops
/// reading cannot hold one forever.
const SEND_LIMIT: std::time::Duration = std::time::Duration::from_secs(600);

static WHOLE_READS: std::sync::LazyLock<Arc<tokio::sync::Semaphore>> =
    std::sync::LazyLock::new(|| Arc::new(tokio::sync::Semaphore::new(WHOLE_READ_TURNS)));

/// A turn for a whole-file read, or `None` when none comes free within `wait`.
pub(crate) async fn whole_read_turn(
    turns: &Arc<tokio::sync::Semaphore>,
    wait: std::time::Duration,
) -> Option<tokio::sync::OwnedSemaphorePermit> {
    let got = tokio::time::timeout(wait, Arc::clone(turns).acquire_owned()).await;
    Some(got.ok()?.expect("the whole-read semaphore is never closed"))
}

/// Gives the turn back when the body is dropped (sent or abandoned).
struct TurnGuard(Arc<std::sync::Mutex<Option<tokio::sync::OwnedSemaphorePermit>>>);

impl Drop for TurnGuard {
    fn drop(&mut self) {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).take();
    }
}

/// A response body that hands out `data` in 1 MiB slices without copying.
/// The slices share one buffer, which is freed when the body is done with.
/// `turn` is given back then, or after `limit` if the client stops reading.
fn guarded_body(
    data: Bytes,
    turn: Option<tokio::sync::OwnedSemaphorePermit>,
    limit: std::time::Duration,
) -> axum::body::Body {
    let Some(turn) = turn else {
        return axum::body::Body::from(data);
    };
    let held = Arc::new(std::sync::Mutex::new(Some(turn)));
    let timer = Arc::downgrade(&held);
    tokio::spawn(async move {
        tokio::time::sleep(limit).await;
        if let Some(held) = timer.upgrade() {
            held.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
    });
    const SLICE: usize = 1024 * 1024;
    let state = (data, TurnGuard(held));
    let stream = futures::stream::unfold(state, |(mut rest, guard)| async move {
        if rest.is_empty() {
            return None;
        }
        let piece = rest.split_to(rest.len().min(SLICE));
        Some((Ok::<_, std::convert::Infallible>(piece), (rest, guard)))
    });
    axum::body::Body::from_stream(stream)
}

/// GET /{repo}/tree/{*path}?ref=HEAD — List directory contents at path
pub async fn list_tree(
    Path((repo, dir_path)): Path<(String, String)>,
    State(state): State<Arc<AppState>>,
    auth_user: Option<Extension<AuthUser>>,
    axum::extract::Query(params): axum::extract::Query<RefQueryParams>,
) -> Result<Json<TreeListResponse>, StatusCode> {
    tracing::info!("GET /{}/tree/{} ref={}", repo, dir_path, params.ref_name);
    list_tree_impl(repo, dir_path, state, auth_user, params.ref_name).await
}

/// GET /{repo}/tree?ref=HEAD — List root tree contents
pub async fn list_tree_root(
    Path(repo): Path<String>,
    State(state): State<Arc<AppState>>,
    auth_user: Option<Extension<AuthUser>>,
    axum::extract::Query(params): axum::extract::Query<RefQueryParams>,
) -> Result<Json<TreeListResponse>, StatusCode> {
    tracing::info!("GET /{}/tree ref={}", repo, params.ref_name);
    list_tree_impl(repo, String::new(), state, auth_user, params.ref_name).await
}

#[cfg(test)]
mod whole_read_tests {
    use super::*;
    use std::time::Duration;

    const MS: Duration = Duration::from_millis(100);

    /// #184: whole-file reads take turns; a big file keeps its turn until its
    /// body has been sent, then gives it back.
    #[tokio::test]
    async fn a_big_file_keeps_its_turn_until_its_body_is_sent() {
        let turns = Arc::new(tokio::sync::Semaphore::new(2));
        let first = whole_read_turn(&turns, MS).await.expect("first turn");
        let _second = whole_read_turn(&turns, MS).await.expect("second turn");
        assert!(
            whole_read_turn(&turns, MS).await.is_none(),
            "a third read must wait"
        );
        let body = guarded_body(
            Bytes::from(vec![7u8; 3 * 1024 * 1024 + 5]),
            Some(first),
            Duration::from_secs(60),
        );
        assert!(
            whole_read_turn(&turns, MS).await.is_none(),
            "the turn stays taken while the body is unsent"
        );
        let sent = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        assert_eq!(sent.len(), 3 * 1024 * 1024 + 5);
        assert!(sent.iter().all(|b| *b == 7));
        assert!(
            whole_read_turn(&turns, MS).await.is_some(),
            "sending the body gives its turn back"
        );
    }

    /// #184: a client that never reads the body cannot keep the turn forever.
    #[tokio::test]
    async fn an_unread_body_gives_its_turn_back_after_the_limit() {
        let turns = Arc::new(tokio::sync::Semaphore::new(1));
        let only = whole_read_turn(&turns, MS).await.expect("turn");
        let _unread = guarded_body(Bytes::from(vec![1u8; 10]), Some(only), MS);
        assert!(
            whole_read_turn(&turns, Duration::from_secs(2))
                .await
                .is_some(),
            "the turn must come back after the send limit"
        );
    }
}
