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
        let body = crate::overload::guard_stream(
            axum::body::Body::from_stream(stream),
            (),
            state.load.idle_limit(),
        );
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
        // read, so every such read takes a turn first. Its memory is counted
        // once the size is known, and the turn goes back to the next read. The
        // turn is kept while waiting for memory, so bytes not yet counted are
        // bounded by the number of turns.
        let busy = || {
            Response::builder()
                .status(StatusCode::SERVICE_UNAVAILABLE)
                .header(header::RETRY_AFTER, "5")
                .body(axum::body::Body::from(
                    "the server is busy sending other large files; try again shortly",
                ))
                .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
        };
        let Some(turn) = whole_read_turn(state.load.whole_reads(), TURN_WAIT).await else {
            return busy();
        };
        let data = odb
            .read(&blob_oid)
            .await
            .map_err(|_| StatusCode::NOT_FOUND)?;
        let size = data.len();
        let Some(share) = state.load.browse_share(size as u64).await else {
            return busy();
        };
        drop(turn);
        let body = guarded_body(Bytes::from(data), share, state.load.idle_limit());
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

/// How long a read waits for a turn before the client is told to retry.
const TURN_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// A turn for a whole-file read, or `None` when none comes free within `wait`.
pub(crate) async fn whole_read_turn(
    turns: &Arc<tokio::sync::Semaphore>,
    wait: std::time::Duration,
) -> Option<tokio::sync::OwnedSemaphorePermit> {
    let got = tokio::time::timeout(wait, Arc::clone(turns).acquire_owned()).await;
    Some(got.ok()?.expect("the whole-read semaphore is never closed"))
}

/// A response body for `data`. `share`, the memory it is counted against, is
/// given back once it has been sent or dropped.
fn guarded_body(
    data: Bytes,
    share: tokio::sync::OwnedSemaphorePermit,
    idle_limit: std::time::Duration,
) -> axum::body::Body {
    crate::overload::guard_stream(axum::body::Body::from(data), share, idle_limit)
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
    use crate::overload::WHOLE_READ_TURNS;
    use std::time::Duration;

    /// A repo `r` whose `main` holds `f.bin`.
    async fn repo_with_file(data: &[u8], chunked: bool) -> (tempfile::TempDir, Arc<AppState>) {
        let tmp = tempfile::tempdir().unwrap();
        let repo_path = tmp.path().join("r");
        tokio::fs::create_dir_all(repo_path.join(".takewhale/refs/heads"))
            .await
            .unwrap();
        let mut state = AppState::new(tmp.path().to_path_buf());
        state.load = Arc::new(crate::overload::LoadLimits::new(
            1,
            128,
            Duration::from_secs(1),
        ));
        let state = Arc::new(state);
        let odb = get_or_init_odb(&state, &repo_path).await.unwrap();
        let blob = if chunked {
            // One loose chunk holding the whole file, and the manifest for it.
            let blob = Oid::hash(data);
            get_or_init_storage(&state, &repo_path)
                .await
                .unwrap()
                .put(
                    &format!("chunks/{}", blob.to_hex()),
                    &takewhale_compression::Compressor::compress(
                        &takewhale_compression::SmartCompressor::new(),
                        data,
                    )
                    .unwrap(),
                )
                .await
                .unwrap();
            let manifest = takewhale_versioning::ChunkManifest {
                chunks: vec![takewhale_versioning::chunking::ChunkRef {
                    id: blob,
                    offset: 0,
                    size: data.len(),
                    chunk_type: takewhale_versioning::chunking::ChunkType::Generic,
                    codec_hint: Default::default(),
                }],
                total_size: data.len() as u64,
                filename: None,
            };
            odb.put_manifest(&blob, &manifest).await.unwrap();
            blob
        } else {
            odb.write(ObjectType::Blob, data).await.unwrap()
        };
        let mut tree = takewhale_versioning::Tree::new();
        tree.add_entry(takewhale_versioning::TreeEntry::new(
            "f.bin".to_string(),
            takewhale_versioning::FileMode::Regular,
            blob,
        ));
        let tree = tree.write(&odb).await.unwrap();
        let who = takewhale_versioning::Signature::now("t".to_string(), "t@e".to_string());
        let commit = takewhale_versioning::Commit::new(tree, who.clone(), who, "m".to_string());
        let commit = commit.write(&odb).await.unwrap();
        RefDatabase::new(repo_path.join(".takewhale"))
            .write(&takewhale_versioning::Ref::new_direct(
                "refs/heads/main".to_string(),
                commit,
            ))
            .await
            .unwrap();
        (tmp, state)
    }

    async fn download(state: &Arc<AppState>) -> axum::response::Response {
        download_file_by_path(
            Path(("r".to_string(), "f.bin".to_string())),
            State(Arc::clone(state)),
            None,
            axum::extract::Query(RefQueryParams {
                ref_name: "main".to_string(),
            }),
        )
        .await
        .unwrap()
    }

    /// A client that stops reading a chunked download is cut off, so it cannot
    /// hold a task and a chunk for good.
    #[tokio::test(start_paused = true)]
    async fn an_unread_chunked_download_ends_in_an_error() {
        let (_tmp, state) = repo_with_file(&vec![3u8; 3 * 1024 * 1024], true).await;
        let resp = download(&state).await;
        assert_eq!(resp.headers()["X-Takewhale-Chunked"], "true");
        tokio::time::sleep(Duration::from_secs(90)).await;
        assert!(
            axum::body::to_bytes(resp.into_body(), usize::MAX)
                .await
                .is_err()
        );
    }

    /// A big file that is still being sent holds no read turn, only memory, so
    /// slow downloads cannot keep small files from being read. A file the
    /// memory budget has no room for is answered busy.
    #[tokio::test]
    async fn an_unsent_big_file_holds_no_read_turn() {
        let big = vec![0u8; MAX_PACK_ENTRY_BYTES as usize + 1];
        let (_tmp, state) = repo_with_file(&big, false).await;
        let budget = state.load.free_browse_mib();
        let unread = download(&state).await;
        assert_eq!(
            state.load.whole_reads().available_permits(),
            WHOLE_READ_TURNS
        );
        assert_eq!(state.load.free_browse_mib(), budget - 65);

        let all = state.load.browse_share(u64::MAX).await;
        assert!(all.is_none(), "part of the budget is taken");
        let _rest = state
            .load
            .browse_share((budget as u64 - 65) << 20)
            .await
            .unwrap();
        let busy = download(&state).await;
        assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            state.load.whole_reads().available_permits(),
            WHOLE_READ_TURNS
        );
        drop(unread);
    }

    /// A download waits a moment for memory that is about to come free.
    #[tokio::test(start_paused = true)]
    async fn a_share_given_back_within_the_wait_serves_the_download() {
        let (_tmp, state) = repo_with_file(b"small", false).await;
        let all = state.load.browse_share(u64::MAX).await.unwrap();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(500)).await;
            drop(all);
        });
        assert_eq!(download(&state).await.status(), StatusCode::OK);
    }

    fn share_of(budget: &Arc<tokio::sync::Semaphore>, mib: u32) -> OwnedShare {
        Arc::clone(budget).try_acquire_many_owned(mib).unwrap()
    }

    type OwnedShare = tokio::sync::OwnedSemaphorePermit;

    /// The body keeps its memory share until it has been sent, and its pieces
    /// do not keep the file alive.
    #[tokio::test]
    async fn a_body_keeps_its_share_until_it_is_sent() {
        let budget = Arc::new(tokio::sync::Semaphore::new(4));
        let body = guarded_body(
            Bytes::from(vec![7u8; 3 * 1024 * 1024 + 5]),
            share_of(&budget, 4),
            Duration::from_secs(60),
        );
        assert_eq!(budget.available_permits(), 0);
        let sent = axum::body::to_bytes(body, usize::MAX).await.unwrap();
        assert_eq!(sent.len(), 3 * 1024 * 1024 + 5);
        assert!(sent.iter().all(|b| *b == 7));
        assert_eq!(budget.available_permits(), 4);

        struct Freed(Arc<std::sync::atomic::AtomicBool>);
        impl AsRef<[u8]> for Freed {
            fn as_ref(&self) -> &[u8] {
                &[5; 100 * 1024]
            }
        }
        impl Drop for Freed {
            fn drop(&mut self) {
                self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }
        let freed = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let data = Bytes::from_owner(Freed(Arc::clone(&freed)));
        let body = guarded_body(data, share_of(&budget, 1), Duration::from_secs(60));
        let mut pieces = body.into_data_stream();
        let _piece = futures::StreamExt::next(&mut pieces)
            .await
            .unwrap()
            .unwrap();
        drop(pieces);
        tokio::task::yield_now().await;
        assert!(freed.load(std::sync::atomic::Ordering::SeqCst));
    }

    /// A client that never reads the body cannot keep the share forever.
    #[tokio::test(start_paused = true)]
    async fn an_unread_body_gives_its_share_back_after_the_limit() {
        let budget = Arc::new(tokio::sync::Semaphore::new(1));
        let unread = guarded_body(
            Bytes::from(vec![1u8; 10]),
            share_of(&budget, 1),
            Duration::from_secs(60),
        );
        tokio::time::sleep(Duration::from_secs(90)).await;
        assert_eq!(budget.available_permits(), 1);
        assert!(axum::body::to_bytes(unread, 64).await.is_err());
    }
}
