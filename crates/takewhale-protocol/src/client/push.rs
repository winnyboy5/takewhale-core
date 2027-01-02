// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

use super::*;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use tempfile::TempDir;

/// Did a presigned PUT of a content-addressed object land? Success, or 412
/// (the signed `if-none-match: *` found it already stored). Azure says the
/// same as 409 + `x-ms-error-code: BlobAlreadyExists`; a bare 409 (S3
/// ConditionalRequestConflict) is retryable and must stay an error.
pub(crate) fn put_landed(
    status: reqwest::StatusCode,
    headers: &reqwest::header::HeaderMap,
) -> bool {
    status.is_success()
        || status == reqwest::StatusCode::PRECONDITION_FAILED
        || (status == reqwest::StatusCode::CONFLICT
            && headers
                .get("x-ms-error-code")
                .is_some_and(|v| v.as_bytes() == b"BlobAlreadyExists"))
}

/// Shared status handling for both `upload_pack` and `upload_pack_file`.
async fn handle_pack_upload_response(response: reqwest::Response) -> Result<()> {
    if !response.status().is_success() {
        // 401/403 get their wording from the CLI error mapper.
        return Err(crate::http_error::fail("POST", "/objects/pack", response).await);
    }

    Ok(())
}

/// Object content per metadata pack. Below the server's 2 GiB request cap.
const METADATA_PACK_BYTES: u64 = 1 << 30;

/// A metadata pack being written to a temp file instead of an in-RAM
/// `Vec<u8>`. Keeping the `TempDir` here is what keeps the file alive through
/// `upload_pack_file`'s retries.
struct OpenPack {
    temp_dir: TempDir,
    writer: StreamingPackWriter<tokio::fs::File>,
    /// Object count in the header; fewer are in `oids` if the pack filled up.
    expected: u32,
    oids: Vec<Oid>,
    /// Object content written so far.
    content_bytes: u64,
}

impl OpenPack {
    fn path(temp_dir: &TempDir) -> PathBuf {
        temp_dir.path().join("metadata.pack")
    }

    async fn create(expected: u32) -> Result<Self> {
        let temp_dir = TempDir::new().context("create metadata pack temp dir")?;
        // Read too: a pack closed early is read back for its checksum.
        let file = tokio::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .create_new(true)
            .open(Self::path(&temp_dir))
            .await
            .context("create metadata pack temp file")?;
        let writer = StreamingPackWriter::new(file, expected, temp_dir.path())
            .await
            .context("init streaming pack writer")?;
        Ok(Self {
            temp_dir,
            writer,
            expected,
            oids: Vec::new(),
            content_bytes: 0,
        })
    }
}

impl ProtocolClient {
    /// #182: the partial clone's tracking-ref tips that the server still
    /// holds. A tip the remote dropped (a force-push, then gc) would make push
    /// leave out objects the server no longer has, so it is not used as a
    /// have. Commits are small, so asking costs one short request.
    async fn confirmed_extra_haves(&self) -> Result<Vec<Oid>> {
        if self.extra_haves.is_empty() {
            return Ok(Vec::new());
        }
        let hex: Vec<String> = self.extra_haves.iter().map(Oid::to_hex).collect();
        let gone: std::collections::HashSet<String> =
            match self.strong_verify_objects(&hex, false).await {
                Ok(invalid) => invalid.into_iter().collect(),
                // A server without the check: trust the refs, as before.
                Err(e)
                    if e.downcast_ref::<crate::http_error::HttpError>()
                        .is_some_and(|h| h.status == 404) =>
                {
                    tracing::warn!("the server cannot confirm tracking-ref commits; trusting them");
                    return Ok(self.extra_haves.clone());
                }
                Err(e) => {
                    return Err(e)
                        .context("asking the server which tracking-ref commits it still has");
                }
            };
        for g in &gone {
            tracing::warn!(
                commit = %g,
                "the remote no longer has this tracking-ref commit, so push sends its history; run `takewhale fetch` to refresh tracking refs"
            );
        }
        Ok(self
            .extra_haves
            .iter()
            .filter(|o| !gone.contains(&o.to_hex()))
            .copied()
            .collect())
    }

    /// Push local objects and update remote refs
    ///
    /// # Arguments
    /// * `odb` - Local object database
    /// * `updates` - List of ref updates to apply
    /// * `force` - Force update even if not fast-forward
    ///
    /// Returns the ref update response and push statistics
    pub async fn push(
        &self,
        odb: &ObjectDatabase,
        updates: Vec<RefUpdate>,
        force: bool,
    ) -> Result<(RefUpdateResponse, PushStats)> {
        let mut stats = PushStats::default();
        if let Some(cfg) = &self.rechunk {
            clean_stale_rechunk_dirs(&cfg.tmp_root);
        }

        // Collect commit OIDs from ref updates (what we want to push)
        let mut commit_oids = Vec::new();
        // Collect "have" OIDs - objects remote already has (to exclude from push)
        let mut have_oids = Vec::new();

        for update in &updates {
            let oid = Oid::from_hex(&update.new_oid)
                .context(format!("Invalid OID in update: {}", update.new_oid))?;
            commit_oids.push(oid);

            // If remote has an existing OID, add it to "have" list
            if let Some(old_oid) = &update.old_oid
                && let Ok(oid) = Oid::from_hex(old_oid)
            {
                have_oids.push(oid);
            }
        }
        // #154: a partial clone's tracking refs name history the remote has,
        // including large files this clone never downloaded (#182: only the
        // tips the server confirms it still holds).
        have_oids.extend(self.confirmed_extra_haves().await?);

        // Collect only NEW objects (not reachable from remote's current state)
        if !commit_oids.is_empty() {
            let objects = self
                .collect_reachable_objects(odb, commit_oids, have_oids)
                .await?;

            stats.objects_count = objects.len();
            stats.commits_count = objects
                .iter()
                .filter(|(_, t)| matches!(t, ObjectType::Commit))
                .count();
            stats.trees_count = objects
                .iter()
                .filter(|(_, t)| matches!(t, ObjectType::Tree))
                .count();
            stats.blobs_count = objects
                .iter()
                .filter(|(_, t)| matches!(t, ObjectType::Blob))
                .count();

            tracing::info!(
                "Collected {} objects for push ({} commits, {} trees, {} blobs)",
                stats.objects_count,
                stats.commits_count,
                stats.trees_count,
                stats.blobs_count
            );

            // Only upload if there are new objects
            if !objects.is_empty() {
                // Generate and upload pack files with new objects only
                let total_objects = objects.len();
                let (rest, chunked_oids, rechunked) = self.sort_objects(odb, objects, true).await?;
                stats.bytes_uploaded = self
                    .send_packs(odb, rest, total_objects, false, &|_| {})
                    .await? as usize;

                // Large files: the local and the re-chunked versions in one
                // plan (#253), so a piece both share goes once.
                let mut sets: Vec<(&ObjectDatabase, &[Oid])> = vec![(odb, &chunked_oids)];
                if let Some(r) = &rechunked {
                    sets.push((&r.odb, &r.oids));
                }
                let (_chunks, chunk_bytes) = self.upload_chunked_sets(&sets, |_, _| {}).await?;
                // RP-1: `+=`, not `=` — the metadata pack above is real
                // upload too, just a tiny fraction of it.
                stats.bytes_uploaded += chunk_bytes as usize;
            } else {
                tracing::info!("No new objects to push - remote already has all objects");
            }
        }

        // Update refs
        let request = RefUpdateRequest {
            updates,
            force,
            force_with_lease: false,
        };
        let response = self.update_refs(request).await?;
        Ok((response, stats))
    }

    /// Push local objects and update remote refs with progress tracking
    ///
    /// # Arguments
    /// * `odb` - Local object database
    /// * `updates` - List of ref updates to apply
    /// * `force` - Force update even if not fast-forward
    /// * `on_progress` - Callback function for progress updates
    ///
    /// Returns the ref update response and push statistics
    /// `force_with_lease` is a third mode, not a synonym for `force`: it
    /// waives the server's ancestry requirement while keeping the `old_oid`
    /// compare-and-swap, so a rewritten history can be pushed but a
    /// concurrent update by someone else is still refused.
    pub async fn push_with_progress<F>(
        &self,
        odb: &ObjectDatabase,
        updates: Vec<RefUpdate>,
        force: bool,
        force_with_lease: bool,
        on_progress: F,
    ) -> Result<(RefUpdateResponse, PushStats)>
    where
        F: Fn(PushProgress),
    {
        let mut stats = PushStats::default();
        if let Some(cfg) = &self.rechunk {
            clean_stale_rechunk_dirs(&cfg.tmp_root);
        }

        // Collect commit OIDs from ref updates (what we want to push)
        let mut commit_oids = Vec::new();
        let mut have_oids = Vec::new();

        for update in &updates {
            let oid = Oid::from_hex(&update.new_oid)
                .context(format!("Invalid OID in update: {}", update.new_oid))?;
            commit_oids.push(oid);

            if let Some(old_oid) = &update.old_oid
                && let Ok(oid) = Oid::from_hex(old_oid)
            {
                have_oids.push(oid);
            }
        }
        // #154: a partial clone's tracking refs name history the remote has,
        // including large files this clone never downloaded (#182: only the
        // tips the server confirms it still holds).
        have_oids.extend(self.confirmed_extra_haves().await?);

        // Phase 1: Collect objects with progress
        on_progress(PushProgress {
            phase: PushPhase::Collecting,
            current: 0,
            total: 0,
            message: "Collecting objects...".to_string(),
        });

        let objects = if !commit_oids.is_empty() {
            self.collect_reachable_objects(odb, commit_oids, have_oids)
                .await?
        } else {
            Vec::new()
        };

        stats.objects_count = objects.len();
        stats.commits_count = objects
            .iter()
            .filter(|(_, t)| matches!(t, ObjectType::Commit))
            .count();
        stats.trees_count = objects
            .iter()
            .filter(|(_, t)| matches!(t, ObjectType::Tree))
            .count();
        stats.blobs_count = objects
            .iter()
            .filter(|(_, t)| matches!(t, ObjectType::Blob))
            .count();

        on_progress(PushProgress {
            phase: PushPhase::Collecting,
            current: stats.objects_count as u64,
            total: stats.objects_count as u64,
            message: format!("Found {} objects", stats.objects_count),
        });

        // A7, #235: each network phase of the push (the packs, the large
        // files, the ref update) stops once it has sent no data for
        // TAKEWHALE_PUSH_DEADLINE_SECS, so a backend outage fails with a clear
        // error instead of hanging on retries forever. Time without progress,
        // not total time: a slow upload that keeps sending is never stopped.
        // Local work inside a phase (packing large files, reading chunks) counts
        // as progress; the limit is for a remote that has gone silent.

        if !objects.is_empty() {
            // Phase 2: Generate pack with progress
            let total_objects = objects.len() as u64;
            on_progress(PushProgress {
                phase: PushPhase::Packing,
                current: 0,
                total: total_objects,
                message: "Generating pack...".to_string(),
            });

            let total = objects.len();
            let (rest, chunked_oids, rechunked) = self.sort_objects(odb, objects, true).await?;

            // Phase 3: Upload the packs with progress
            stats.bytes_uploaded = self
                .send_packs(odb, rest, total, true, &on_progress)
                .await? as usize;

            // Phase 4: Upload chunked objects (large files): the local and
            // the re-chunked versions in one plan (#253).
            let mut sets: Vec<(&ObjectDatabase, &[Oid])> = vec![(odb, &chunked_oids)];
            if let Some(r) = &rechunked {
                sets.push((&r.odb, &r.oids));
            }
            let upload = self.upload_chunked_sets(&sets, |bytes_done, bytes_total| {
                on_progress(PushProgress {
                    phase: PushPhase::Uploading,
                    current: bytes_done,
                    total: bytes_total,
                    message: String::new(),
                });
            });
            // RP-1: the `??` discarded the upload's own byte count, so
            // `bytes_uploaded` kept only the metadata pack size assigned
            // above and the summary under-reported by orders of magnitude.
            let (_chunks, chunk_bytes) = crate::client::with_push_deadline(upload).await?;
            stats.bytes_uploaded += chunk_bytes as usize;
        } else {
            tracing::info!("No new objects to push");
        }

        // Update refs
        let request = RefUpdateRequest {
            updates,
            force,
            force_with_lease,
        };
        let response = crate::client::with_push_deadline(self.update_refs(request)).await?;
        Ok((response, stats))
    }

    /// Upload a pack file to the server
    ///
    /// Takes ownership so the caller (a single small object wrapped in a
    /// pack, e.g. `upload_loose_object`) hands over its buffer instead of
    /// this function taking its own copy of it.
    pub(crate) async fn upload_pack(&self, pack_data: Vec<u8>) -> Result<()> {
        let url = format!("{}/objects/pack", self.base_url);
        tracing::debug!("POST /objects/pack ({} bytes)", pack_data.len());

        // Bytes so the retry closure below clones a refcount bump, not the
        // buffer, matching the B5 pattern in pack_builder.rs.
        let pack_data: bytes::Bytes = pack_data.into();
        // idempotent: server writes through odb write-once, idempotent.
        let response =
            crate::client::send_control("POST /objects/pack", crate::client::Retry::Safe, || {
                let req = self
                    .client
                    .post(&url)
                    .header("Content-Type", "application/octet-stream");
                crate::client::upload_body(req, pack_data.clone()).send()
            })
            .await
            .context("Failed to upload pack file")?;

        handle_pack_upload_response(response).await
    }

    /// Upload a metadata pack straight from disk, as a streaming body.
    ///
    /// C1: a metadata pack can be up to METADATA_PACK_BYTES (or one object
    /// larger than that), so it must not be held in RAM. `send_packs` writes it
    /// to `pack_path` via `StreamingPackWriter`; this streams it back off disk.
    ///
    /// A streamed body cannot be replayed, so `send_control` re-opening the
    /// file inside its closure (called fresh on every retry) is what makes
    /// retries safe here.
    pub(crate) async fn upload_pack_file(&self, pack_path: &Path, byte_len: u64) -> Result<()> {
        let url = format!("{}/objects/pack", self.base_url);
        tracing::debug!("POST /objects/pack ({} bytes, streamed)", byte_len);

        // Signed in like `self.client`, but with a time limit that grows with the
        // pack: nothing is received while it uploads.
        let client = super::build_control_plane_client(
            &self.credentials,
            &self.operation_id,
            Some(byte_len),
        );

        // idempotent: server writes through odb write-once; the closure re-opens the file per attempt.
        let response = crate::client::send_control(
            "POST /objects/pack",
            crate::client::Retry::Safe,
            || async {
                use futures::stream::TryStreamExt;

                let path = pack_path.to_path_buf();
                // #235: hyper reads the body from its own task, so the push's
                // progress tracker is taken here and ticked per piece read.
                let progress = crate::client::progress_handle();
                // File is opened lazily inside the stream so a failed open
                // surfaces as a body error on `send()` rather than needing its
                // own `reqwest::Result` conversion here.
                let stream = futures::stream::once(async move {
                    tokio::fs::File::open(path)
                        .await
                        .map(tokio_util::io::ReaderStream::new)
                })
                .try_flatten()
                .inspect_ok(move |_| {
                    if let Some(p) = &progress {
                        p.note();
                    }
                });

                client
                    .post(&url)
                    .header("Content-Type", "application/octet-stream")
                    .header("Content-Length", byte_len)
                    .body(reqwest::Body::wrap_stream(stream))
                    .send()
                    .await
            },
        )
        .await
        .context("Failed to upload pack file")?;

        handle_pack_upload_response(response).await
    }

    /// Collect all NEW objects reachable from given commit OIDs
    ///
    /// Performs depth-first graph traversal to collect commits, trees, and blobs.
    /// Excludes objects reachable from `have_oids` (objects remote already has).
    /// Returns vec of (OID, ObjectType) tuples for NEW objects only.
    async fn collect_reachable_objects(
        &self,
        odb: &ObjectDatabase,
        commit_oids: Vec<Oid>,
        have_oids: Vec<Oid>,
    ) -> Result<Vec<(Oid, ObjectType)>> {
        let mut visited = HashSet::new();
        let mut result = Vec::new();
        let mut queue = VecDeque::new();

        // OPTIMIZATION: First, mark all objects reachable from "have" commits as already visited
        // This prevents us from collecting objects the remote already has
        if !have_oids.is_empty() {
            let mut have_queue = VecDeque::new();
            for oid in have_oids {
                if visited.insert(oid) {
                    let obj_type = detect_object_type(odb, &oid).await;
                    have_queue.push_back((oid, obj_type));
                }
            }

            // Walk the "have" graph to mark all reachable objects as visited
            while let Some((oid, obj_type)) = have_queue.pop_front() {
                // Don't add to result - we're just marking as visited
                // OPTIMIZATION: Skip reading blobs entirely. Blobs are leaf nodes
                // with no child references to traverse. Reading them is wasteful,
                // especially for chunked objects (large video/audio files) where
                // odb.read() must reassemble the entire file from chunks.
                if obj_type == ObjectType::Blob {
                    continue;
                }

                if let Ok(obj_data) = odb.read(&oid).await {
                    match obj_type {
                        ObjectType::Commit => {
                            if let Ok(commit) =
                                takewhale_versioning::format::deserialize_exact::<Commit>(&obj_data)
                            {
                                if visited.insert(commit.tree) {
                                    have_queue.push_back((commit.tree, ObjectType::Tree));
                                }
                                for parent_oid in commit.parents {
                                    if visited.insert(parent_oid) {
                                        have_queue.push_back((parent_oid, ObjectType::Commit));
                                    }
                                }
                            }
                        }
                        ObjectType::Tree => {
                            if let Ok(tree) =
                                takewhale_versioning::format::deserialize_exact::<Tree>(&obj_data)
                            {
                                for entry in tree.entries.values() {
                                    if visited.insert(entry.oid) {
                                        let entry_type = match entry.mode {
                                            FileMode::Directory => ObjectType::Tree,
                                            _ => ObjectType::Blob,
                                        };
                                        have_queue.push_back((entry.oid, entry_type));
                                    }
                                }
                            }
                        }
                        ObjectType::Tag => {
                            if let Ok(tag) = Tag::deserialize(&obj_data)
                                && visited.insert(tag.target)
                            {
                                have_queue.push_back((tag.target, tag.target_type));
                            }
                        }
                        // Blob is filtered above; this arm satisfies exhaustiveness.
                        ObjectType::Blob => {}
                    }
                }
            }

            tracing::debug!("Marked {} objects as already on remote", visited.len());
        }

        // Now collect only NEW objects (not in visited set). Ref-update
        // targets are usually commits, but can also be annotated Tag
        // objects (e.g. `push --tags`), so the type must be detected rather
        // than assumed.
        for oid in commit_oids {
            if visited.insert(oid) {
                let obj_type = detect_object_type(odb, &oid).await;
                queue.push_back((oid, obj_type));
            }
        }

        while let Some((oid, obj_type)) = queue.pop_front() {
            // Add to result (this is a NEW object)
            result.push((oid, obj_type));

            // Only read object data for commits and trees (need to traverse refs)
            // Blobs are leaf nodes - no need to read their contents here
            match obj_type {
                ObjectType::Commit => {
                    let obj_data = odb
                        .read(&oid)
                        .await
                        .context(format!("Failed to read commit {}", oid))?;

                    // Deserialize commit to extract tree and parent refs
                    let commit: Commit = takewhale_versioning::format::deserialize(&obj_data)
                        .context(format!("Failed to deserialize commit {}", oid))?;

                    // Add tree OID
                    if visited.insert(commit.tree) {
                        queue.push_back((commit.tree, ObjectType::Tree));
                    }

                    // Add parent commit OIDs
                    for parent_oid in commit.parents {
                        if visited.insert(parent_oid) {
                            queue.push_back((parent_oid, ObjectType::Commit));
                        }
                    }
                }
                ObjectType::Tree => {
                    let obj_data = odb
                        .read(&oid)
                        .await
                        .context(format!("Failed to read tree {}", oid))?;

                    // Deserialize tree to extract blob/subtree refs
                    let tree: Tree = takewhale_versioning::format::deserialize(&obj_data)
                        .context(format!("Failed to deserialize tree {}", oid))?;

                    for entry in tree.entries.values() {
                        if visited.insert(entry.oid) {
                            // Determine type based on FileMode
                            let entry_type = match entry.mode {
                                FileMode::Directory => ObjectType::Tree,
                                _ => ObjectType::Blob, // Regular, Executable, Symlink
                            };
                            queue.push_back((entry.oid, entry_type));
                        }
                    }
                }
                ObjectType::Tag => {
                    let obj_data = odb
                        .read(&oid)
                        .await
                        .context(format!("Failed to read tag {}", oid))?;

                    let tag: Tag = takewhale_versioning::format::deserialize(&obj_data)
                        .context(format!("Failed to deserialize tag {}", oid))?;

                    if visited.insert(tag.target) {
                        queue.push_back((tag.target, tag.target_type));
                    }
                }
                ObjectType::Blob => {
                    // Blobs are leaf nodes - no references to follow
                    // Don't read blob content here as it could be huge (20GB chunked files)
                }
            }
        }

        Ok(result)
    }

    /// Sort the objects by how they travel.
    ///
    /// Chunked blobs (large files stored as chunks) do not go into packs; they
    /// are transferred separately via manifest + chunks.
    ///
    /// Returns: (objects for packs, chunked_object_oids, rechunked)
    async fn sort_objects(
        &self,
        odb: &ObjectDatabase,
        objects: Vec<(Oid, ObjectType)>,
        allow_rechunk: bool,
    ) -> Result<(Vec<(Oid, ObjectType)>, Vec<Oid>, Option<Rechunked>)> {
        let rechunk = self.rechunk.as_ref().filter(|_| allow_rechunk);
        // First, filter out chunked objects
        let mut chunked_objects: Vec<Oid> = Vec::new();
        let mut non_chunked: Vec<(Oid, ObjectType)> = Vec::new();
        // Large versions stored as differences: no manifest, so not chunked here.
        let mut converted: Vec<Oid> = Vec::new();
        let trees: Vec<Oid> = objects
            .iter()
            .filter(|(_, t)| *t == ObjectType::Tree)
            .map(|(oid, _)| *oid)
            .collect();

        for (oid, object_type) in objects {
            if object_type == ObjectType::Blob && odb.is_chunked(&oid).await.unwrap_or(false) {
                tracing::debug!(oid = %oid, "Skipping chunked blob in pack generation");
                chunked_objects.push(oid);
            } else if object_type == ObjectType::Blob
                && rechunk.is_some()
                && odb.is_large_blob(&oid).await.unwrap_or(false)
            {
                converted.push(oid);
            } else {
                non_chunked.push((oid, object_type));
            }
        }

        let mut rechunked = None;
        if let Some(cfg) = rechunk.filter(|_| !converted.is_empty()) {
            tracing::info!(
                count = converted.len(),
                "Re-chunking large versions for push"
            );
            let r = self.rechunk_converted(odb, cfg, &converted, &trees).await?;
            // One the chunker would not chunk goes whole, as any small blob.
            non_chunked.extend(
                converted
                    .iter()
                    .filter(|oid| !r.oids.contains(oid))
                    .map(|oid| (*oid, ObjectType::Blob)),
            );
            rechunked = Some(r);
        }

        if !chunked_objects.is_empty() {
            tracing::info!(
                count = chunked_objects.len(),
                "Chunked objects to transfer separately"
            );
        }

        Ok((non_chunked, chunked_objects, rechunked))
    }

    /// Write `objects` into packs and upload them, one temp file and one object
    /// in memory at a time. A new pack starts when the next object would take
    /// the current one past the limit, because the server refuses a request
    /// over 2 GiB.
    ///
    /// `total_objects` is the whole push, for progress; with `deadline`, each
    /// pack's upload runs under [`crate::client::with_push_deadline`].
    /// Returns the bytes really sent.
    async fn send_packs<F>(
        &self,
        odb: &ObjectDatabase,
        objects: Vec<(Oid, ObjectType)>,
        total_objects: usize,
        deadline: bool,
        on_progress: &F,
    ) -> Result<u64>
    where
        F: Fn(PushProgress),
    {
        let limit = std::env::var("TAKEWHALE_METADATA_PACK_BYTES")
            .ok()
            .and_then(|v| v.parse::<u64>().ok())
            .filter(|&s| s > 0)
            .unwrap_or(METADATA_PACK_BYTES);
        let count = objects.len();
        // Objects that do not travel in a pack count as done.
        let skipped = total_objects.saturating_sub(count);
        // Bytes of closed packs, and the part of them that was uploaded.
        let (mut finished, mut sent) = (0u64, 0u64);
        let mut open: Option<OpenPack> = None;

        for (i, (oid, obj_type)) in objects.into_iter().enumerate() {
            // One pass: nothing packed is read again, so keep it out of the cache.
            let data = ObjectDatabase::one_pass(odb.read(&oid))
                .await
                .context(format!("Failed to read object {}", oid))?;

            if let Some(full) = open.take_if(|p| p.content_bytes + data.len() as u64 > limit) {
                let done = skipped + i;
                let (len, uploaded) = self
                    .send_pack(full, finished, done, total_objects, deadline, on_progress)
                    .await?;
                finished += len;
                sent += uploaded;
            }
            let pack = match &mut open {
                Some(pack) => pack,
                None => open.insert(OpenPack::create((count - i) as u32).await?),
            };
            pack.writer
                .write_object(oid, obj_type, &data)
                .await
                .context(format!("Failed to write object {} to pack", oid))?;
            pack.oids.push(oid);
            pack.content_bytes += data.len() as u64;

            if finished == 0 {
                on_progress(PushProgress {
                    phase: PushPhase::Packing,
                    current: (skipped + i + 1) as u64,
                    total: total_objects as u64,
                    message: "Generating pack...".to_string(),
                });
            }
        }

        if let Some(last) = open {
            let (_, uploaded) = self
                .send_pack(
                    last,
                    finished,
                    total_objects,
                    total_objects,
                    deadline,
                    on_progress,
                )
                .await?;
            sent += uploaded;
        }
        Ok(sent)
    }

    /// Close one pack and upload it, unless an earlier push already did.
    /// `finished` is the size of the packs before it, `done` the objects dealt
    /// with once it is sent. Returns the pack size and the bytes sent.
    async fn send_pack<F>(
        &self,
        pack: OpenPack,
        finished: u64,
        done: usize,
        total_objects: usize,
        deadline: bool,
        on_progress: &F,
    ) -> Result<(u64, u64)>
    where
        F: Fn(PushProgress),
    {
        let OpenPack {
            temp_dir,
            writer,
            expected,
            oids,
            ..
        } = pack;
        let path = OpenPack::path(&temp_dir);
        let early = oids.len() != expected as usize;
        if early {
            writer.finalize_early().await
        } else {
            writer.finalize().await
        }
        .context("finalize metadata pack")?;
        let len = tokio::fs::metadata(&path)
            .await
            .context("stat metadata pack")?
            .len();
        // One of several packs.
        let split = early || finished > 0;

        if !split {
            on_progress(PushProgress {
                phase: PushPhase::Packing,
                current: total_objects as u64,
                total: total_objects as u64,
                message: format!("Packed {} objects ({} bytes)", total_objects, len),
            });
        }
        // While more packs follow, the total is an estimate for all of them, so
        // the bar does not reach the end after each pack.
        let upload_total = if early {
            let estimate = u128::from(finished + len) * total_objects as u128 / done.max(1) as u128;
            (estimate as u64).max(finished + len)
        } else {
            finished + len
        };
        on_progress(PushProgress {
            phase: PushPhase::Uploading,
            current: finished,
            total: upload_total,
            message: "Uploading pack...".to_string(),
        });

        let send = async {
            if split && self.server_has_all(&oids).await {
                return Ok::<u64, anyhow::Error>(0);
            }
            self.upload_pack_file(&path, len).await?;
            Ok(len)
        };
        let uploaded = if deadline {
            crate::client::with_push_deadline(send).await?
        } else {
            send.await?
        };

        on_progress(PushProgress {
            phase: PushPhase::Uploading,
            current: finished + len,
            total: upload_total,
            message: "Pack upload complete".to_string(),
        });
        Ok((len, uploaded))
    }

    /// Whether the server already holds every object of a pack, intact, so a
    /// push that stopped half way need not send it again. Any doubt: send it.
    async fn server_has_all(&self, oids: &[Oid]) -> bool {
        let hex: Vec<String> = oids.iter().map(Oid::to_hex).collect();
        let Some(last) = hex.last() else {
            return false;
        };
        // `true` in both questions: the server then lets the upload replace a
        // damaged copy. Without it the write is skipped because the object exists.
        let check = async {
            // One question first: a fresh push then costs one short request.
            if !self
                .strong_verify_objects(std::slice::from_ref(last), true)
                .await?
                .is_empty()
            {
                return Ok::<bool, anyhow::Error>(false);
            }
            Ok(self.strong_verify_objects(&hex, true).await?.is_empty())
        };
        check.await.unwrap_or_else(|e| {
            tracing::warn!(error = %e, "cannot ask the server what it has; sending the pack");
            false
        })
    }

    // ========================================================================
    // Chunk Transfer Methods - For efficient large file push
    // ========================================================================

    /// Upload a single chunk-delta to the remote server.
    ///
    /// Writes via `PUT /:repo/chunk-deltas/:chunk_id` with the compressed
    /// delta payload as the body and the base chunk OID as the
    /// `X-Takewhale-Delta-Base` header. Called by `upload_chunked_objects`
    /// in its delta pass, after the base chunk has been confirmed present
    /// on the remote — otherwise the server would hold an orphaned delta
    /// that cannot be reconstructed.
    pub async fn upload_chunk_delta(
        &self,
        chunk_id: &Oid,
        base_id: &Oid,
        compressed_delta_bytes: bytes::Bytes,
    ) -> Result<bool> {
        let url = format!("{}/chunk-deltas/{}", self.base_url, chunk_id.to_hex());
        // `Bytes` is cheap to clone per attempt: send_control re-invokes
        // `make`, and `Fn` cannot move an owned body out.
        let response =
            crate::client::send_control("PUT /chunk-deltas", crate::client::Retry::Safe, || {
                let req = self
                    .client
                    .put(&url)
                    .header("x-takewhale-delta-base", base_id.to_hex());
                crate::client::upload_body(req, compressed_delta_bytes.clone()).send()
            })
            .await
            .context(format!("Failed to PUT /chunk-deltas/{}", chunk_id))?;

        let status = response.status();
        if status.is_success() {
            return Ok(true);
        }
        // The server rebuilds a delta before it stores it. 424: its base is
        // not stored there yet (a chain sent out of order), so send it again
        // later. 422: the delta does not rebuild the chunk.
        if status == reqwest::StatusCode::FAILED_DEPENDENCY {
            return Ok(false);
        }
        if status == reqwest::StatusCode::UNPROCESSABLE_ENTITY {
            anyhow::bail!(
                "the server refused chunk delta {chunk_id}: it does not rebuild the chunk"
            );
        }
        Err(crate::http_error::fail("PUT", &format!("/chunk-deltas/{}", chunk_id), response).await)
    }

    /// Send deltas the server could not take yet (their base was not stored
    /// when they arrived), in rounds, until all are in. A round that places
    /// none means a base is never going to arrive: fail with a plain message.
    /// Returns `(chunk, payload size)` for each delta placed.
    async fn upload_waiting_deltas(
        &self,
        mut waiting: Vec<(Oid, Oid, bytes::Bytes)>,
    ) -> Result<Vec<(Oid, u64)>> {
        let mut placed = Vec::new();
        while !waiting.is_empty() {
            let before = waiting.len();
            let mut still = Vec::new();
            for (chunk_id, base_id, bytes) in waiting {
                if self
                    .upload_chunk_delta(&chunk_id, &base_id, bytes.clone())
                    .await?
                {
                    placed.push((chunk_id, bytes.len() as u64));
                } else {
                    still.push((chunk_id, base_id, bytes));
                }
            }
            if still.len() == before {
                anyhow::bail!(
                    "the server is missing the base chunk for {before} chunk delta(s), \
                     for example {}; nothing was stored for them",
                    still[0].0
                );
            }
            waiting = still;
        }
        Ok(placed)
    }

    /// Check which chunks exist on the remote server
    ///
    /// Returns list of chunk IDs that are MISSING (need to be uploaded)
    /// Upload a manifest to the remote server
    ///
    /// `data` is `Bytes` so each retry shares the one buffer instead of copying it.
    async fn upload_manifest(&self, oid: &Oid, data: bytes::Bytes) -> Result<()> {
        let url = format!("{}/manifests/{}", self.base_url, oid.to_hex());

        let response =
            crate::client::send_control("PUT /manifests", crate::client::Retry::Safe, || {
                crate::client::upload_body(self.client.put(&url), data.clone()).send()
            })
            .await
            .context(format!("Failed to PUT /manifests/{}", oid))?;

        if !response.status().is_success() {
            return Err(
                crate::http_error::fail("PUT", &format!("/manifests/{}", oid), response).await,
            );
        }

        Ok(())
    }

    /// #253: the per-piece path for full pieces, used when cloud packs are
    /// off and for the pieces of a pack that did not land. Each piece goes by
    /// presigned PUT (multipart for a big one), else by proxy PUT; then a
    /// verify, and stragglers go again by proxy PUT. In batches of
    /// `CHECK_BATCH` ids. Returns `(pieces, wire bytes)` and credits
    /// `bytes_progress` in manifest bytes.
    async fn upload_full_pieces_one_by_one(
        &self,
        all_full_chunks: &[Oid],
        odb: &ObjectDatabase,
        concurrent_uploads: usize,
        chunk_manifest_sizes: &std::collections::HashMap<Oid, u64>,
        bytes_progress: &AtomicU64,
    ) -> Result<(u32, u64)> {
        use futures::stream::StreamExt;
        let mut chunks_uploaded: u32 = 0;
        let mut upload_bytes: u64 = 0;
        for full_chunks in all_full_chunks.chunks(super::transfer::CHECK_BATCH) {
            // Request presigned PUT URLs from the server.  Cloud
            // backends return signed bucket URLs; Local/Mock return
            // null → falls through to the server-proxy PUT path.
            let full_chunk_hexes: Vec<String> = full_chunks.iter().map(|c| c.to_hex()).collect();
            // Bind the presigned URL's Content-Length to the actual compressed
            // on-disk size (what will be PUT), not the manifest's uncompressed
            // size — a mismatch there causes a 403 SignatureDoesNotMatch on
            // compressible content. `None` (delta/repacked chunk) maps to 0,
            // matching the server's "unbound URL" contract.
            let chunk_sizes: std::collections::HashMap<String, u64> = {
                let lens = futures::future::join_all(
                    full_chunks.iter().map(|id| odb.compressed_chunk_len(id)),
                )
                .await;
                full_chunks
                    .iter()
                    .zip(lens)
                    .map(|(id, len)| (id.to_hex(), len.unwrap_or(0)))
                    .collect()
            };
            let presigned_urls = std::sync::Arc::new(
                self.request_chunk_upload_urls(&full_chunk_hexes, &chunk_sizes)
                    .await,
            );

            // Per-push counter for permanent-config failures (auth, bucket policy).
            // If ≥3 distinct chunks are rejected with config-level errors the
            // operator is warned; individual chunks still fall back to proxy
            // independently — the batch is never poisoned as a whole.
            let permanent_config_failures = std::sync::Arc::new(AtomicUsize::new(0));

            // Dedicated direct-upload HTTP client with a short pool-idle window.
            // S3 edges close idle keep-alive TCP connections at ~20 s; reusing a
            // stale socket yields a RequestTimeout 400.  A 15 s idle cap ensures
            // every retry opens a fresh socket before S3 can half-close it.
            // The per-request timeout (5 min) caps stalled uploads on lossy WAN;
            // a 64 MiB chunk at 0.2 MiB/s takes ~320 s so this is generous.
            // Data-plane client for presigned PUT uploads.
            // Kept on HTTP/1.1 intentionally: parallel TCP sockets give
            // better raw throughput for large bodies than h2 multiplexing
            // on a single TCP connection (parallel cwnd > one congestion
            // window). Pool size via TAKEWHALE_HTTP_POOL_MAX (see http_pool_max()).
            // A bounded chunk body, so a TOTAL request ceiling is safe here and is
            // kept; the shared builder leaves that call to each site.
            let direct_client = super::data_plane_client_builder()
                .timeout(std::time::Duration::from_secs(300))
                .build()
                .unwrap_or_else(|_| reqwest::Client::new());

            let _pass_a_t = std::time::Instant::now();
            let mut _pass_a_n = 0u64;
            let mut _pass_a_bytes = 0u64;
            let mut stream = futures::stream::iter(full_chunks.to_vec())
                .map(|chunk_id| {
                    let client = self.client.clone();
                    let direct_client = direct_client.clone();
                    let base_url = self.base_url.clone();
                    let odb = odb.clone();
                    let presigned = presigned_urls.clone();
                    let perm_fails = permanent_config_failures.clone();
                    async move {
                        // B5: convert to Bytes immediately so retry clones are O(1) refcount bumps.
                        let chunk_data: bytes::Bytes =
                            odb.get_compressed_chunk(&chunk_id).await?.into();
                        let chunk_size = chunk_data.len() as u64;
                        let hex = chunk_id.to_hex();

                        // Phase 2: MPU path — active when TAKEWHALE_STAGED_UPLOAD=1 and
                        // chunk_size >= TAKEWHALE_MPU_THRESHOLD_BYTES (default 16 MiB).
                        // Single-PUT is cheaper for 8–16 MiB chunks (no part overhead).
                        // On any failure falls through to the single-PUT path below.
                        let mut direct_succeeded = false;
                        {
                            let use_mpu =
                                std::env::var("TAKEWHALE_STAGED_UPLOAD").as_deref() != Ok("0");
                            let mpu_threshold: u64 = std::env::var("TAKEWHALE_MPU_THRESHOLD_BYTES")
                                .ok()
                                .and_then(|v| v.parse().ok())
                                .unwrap_or(16 * 1024 * 1024);
                            if use_mpu
                                && chunk_size >= mpu_threshold
                                && upload_chunk_mpu(
                                    &client,
                                    &direct_client,
                                    &base_url,
                                    &hex,
                                    &chunk_data,
                                )
                                .await
                            {
                                direct_succeeded = true;
                            }
                        }
                        if !direct_succeeded && let Some(Some(purl)) = presigned.get(&hex) {
                            let mut current_url = purl.url.clone();
                            let mut current_headers = purl.required_headers.clone();
                            let mut resigned = false;
                            const MAX_ATTEMPTS: u32 = 5;
                            'direct: for attempt in 0..MAX_ATTEMPTS {
                                if attempt > 0 {
                                    // Exponential backoff: 1 s → 2 s → 4 s → 8 s, cap 30 s.
                                    // Jitter seeded from the chunk hex de-syncs concurrent
                                    // retries to avoid thundering-herd back-pressure.
                                    let base_ms = (1000u64 << (attempt - 1)).min(30_000);
                                    let seed = (hex.as_bytes().first().copied().unwrap_or(0)
                                        as u64)
                                        .wrapping_mul(13)
                                        .wrapping_add(attempt as u64 * 7);
                                    let jitter_ms = base_ms * (seed % 25) / 100;
                                    tokio::time::sleep(tokio::time::Duration::from_millis(
                                        base_ms + jitter_ms,
                                    ))
                                    .await;
                                }

                                // #235: one content-length, from the body; see `presigned_put`.
                                let req = crate::client::presigned_put(
                                    &direct_client,
                                    &current_url,
                                    current_headers
                                        .iter()
                                        .map(|[k, v]| (k.as_str(), v.as_str())),
                                    chunk_data.clone(),
                                );

                                match req.send().await.map_err(crate::http_error::redact) {
                                    Ok(r) if put_landed(r.status(), r.headers()) => {
                                        direct_succeeded = true;
                                        break 'direct;
                                    }
                                    Ok(r) => {
                                        let status = r.status().as_u16();
                                        let header_code = r
                                            .headers()
                                            .get("x-amz-error-code")
                                            .or_else(|| r.headers().get("x-ms-error-code"))
                                            .and_then(|v| v.to_str().ok())
                                            .unwrap_or("")
                                            .to_owned();
                                        let content_type = r
                                            .headers()
                                            .get(reqwest::header::CONTENT_TYPE)
                                            .and_then(|v| v.to_str().ok())
                                            .unwrap_or("")
                                            .to_owned();
                                        let request_id = r
                                            .headers()
                                            .get("x-amz-request-id")
                                            .or_else(|| r.headers().get("x-ms-request-id"))
                                            .or_else(|| r.headers().get("x-goog-generation"))
                                            .and_then(|v| v.to_str().ok())
                                            .unwrap_or("")
                                            .to_owned();
                                        let body_bytes =
                                            read_error_bytes(r, ERROR_BODY_BYTES).await;
                                        let body_str = std::str::from_utf8(
                                            &body_bytes[..body_bytes.len().min(2048)],
                                        )
                                        .unwrap_or("");
                                        let outcome = crate::error_class::classify_auto(
                                            status,
                                            &current_url,
                                            &content_type,
                                            &header_code,
                                            body_str,
                                        );
                                        let is_last = attempt == MAX_ATTEMPTS - 1;
                                        use crate::error_class::TransferOutcome;
                                        match outcome {
                                            TransferOutcome::Transient => {
                                                tracing::debug!(
                                                    chunk = %hex,
                                                    attempt,
                                                    status,
                                                    code = %header_code,
                                                    "Direct upload transient error; retrying"
                                                );
                                                if is_last {
                                                    tracing::warn!(
                                                        chunk = %hex,
                                                        status,
                                                        code = %header_code,
                                                        body = %body_str,
                                                        "Direct upload failed after {} \
                                                         attempts (transient); falling \
                                                         back to proxy for this chunk",
                                                        MAX_ATTEMPTS
                                                    );
                                                    break 'direct;
                                                }
                                                // continue retry loop
                                            }
                                            TransferOutcome::RefreshUrl => {
                                                if !resigned {
                                                    let resign_url =
                                                        format!("{}/chunks/upload-urls", base_url);
                                                    let ids = [hex.clone()];
                                                    let mut sz = std::collections::HashMap::new();
                                                    sz.insert(hex.clone(), chunk_size);
                                                    #[derive(serde::Serialize)]
                                                    struct ResignReq<'a> {
                                                        chunk_ids: &'a [String],
                                                        sizes: &'a std::collections::HashMap<
                                                            String,
                                                            u64,
                                                        >,
                                                    }
                                                    let refreshed = client
                                                        .post(&resign_url)
                                                        .json(&ResignReq {
                                                            chunk_ids: &ids,
                                                            sizes: &sz,
                                                        })
                                                        .send()
                                                        .await
                                                        .ok()
                                                        .filter(|r| r.status().is_success());
                                                    if let Some(r) = refreshed
                                                        && let Ok(map) = read_json::<
                                                            std::collections::HashMap<
                                                                String,
                                                                Option<PresignedPutInfo>,
                                                            >,
                                                        >(
                                                            r,
                                                            per_id_cap(1, PER_URL_JSON_BYTES),
                                                            "a piece upload URL",
                                                        )
                                                        .await
                                                        && let Some(Some(np)) = map.get(&hex)
                                                    {
                                                        current_url = np.url.clone();
                                                        current_headers =
                                                            np.required_headers.clone();
                                                        resigned = true;
                                                        tracing::debug!(
                                                            chunk = %hex,
                                                            attempt,
                                                            "Presigned URL refreshed; retrying"
                                                        );
                                                        continue 'direct;
                                                    }
                                                    tracing::warn!(
                                                        chunk = %hex,
                                                        attempt,
                                                        status,
                                                        code = %header_code,
                                                        "URL resign failed; falling back to proxy"
                                                    );
                                                } else {
                                                    tracing::warn!(
                                                        chunk = %hex,
                                                        attempt,
                                                        status,
                                                        code = %header_code,
                                                        "URL already refreshed but still \
                                                         expired; falling back to proxy"
                                                    );
                                                }
                                                break 'direct;
                                            }
                                            TransferOutcome::PermanentChunk
                                            | TransferOutcome::PermanentChunkAfterDelay(_) => {
                                                tracing::warn!(
                                                    chunk = %hex,
                                                    attempt,
                                                    status,
                                                    body = %body_str,
                                                    "Direct upload failed (permanent, \
                                                     chunk-level); falling back to proxy"
                                                );
                                                break 'direct;
                                            }
                                            TransferOutcome::PermanentConfig => {
                                                let fails =
                                                    perm_fails.fetch_add(1, Ordering::Relaxed) + 1;
                                                tracing::warn!(
                                                    chunk = %hex,
                                                    attempt,
                                                    status,
                                                    code = %header_code,
                                                    body = %body_str,
                                                    request_id = %request_id,
                                                    permanent_failures = fails,
                                                    body_len = chunk_size,
                                                    "Direct upload rejected \
                                                     (config/auth error); falling back \
                                                     to proxy. See troubleshooting docs \
                                                     for bucket-policy / presigned-URL \
                                                     setup. If the code is \
                                                     SignatureDoesNotMatch, compare \
                                                     body_len against the \
                                                     Content-Length the server signed \
                                                     (compressed_chunk_len at presign \
                                                     time) before suspecting \
                                                     credentials — they diverge if the \
                                                     chunk was repacked between \
                                                     presign and upload."
                                                );
                                                if fails >= 3 {
                                                    tracing::warn!(
                                                        "≥3 chunks rejected with \
                                                             auth/config errors — verify \
                                                             bucket policy and credentials"
                                                    );
                                                }
                                                break 'direct;
                                            }
                                        }
                                    }
                                    Err(e) => {
                                        // A TIMEOUT is never routine: the per-request
                                        // budget is 300s, so each one burns five
                                        // minutes, and MAX_ATTEMPTS of them can absorb
                                        // ~25 minutes on a single chunk. If a later
                                        // attempt then succeeds we `break 'direct` and
                                        // nothing above debug is ever emitted, so the
                                        // user is told only "Push successful" after a
                                        // 20-minute wait (measured 2026-08-03: an 8 MiB
                                        // push took 1,188s and printed no diagnostic).
                                        // Warn on timeouts; keep fast connect/body
                                        // errors at debug where they belong.
                                        if e.is_timeout() {
                                            tracing::warn!(
                                                chunk = %hex,
                                                attempt,
                                                err = %e,
                                                "Direct upload timed out after the \
                                                 per-request budget; retrying (each \
                                                 timeout costs the full budget, so a \
                                                 push that looks merely slow is stalling)"
                                            );
                                        } else {
                                            tracing::debug!(
                                                chunk = %hex,
                                                attempt,
                                                err = %e,
                                                "Direct upload network error; retrying"
                                            );
                                        }
                                        if attempt == MAX_ATTEMPTS - 1 {
                                            tracing::warn!(
                                                chunk = %hex,
                                                err = %e,
                                                is_connect = e.is_connect(),
                                                is_timeout = e.is_timeout(),
                                                is_body = e.is_body(),
                                                "Direct upload network error after {} \
                                                 attempts; falling back to proxy for \
                                                 this chunk",
                                                MAX_ATTEMPTS
                                            );
                                        }
                                    }
                                }
                            }
                        } // end if !direct_succeeded

                        if direct_succeeded {
                            return Ok::<(Oid, u64), anyhow::Error>((chunk_id, chunk_size));
                        }

                        // Proxy path: used when no presigned URL was issued, or all
                        // direct attempts for this chunk were exhausted.
                        let url = format!("{}/chunks/{}", base_url, hex);
                        // One control-plane request per chunk: this is the
                        // path that can outrun the server's rate limiter on
                        // a large push, so wait out 429 rather than failing.
                        let resp = crate::client::put_chunk(&client, &url, &chunk_data)
                            .await
                            .map_err(|e| {
                                anyhow::anyhow!("Failed to upload chunk {}: {}", chunk_id, e)
                            })?;
                        if !resp.status().is_success() {
                            return Err(crate::http_error::fail(
                                "PUT",
                                &format!("/chunks/{}", chunk_id),
                                resp,
                            )
                            .await);
                        }
                        Ok::<(Oid, u64), anyhow::Error>((chunk_id, chunk_size))
                    }
                })
                .buffer_unordered(concurrent_uploads);

            while let Some(result) = stream.next().await {
                let (chunk_id, chunk_bytes) = result?;
                _pass_a_n += 1;
                _pass_a_bytes += chunk_bytes;
                chunks_uploaded += 1;
                upload_bytes += chunk_bytes;
                bytes_progress.fetch_add(
                    chunk_manifest_sizes
                        .get(&chunk_id)
                        .copied()
                        .unwrap_or(chunk_bytes),
                    Ordering::Relaxed,
                );
            }

            // Verify every chunk actually landed; retry stragglers via
            // proxy PUT (handles rare presigned PUT silent failures).
            // On verify endpoint failure, treat ALL as missing and
            // retry via proxy PUT — never silently assume success.
            let still_missing = match self.verify_chunk_uploads(&full_chunk_hexes).await {
                Ok(m) => m,
                Err(e) => {
                    tracing::warn!(
                        err = %e,
                        count = full_chunk_hexes.len(),
                        "chunk verify failed; retrying all via proxy PUT"
                    );
                    full_chunk_hexes.clone()
                }
            };
            if !still_missing.is_empty() {
                tracing::warn!(
                    count = still_missing.len(),
                    "Retrying unconfirmed chunks via proxy PUT"
                );
                let retry_ids: Vec<Oid> = still_missing
                    .iter()
                    .filter_map(|h| Oid::from_hex(h).ok())
                    .collect();
                let _pass_retry_t = std::time::Instant::now();
                let mut _pass_retry_n = 0u64;
                let mut _pass_retry_bytes = 0u64;
                let mut stream = futures::stream::iter(retry_ids)
                    .map(|chunk_id| {
                        let client = self.client.clone();
                        let base_url = self.base_url.clone();
                        let odb = odb.clone();
                        async move {
                            let chunk_data: bytes::Bytes =
                                odb.get_compressed_chunk(&chunk_id).await?.into();
                            let chunk_size = chunk_data.len() as u64;
                            let url = format!("{}/chunks/{}", base_url, chunk_id.to_hex());
                            let resp = crate::client::put_chunk(&client, &url, &chunk_data)
                                .await
                                .map_err(|e| {
                                anyhow::anyhow!("Retry chunk {}: {}", chunk_id, e)
                            })?;
                            if !resp.status().is_success() {
                                anyhow::bail!(
                                    "Retry PUT /chunks/{} failed: {}",
                                    chunk_id,
                                    resp.status()
                                );
                            }
                            Ok::<u64, anyhow::Error>(chunk_size)
                        }
                    })
                    .buffer_unordered(concurrent_uploads);

                while let Some(result) = stream.next().await {
                    let chunk_bytes = result?;
                    _pass_retry_n += 1;
                    _pass_retry_bytes += chunk_bytes;
                    chunks_uploaded += 1;
                    upload_bytes += chunk_bytes;
                    // Do NOT fetch_add here: these bytes were already
                    // counted in Pass A. Retry is the same logical work.
                }
                let _ = (_pass_retry_n, _pass_retry_bytes);
            }
        }
        Ok((chunks_uploaded, upload_bytes))
    }

    /// Read every manifest of the push once and plan it (#253): the pieces
    /// the server lacks, each once across all versions and both stores (the
    /// local one and a re-chunk store), and how each goes up. One existence
    /// check covers the pieces and their difference bases, in batches.
    async fn plan_push(&self, sets: &[(&ObjectDatabase, &[Oid])]) -> Result<PushPlan> {
        use std::collections::hash_map::Entry;
        let mut pieces: HashMap<Oid, PlanPiece> = HashMap::new();
        let mut files: Vec<PlanFile> = Vec::new();
        let mut listed: HashSet<Oid> = HashSet::new();
        for (set, (odb, oids)) in sets.iter().enumerate() {
            for oid in oids.iter() {
                if !listed.insert(*oid) {
                    continue;
                }
                // #235: local work counts as progress.
                crate::client::note_progress();
                let Some(manifest) = odb.get_chunk_manifest(oid).await? else {
                    anyhow::bail!("No manifest found for chunked object {oid}");
                };
                for c in &manifest.chunks {
                    if let Entry::Vacant(e) = pieces.entry(c.id) {
                        let base = odb.local_chunk_delta_base(&c.id).await?;
                        e.insert(PlanPiece {
                            size: c.size as u64,
                            set,
                            base,
                        });
                    }
                }
                files.push(PlanFile {
                    oid: *oid,
                    manifest,
                    remaining: 0,
                });
            }
        }
        drop(listed);

        // One check: every piece, and every base that is not a piece itself.
        let bases: HashSet<Oid> = pieces
            .values()
            .filter_map(|p| p.base)
            .filter(|b| !pieces.contains_key(b))
            .collect();
        let ask: Vec<String> = pieces.keys().chain(bases.iter()).map(Oid::to_hex).collect();
        let absent: HashSet<Oid> = self
            .check_chunks_exist(&ask)
            .await?
            .iter()
            .filter_map(|h| Oid::from_hex(h).ok())
            .collect();
        drop(ask);
        pieces.retain(|id, _| absent.contains(id));
        // Bases outside the push that the server lacks too.
        let lost_bases: HashSet<Oid> = bases.into_iter().filter(|b| absent.contains(b)).collect();
        drop(absent);

        let (how, degraded, loops) = plan_sends(&pieces, &lost_bases);

        let mut waiters: HashMap<Oid, Vec<usize>> = HashMap::new();
        for (i, f) in files.iter_mut().enumerate() {
            let mut mine: HashSet<Oid> = HashSet::new();
            for c in &f.manifest.chunks {
                if pieces.contains_key(&c.id) && mine.insert(c.id) {
                    waiters.entry(c.id).or_default().push(i);
                }
            }
            f.remaining = mine.len();
        }
        Ok(PushPlan {
            missing: pieces,
            how,
            files,
            waiters,
            degraded,
            loops,
        })
    }

    /// Store the manifests of `ready` files, at most `concurrency` at once.
    async fn put_manifests(
        &self,
        plan: &PushPlan,
        ready: Vec<usize>,
        concurrency: usize,
    ) -> Result<()> {
        use futures::stream::StreamExt;
        let mut puts = futures::stream::iter(ready)
            .map(|i| {
                let f = &plan.files[i];
                async move {
                    let data = f
                        .manifest
                        .to_bytes()
                        .context("Failed to serialize manifest")?;
                    self.upload_manifest(&f.oid, data.into()).await?;
                    tracing::debug!(oid = %f.oid, "Manifest uploaded");
                    Ok::<(), anyhow::Error>(())
                }
            })
            .buffer_unordered(concurrency);
        while let Some(r) = puts.next().await {
            r?;
        }
        Ok(())
    }

    /// Upload the large files of a push (#253): one plan over every version,
    /// each missing piece sent once. Full pieces go first (packed together),
    /// then differences by level, each level's bases already stored. A
    /// manifest goes up as soon as all its pieces are in, so a cut push keeps
    /// its progress and the next push's check finds what landed.
    ///
    /// Returns `(pieces sent, wire bytes)`. `on_progress(done, total)` is in
    /// manifest bytes; total = the unique bytes to send.
    pub async fn upload_chunked_objects<F>(
        &self,
        odb: &ObjectDatabase,
        chunked_oids: &[Oid],
        on_progress: F,
    ) -> Result<(usize, u64)>
    where
        F: FnMut(u64, u64),
    {
        self.upload_chunked_sets(&[(odb, chunked_oids)], on_progress)
            .await
    }

    /// [`Self::upload_chunked_objects`] over several stores at once: the
    /// local store and, for a push that re-chunks, its temp store (#253: a
    /// piece both share goes once).
    pub(crate) async fn upload_chunked_sets<F>(
        &self,
        sets: &[(&ObjectDatabase, &[Oid])],
        mut on_progress: F,
    ) -> Result<(usize, u64)>
    where
        F: FnMut(u64, u64),
    {
        if sets.iter().all(|(_, oids)| oids.is_empty()) {
            return Ok((0, 0));
        }
        // Concurrency for piece and difference uploads. Default 32 measured
        // 37% faster than 16 on a 2-Mbps upstream to Azure West EU (561s ->
        // 353s for 150 MB cold push); c=64 regressed to 399s. Memory cost:
        // ~chunk_size × N peak buffered. Priority: env var override > config
        // override (`with_concurrent_uploads`) > internal default (32).
        let concurrent_uploads: usize = std::env::var("TAKEWHALE_UPLOAD_CONCURRENCY")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|n: &usize| *n > 0)
            .or(self.concurrent_uploads)
            .unwrap_or(32);
        on_progress(0, 0);
        let bench = crate::bench::maybe_start("upload", concurrent_uploads);

        let plan = self.plan_push(sets).await?;
        let total: u64 = plan.missing.values().map(|p| p.size).sum();
        tracing::info!(
            files = plan.files.len(),
            pieces = plan.missing.len(),
            bytes = total,
            "Uploading missing pieces"
        );
        if plan.degraded > 0 {
            tracing::warn!(
                count = plan.degraded,
                "Delta base neither on the server nor in this push; degrading to full-chunk upload"
            );
        }
        if plan.loops > 0 {
            tracing::debug!(
                count = plan.loops,
                "difference loop; sending one piece whole"
            );
        }
        let bytes_progress = Arc::new(AtomicU64::new(0));
        on_progress(0, total);

        let work = self.send_plan(
            sets,
            plan,
            concurrent_uploads,
            &bytes_progress,
            bench.as_ref(),
        );
        let mut work = std::pin::pin!(work);
        // Refresh the display every 500 ms even while nothing completes, so a
        // slow WAN push does not show 0 B/s for minutes.
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(500));
        ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let result = loop {
            tokio::select! {
                biased;
                r = &mut work => break r,
                _ = ticker.tick() => {
                    on_progress(bytes_progress.load(Ordering::Relaxed), total);
                }
            }
        };
        let (pieces, wire) = result?;
        let done = bytes_progress.load(Ordering::Relaxed);
        debug_assert!(
            done <= total,
            "bytes_progress overshot the unique bytes — unit mismatch or double-count regression"
        );
        on_progress(done, total);
        if let Some(b) = &bench {
            b.summary();
        }
        Ok((pieces as usize, wire))
    }

    /// Send what `plan` lists; see [`Self::upload_chunked_sets`].
    async fn send_plan(
        &self,
        sets: &[(&ObjectDatabase, &[Oid])],
        mut plan: PushPlan,
        concurrent_uploads: usize,
        bytes_progress: &Arc<AtomicU64>,
        bench: Option<&Arc<crate::bench::BenchSession>>,
    ) -> Result<(u32, u64)> {
        use futures::stream::StreamExt;
        let mut sent: u32 = 0;
        let mut wire: u64 = 0;

        // Files whose pieces are all on the server already.
        let ready: Vec<usize> = (0..plan.files.len())
            .filter(|i| plan.files[*i].remaining == 0)
            .collect();
        self.put_manifests(&plan, ready, concurrent_uploads).await?;

        // ── Full pieces, packed across all versions of each store ──────────
        let cloud_packs = std::env::var("TAKEWHALE_CLOUD_PACKS")
            .as_deref()
            .unwrap_or("1")
            != "0";
        for (set, (odb, _)) in sets.iter().enumerate() {
            let full = plan.in_file_order(|p, how| p.set == set && how == How::Full);
            if full.is_empty() {
                continue;
            }
            let sizes: HashMap<Oid, u64> =
                full.iter().map(|id| (*id, plan.missing[id].size)).collect();
            let mut landed: Vec<Oid> = Vec::new();
            let mut landed_wire: u64 = 0;
            if cloud_packs {
                let mut on_landed = |ids: &[Oid], pack_bytes: u64| {
                    landed.extend_from_slice(ids);
                    landed_wire += pack_bytes;
                };
                match self
                    .push_full_chunks_via_packs(
                        &full,
                        odb,
                        &sizes,
                        bytes_progress,
                        bench,
                        &mut on_landed,
                    )
                    .await
                {
                    Ok((n, b)) => {
                        sent += n;
                        wire += b;
                    }
                    Err(e) => {
                        // `?e` not `%e`: `%` renders only the outermost anyhow
                        // context, and the status code that explains the
                        // failure would be lost.
                        tracing::warn!(
                            err = ?e,
                            "pack push FAILED after retries; the pieces of the failed \
                             pack(s) go by the per-chunk upload path, which is materially \
                             slower (measured ~9x on 20260821-ga11); the error above is why"
                        );
                        // The pack phase rolled back its credits on error;
                        // credit what landed, the per-piece path credits the rest.
                        let landed_bytes: u64 = landed.iter().filter_map(|id| sizes.get(id)).sum();
                        bytes_progress.fetch_add(landed_bytes, Ordering::Relaxed);
                        sent += landed.len() as u32;
                        wire += landed_wire;
                    }
                }
            }
            let landed_set: HashSet<Oid> = landed.iter().copied().collect();
            let rest: Vec<Oid> = full
                .iter()
                .filter(|id| !landed_set.contains(id))
                .copied()
                .collect();
            drop(landed_set);
            if !rest.is_empty() {
                let (n, b) = self
                    .upload_full_pieces_one_by_one(
                        &rest,
                        odb,
                        concurrent_uploads,
                        &sizes,
                        bytes_progress,
                    )
                    .await?;
                sent += n;
                wire += b;
            }

            // Optional strong verify: decompress + BLAKE3 every chunk server-side.
            // Gated by TAKEWHALE_STRONG_VERIFY=1; endpoint unavailability is non-fatal.
            // Runs in pack mode too — the server consults the pack index on a
            // loose miss, so packed chunks are pack-valid to verify.
            if std::env::var("TAKEWHALE_STRONG_VERIFY").as_deref() == Ok("1") {
                let hexes: Vec<String> = full.iter().map(|c| c.to_hex()).collect();
                tracing::debug!(count = hexes.len(), "Running strong chunk integrity verify");
                match self.strong_verify_chunks(&hexes, false).await {
                    Ok(invalid) if !invalid.is_empty() => {
                        anyhow::bail!(
                            "Strong verify found {} chunk(s) with corrupted content: {:?}",
                            invalid.len(),
                            &invalid[..invalid.len().min(5)]
                        );
                    }
                    Ok(_) => tracing::debug!("Strong verify passed"),
                    Err(e) => {
                        tracing::warn!(err = %e, "Strong verify endpoint unavailable; skipping")
                    }
                }
            }
            let ready = plan.landed(&full);
            self.put_manifests(&plan, ready, concurrent_uploads).await?;
        }

        // ── Differences, level by level: each level's bases are stored ─────
        // The payload is read only when it is sent, never cached.
        let top = plan
            .how
            .values()
            .filter_map(|h| match h {
                How::Delta(l) => Some(*l),
                How::Full => None,
            })
            .max()
            .unwrap_or(0);
        for level in 1..=top {
            let ids = plan.in_file_order(|_, how| how == How::Delta(level));
            let t = std::time::Instant::now();
            let mut waiting: Vec<(Oid, Oid, bytes::Bytes)> = Vec::new();
            let mut placed: Vec<(Oid, u64)> = Vec::new();
            {
                let plan = &plan;
                let mut stream = futures::stream::iter(ids.iter().copied())
                    .map(|id| async move {
                        // #235: local work counts as progress.
                        crate::client::note_progress();
                        let piece = &plan.missing[&id];
                        let odb = sets[piece.set].0;
                        let Some((base, payload)) = odb.get_local_chunk_delta_raw(&id).await?
                        else {
                            anyhow::bail!(
                                "piece {id} is no longer stored as a difference here; push again"
                            );
                        };
                        anyhow::ensure!(
                            Some(base) == piece.base,
                            "piece {id} changed its difference base during the push; push again"
                        );
                        let payload: bytes::Bytes = payload.into();
                        let stored = self.upload_chunk_delta(&id, &base, payload.clone()).await?;
                        Ok::<_, anyhow::Error>((id, base, payload, stored))
                    })
                    .buffer_unordered(concurrent_uploads);
                while let Some(result) = stream.next().await {
                    let (id, base, payload, stored) = result?;
                    if stored {
                        placed.push((id, payload.len() as u64));
                    } else {
                        waiting.push((id, base, payload));
                    }
                }
            }
            placed.extend(self.upload_waiting_deltas(waiting).await?);
            let (mut n, mut b) = (0u64, 0u64);
            for (id, bytes) in &placed {
                n += 1;
                b += bytes;
                // Manifest size, the unit of the total.
                bytes_progress.fetch_add(plan.missing[id].size, Ordering::Relaxed);
            }
            sent += n as u32;
            wire += b;
            if let Some(bench) = bench {
                bench.record_batch(n, b, t.elapsed());
            }
            let ready = plan.landed(&ids);
            self.put_manifests(&plan, ready, concurrent_uploads).await?;
        }

        let waiting = plan.files.iter().filter(|f| f.remaining > 0).count();
        anyhow::ensure!(
            waiting == 0,
            "{waiting} large file(s) still wait for pieces after the push; nothing was \
             stored for them"
        );
        Ok((sent, wire))
    }

    /// Force-heal remote chunk storage (BUG-RM-3: one corrupt chunk object
    /// permanently bricks a remote, because push dedup and pack-index checks
    /// both treat "server already has it" as sufficient and never re-check
    /// content).
    ///
    /// Walks the FULL object closure reachable from `commit_oids` — no
    /// "have" diffing against the remote's current refs, since a poisoned
    /// chunk is by definition one the server already believes it has (that's
    /// exactly what makes it invisible to ordinary push). Every chunk id
    /// referenced by any chunked blob in the closure is strong-verified via
    /// `POST /chunks/verify-integrity` (BLAKE3 re-hash, always run — never
    /// gated behind `TAKEWHALE_STRONG_VERIFY`). Any chunk the server reports
    /// invalid is re-uploaded unconditionally via `PUT /chunks/:id`, which
    /// the server always overwrites with no existence check (see
    /// `takewhale-server::handlers::chunks::upload_chunk`) — so this bypasses
    /// the "already present" dedup that `/chunks/check` and the pack index
    /// would otherwise apply.
    pub async fn repair_remote(
        &self,
        odb: &ObjectDatabase,
        commit_oids: Vec<Oid>,
    ) -> Result<RepairReport> {
        if commit_oids.is_empty() {
            return Ok(RepairReport::default());
        }

        let objects = self
            .collect_reachable_objects(odb, commit_oids, Vec::new())
            .await?;

        let mut chunk_hexes: Vec<String> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for (oid, obj_type) in &objects {
            if *obj_type == ObjectType::Blob
                && odb.is_chunked(oid).await.unwrap_or(false)
                && let Some(manifest) = odb.get_chunk_manifest(oid).await?
            {
                for c in &manifest.chunks {
                    let hex = c.id.to_hex();
                    if seen.insert(hex.clone()) {
                        chunk_hexes.push(hex);
                    }
                }
            }
        }

        let mut repaired = 0usize;
        let mut unrepairable = Vec::new();
        let mut reuploaded: Vec<String> = Vec::new();

        // Phase 1: whole objects (commits/trees/un-chunked blobs). The chunk
        // walk below never sees these — CHK20's poisoned blob was one.
        let object_hexes: Vec<String> = objects.iter().map(|(oid, _)| oid.to_hex()).collect();
        let invalid_objects = self.strong_verify_objects(&object_hexes, true).await?;
        if !invalid_objects.is_empty() {
            let invalid_set: HashSet<&str> = invalid_objects.iter().map(|s| s.as_str()).collect();
            let mut to_reupload: Vec<(Oid, ObjectType)> = Vec::new();
            let mut sent = invalid_objects.clone();
            for (oid, obj_type) in &objects {
                let hex = oid.to_hex();
                if !invalid_set.contains(hex.as_str()) {
                    continue;
                }
                // One object this computer cannot read must not stop the
                // repair of the others. A chunked file is healed by its chunks.
                if !odb.is_chunked(oid).await.unwrap_or(false)
                    && odb
                        .stream_object_to(oid, &mut tokio::io::sink())
                        .await
                        .is_err()
                {
                    sent.retain(|h| *h != hex);
                    unrepairable.push(hex);
                    continue;
                }
                to_reupload.push((*oid, *obj_type));
            }
            let (rest, _, _) = self.sort_objects(odb, to_reupload, false).await?;
            let total = rest.len();
            if let Err(e) = self.send_packs(odb, rest, total, false, &|_| {}).await {
                // A fault on this computer ends the command with its own
                // message; only a failed upload lets the repair go on.
                let upload_failed = e
                    .chain()
                    .any(|c| c.is::<crate::http_error::HttpError>() || c.is::<reqwest::Error>());
                if !upload_failed {
                    return Err(e);
                }
                tracing::warn!(error = %format!("{e:#}"), "repair upload failed");
            }
            // The second check below says what arrived, packs before a failed
            // one included.
            reuploaded = sent;
        }

        if !chunk_hexes.is_empty() {
            let invalid = self.strong_verify_chunks(&chunk_hexes, true).await?;
            let (_, bad) = self
                .reupload_chunks(invalid.clone(), |oid| async move {
                    odb.get_compressed_chunk(&oid).await
                })
                .await;
            let sent: Vec<String> = invalid.into_iter().filter(|h| !bad.contains(h)).collect();
            unrepairable.extend(bad);
            if !sent.is_empty() {
                // The server skips what it kept, so only a second check says
                // whether the upload replaced anything.
                let still = self.strong_verify_chunks(&sent, false).await?;
                repaired += sent.len().saturating_sub(still.len());
                unrepairable.extend(still);
            }
        }

        // Objects last: a large file is whole again only once its chunks are.
        if !reuploaded.is_empty() {
            let still = self.strong_verify_objects(&reuploaded, false).await?;
            repaired += reuploaded.len().saturating_sub(still.len());
            unrepairable.extend(still);
        }
        let verified = object_hexes.len() + chunk_hexes.len();

        Ok(RepairReport {
            verified,
            repaired,
            unrepairable,
        })
    }

    /// Re-upload each chunk in `invalid` for [`Self::repair_remote`], loading
    /// one chunk at a time with `load` so only one is held in memory.
    /// Returns how many were stored and the ids that were not. Once one PUT
    /// gives up on a transport error or a 502/503/504, the rest are reported
    /// unrepairable without being loaded or sent.
    pub(crate) async fn reupload_chunks<F, Fut>(
        &self,
        invalid: Vec<String>,
        load: F,
    ) -> (usize, Vec<String>)
    where
        F: Fn(Oid) -> Fut,
        Fut: std::future::Future<Output = anyhow::Result<Vec<u8>>>,
    {
        let (mut repaired, mut unrepairable) = (0usize, Vec::new());
        // Set once a PUT gives up with the server unreachable or unavailable:
        // each later PUT would wait out its own retry budget for the same answer.
        let mut server_down = false;
        for hex in invalid {
            if server_down {
                unrepairable.push(hex);
                continue;
            }
            let Ok(oid) = Oid::from_hex(&hex) else {
                unrepairable.push(hex);
                continue;
            };
            let Ok(data) = load(oid).await else {
                unrepairable.push(hex);
                continue;
            };
            let url = format!("{}/chunks/{}", self.base_url, hex);
            // Same retrying PUT as a push, so one dropped connection does not
            // leave a repairable chunk marked unrepairable.
            match crate::client::put_chunk(&self.client, &url, &bytes::Bytes::from(data)).await {
                Ok(r) if r.status().is_success() => repaired += 1,
                // 502/503/504 left after put_chunk's retries: the server or its
                // storage is unavailable. Anything else (a 400 for a rejected
                // body, a 500 for one failed write) is about this chunk only.
                Ok(r) if !matches!(r.status().as_u16(), 502..=504) => unrepairable.push(hex),
                _ => {
                    server_down = true;
                    unrepairable.push(hex);
                }
            }
        }
        (repaired, unrepairable)
    }
}

/// Detect an object's type by reading it and trying each deserializer in
/// turn (Commit, Tree, Tag; else Blob) — same ordering rationale as
/// `takewhale_versioning::reachability`'s sniff chain. Falls back to
/// `ObjectType::Commit` if the object can't be read at all, matching this
/// module's pre-existing behavior for stale/unknown "have" OIDs from the
/// remote (an over-broad guess here only means the traversal below reads
/// the object and finds it truly isn't a commit, not a correctness issue).
async fn detect_object_type(odb: &ObjectDatabase, oid: &Oid) -> ObjectType {
    let Ok(obj_data) = odb.read(oid).await else {
        return ObjectType::Commit;
    };
    if Commit::deserialize(&obj_data).is_ok() {
        ObjectType::Commit
    } else if Tree::deserialize(&obj_data).is_ok() {
        ObjectType::Tree
    } else if Tag::deserialize(&obj_data).is_ok() {
        ObjectType::Tag
    } else {
        ObjectType::Blob
    }
}

#[cfg(test)]
mod tests {
    use super::put_landed;

    /// A write-once presigned PUT answers 412 when the object is already stored
    /// (a retry after a lost response): the bytes are the same, so it counts.
    #[test]
    fn a_412_means_the_object_is_already_there() {
        let none = reqwest::header::HeaderMap::new();
        assert!(put_landed(reqwest::StatusCode::OK, &none));
        assert!(put_landed(reqwest::StatusCode::PRECONDITION_FAILED, &none));
        assert!(!put_landed(reqwest::StatusCode::FORBIDDEN, &none));
        assert!(!put_landed(reqwest::StatusCode::CONFLICT, &none));
        assert!(!put_landed(
            reqwest::StatusCode::INTERNAL_SERVER_ERROR,
            &none
        ));
    }

    /// Azure answers a write-once PUT to an existing blob with 409 plus
    /// `x-ms-error-code: BlobAlreadyExists`; a bare 409 (S3
    /// ConditionalRequestConflict) or another Azure 409 stays an error.
    #[test]
    fn azure_blob_already_exists_409_is_landed() {
        let mut h = reqwest::header::HeaderMap::new();
        h.insert("x-ms-error-code", "BlobAlreadyExists".parse().unwrap());
        assert!(put_landed(reqwest::StatusCode::CONFLICT, &h));
        h.insert("x-ms-error-code", "ContainerBeingDeleted".parse().unwrap());
        assert!(!put_landed(reqwest::StatusCode::CONFLICT, &h));
        let mut h = reqwest::header::HeaderMap::new();
        h.insert("x-ms-error-code", "BlobAlreadyExists".parse().unwrap());
        assert!(!put_landed(reqwest::StatusCode::INTERNAL_SERVER_ERROR, &h));
    }
}

/// #131 pass 2: content-addressed PUTs and the (idempotent) escrow PUT survive
/// a dropped connection.
#[cfg(test)]
mod put_retry_tests {
    use super::ProtocolClient;
    use crate::client::get_retry_tests::drop_then;
    use std::sync::atomic::Ordering;
    use takewhale_versioning::Oid;

    /// #131 review: repair re-uploads go through the retrying PUT, so one
    /// dropped connection does not mark a repairable chunk unrepairable.
    #[tokio::test]
    async fn repair_reupload_retries_a_dropped_connection() {
        crate::ensure_crypto_provider();
        let (base, seen) = drop_then("200 OK", b"").await;
        let ids = vec![Oid::hash(b"a").to_hex(), Oid::hash(b"b").to_hex()];
        let (repaired, bad) = ProtocolClient::new(base)
            .reupload_chunks(ids, |_| async { Ok(b"chunk".to_vec()) })
            .await;
        assert_eq!((repaired, bad.len()), (2, 0));
        assert_eq!(
            seen.load(Ordering::SeqCst),
            3,
            "first PUT dropped, then retried"
        );
    }

    /// #131 review: once a re-upload fails with the server unreachable after
    /// its retries, the rest are not tried (each would wait out its own retry
    /// budget) and are not even loaded from disk.
    #[tokio::test]
    async fn repair_reupload_stops_once_the_server_is_unreachable() {
        crate::ensure_crypto_provider();
        let ids: Vec<String> = [b"a", b"b", b"c"]
            .iter()
            .map(|b| Oid::hash(*b).to_hex())
            .collect();
        let loads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = std::sync::Arc::clone(&loads);
        // An unbuildable base URL fails at once, standing in for a server that
        // stays down for the whole retry budget.
        let (repaired, bad) = ProtocolClient::new("http://127.0.0.1:99999".to_string())
            .reupload_chunks(ids.clone(), move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                async { Ok(b"chunk".to_vec()) }
            })
            .await;
        assert_eq!(repaired, 0);
        assert_eq!(bad, ids, "every chunk is reported unrepairable");
        assert_eq!(
            loads.load(Ordering::SeqCst),
            1,
            "stop after the first unreachable PUT"
        );
    }

    fn three_ids() -> Vec<String> {
        [b"a", b"b", b"c"]
            .iter()
            .map(|b| Oid::hash(*b).to_hex())
            .collect()
    }

    /// A rejected body (400) or one storage error (500) is about that chunk:
    /// mark it and repair the rest.
    #[tokio::test]
    async fn repair_reupload_goes_on_after_a_400_or_a_500() {
        use crate::client::send_control_tests::{Step, scripted};
        for status in ["400 Bad Request", "500 Internal Server Error"] {
            let ids = three_ids();
            let (url, seen) =
                scripted(vec![Step::Reply(status, ""), Step::Reply("200 OK", "")]).await;
            let (repaired, bad) = ProtocolClient::new(url)
                .reupload_chunks(ids.clone(), |_| async { Ok(b"chunk".to_vec()) })
                .await;
            assert_eq!((repaired, bad), (2, vec![ids[0].clone()]), "{status}");
            assert_eq!(seen.lock().unwrap().len(), 3, "{status}");
        }
    }

    /// A 503 that the retries could not get past means the server's storage is
    /// unavailable: stop, and do not load the remaining chunks.
    #[tokio::test]
    async fn repair_reupload_stops_on_a_503() {
        use crate::client::send_control_tests::{Step, scripted};
        let ids = three_ids();
        let (url, seen) = scripted(vec![Step::Reply("503 Service Unavailable", "")]).await;
        let loads = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counted = std::sync::Arc::clone(&loads);
        let (repaired, bad) = ProtocolClient::new(url)
            .reupload_chunks(ids.clone(), move |_| {
                counted.fetch_add(1, Ordering::SeqCst);
                async { Ok(b"chunk".to_vec()) }
            })
            .await;
        assert_eq!((repaired, bad), (0, ids));
        assert_eq!(loads.load(Ordering::SeqCst), 1);
        assert_eq!(seen.lock().unwrap().len(), 1);
    }

    /// A chunk that cannot be read locally, or an id that is not hex, is
    /// marked and the rest are still repaired.
    #[tokio::test]
    async fn repair_reupload_skips_bad_ids_and_unreadable_chunks() {
        crate::ensure_crypto_provider();
        let (base, _seen) = drop_then("200 OK", b"").await;
        let ids = vec![
            "not-hex".to_string(),
            Oid::hash(b"gone").to_hex(),
            Oid::hash(b"ok").to_hex(),
        ];
        let gone = Oid::hash(b"gone");
        let (repaired, bad) = ProtocolClient::new(base)
            .reupload_chunks(ids.clone(), move |oid| async move {
                if oid == gone {
                    anyhow::bail!("missing locally")
                }
                Ok(b"chunk".to_vec())
            })
            .await;
        assert_eq!((repaired, bad), (1, vec![ids[0].clone(), ids[1].clone()]));
    }

    #[tokio::test]
    async fn chunk_put_retries_a_dropped_connection() {
        crate::ensure_crypto_provider();
        let (base, seen) = drop_then("200 OK", b"").await;
        let client = reqwest::Client::new();
        let data = bytes::Bytes::from_static(b"chunk");
        let resp = crate::client::put_chunk(&client, &format!("{base}/chunks/ab"), &data)
            .await
            .expect("retried");
        assert!(resp.status().is_success());
        assert_eq!(seen.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn chunk_delta_put_retries_a_dropped_connection() {
        let (base, seen) = drop_then("201 Created", b"").await;
        let stored = ProtocolClient::new(base)
            .upload_chunk_delta(
                &Oid::hash(b"c"),
                &Oid::hash(b"b"),
                bytes::Bytes::from_static(b"delta"),
            )
            .await
            .expect("retried");
        assert!(stored);
        assert_eq!(seen.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn manifest_put_retries_a_dropped_connection() {
        let (base, seen) = drop_then("200 OK", b"").await;
        ProtocolClient::new(base)
            .upload_manifest(&Oid::hash(b"m"), bytes::Bytes::from_static(b"manifest"))
            .await
            .expect("retried");
        assert_eq!(seen.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn encryption_key_put_retries_a_dropped_connection() {
        crate::ensure_crypto_provider();
        let (base, seen) = drop_then("204 No Content", b"").await;
        ProtocolClient::new(base)
            .put_encryption_key(&[7u8; 32])
            .await
            .expect("retried");
        assert_eq!(seen.load(Ordering::SeqCst), 2);
    }
}

/// One piece a push must send (#253).
struct PlanPiece {
    /// Manifest (uncompressed) size: the progress unit.
    size: u64,
    /// Index of the store (`sets`) that holds it.
    set: usize,
    /// Its local difference base, when it is stored as a difference here.
    base: Option<Oid>,
}

/// How a missing piece goes up.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum How {
    Full,
    /// A difference. Level 1: its base is on the server or sent full;
    /// level n: its base is a difference of level n - 1.
    Delta(u32),
}

/// One large file of a push: its manifest goes up once `remaining`, the
/// count of its missing pieces not yet stored, is 0.
struct PlanFile {
    oid: Oid,
    manifest: ChunkManifest,
    remaining: usize,
}

/// The whole push of the large files, planned once (#253).
struct PushPlan {
    /// Pieces the server lacks, each once.
    missing: HashMap<Oid, PlanPiece>,
    /// How each missing piece goes up.
    how: HashMap<Oid, How>,
    files: Vec<PlanFile>,
    /// Missing piece -> files that wait for it.
    waiters: HashMap<Oid, Vec<usize>>,
    /// Differences sent whole: base neither on the server nor in the push.
    degraded: usize,
    /// Differences sent whole to break a loop.
    loops: usize,
}

impl PushPlan {
    /// Missing pieces that `pick` selects, in the order their files list
    /// them (so a pack holds the pieces of few files), each once.
    fn in_file_order(&self, pick: impl Fn(&PlanPiece, How) -> bool) -> Vec<Oid> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        for f in &self.files {
            for c in &f.manifest.chunks {
                if let (Some(p), Some(h)) = (self.missing.get(&c.id), self.how.get(&c.id))
                    && pick(p, *h)
                    && seen.insert(c.id)
                {
                    out.push(c.id);
                }
            }
        }
        out
    }

    /// Note `ids` as stored; returns the files that no longer wait.
    fn landed(&mut self, ids: &[Oid]) -> Vec<usize> {
        let mut ready = Vec::new();
        for id in ids {
            for i in self.waiters.remove(id).unwrap_or_default() {
                let f = &mut self.files[i];
                f.remaining -= 1;
                if f.remaining == 0 {
                    ready.push(i);
                }
            }
        }
        ready
    }
}

/// Decide how each missing piece goes up (#253). A piece stored whole
/// locally goes full. A difference goes as a difference when its chain of
/// bases, inside the push, ends on the server or at a piece sent full; its
/// level is its distance from that end. When the chain ends at a base that
/// is neither on the server nor in the push, the last member goes full and
/// the rest stay differences; a loop sends the piece that closes it full.
/// Returns `(how, degraded, loops)`.
fn plan_sends(
    missing: &HashMap<Oid, PlanPiece>,
    lost_bases: &HashSet<Oid>,
) -> (HashMap<Oid, How>, usize, usize) {
    let mut how: HashMap<Oid, How> = HashMap::with_capacity(missing.len());
    let (mut degraded, mut loops) = (0, 0);
    let mut order: Vec<Oid> = missing.keys().copied().collect();
    order.sort_unstable();
    for start in order {
        // Each pass either settles `start` or sends one more piece full.
        while !how.contains_key(&start) {
            let mut path: Vec<Oid> = Vec::new();
            let mut on_path: HashSet<Oid> = HashSet::new();
            let mut cur = start;
            // Ok(level of the end), or Err(piece to send full, is a loop).
            let end: std::result::Result<u32, (Oid, bool)> = loop {
                if let Some(h) = how.get(&cur) {
                    break Ok(match h {
                        How::Full => 0,
                        How::Delta(l) => *l,
                    });
                }
                match missing.get(&cur) {
                    // Not missing: on the server, unless it is a lost base.
                    None if lost_bases.contains(&cur) => {
                        break Err((*path.last().expect("start is a missing piece"), false));
                    }
                    None => break Ok(0),
                    Some(PlanPiece { base: None, .. }) => {
                        how.insert(cur, How::Full);
                        break Ok(0);
                    }
                    Some(PlanPiece { base: Some(b), .. }) => {
                        if !on_path.insert(cur) {
                            break Err((cur, true));
                        }
                        path.push(cur);
                        cur = *b;
                    }
                }
            };
            match end {
                Ok(mut level) => {
                    for id in path.iter().rev() {
                        level += 1;
                        how.insert(*id, How::Delta(level));
                    }
                }
                Err((id, is_loop)) => {
                    how.insert(id, How::Full);
                    if is_loop {
                        loops += 1;
                    } else {
                        degraded += 1;
                    }
                }
            }
        }
    }
    (how, degraded, loops)
}

#[cfg(test)]
mod plan_tests {
    use super::*;

    fn id(n: u8) -> Oid {
        Oid::hash(&[n])
    }

    fn piece(base: Option<u8>) -> PlanPiece {
        PlanPiece {
            size: 1,
            set: 0,
            base: base.map(id),
        }
    }

    fn plan(list: &[(u8, Option<u8>)], lost: &[u8]) -> (HashMap<Oid, How>, usize, usize) {
        let missing = list.iter().map(|(n, b)| (id(*n), piece(*b))).collect();
        let lost = lost.iter().map(|n| id(*n)).collect();
        plan_sends(&missing, &lost)
    }

    /// A chain inside the push goes in levels: its base first.
    #[test]
    fn a_chain_in_the_push_goes_base_first() {
        // 1 full; 2 -> 1; 3 -> 2; 4 -> 9 (on the server).
        let (how, degraded, loops) =
            plan(&[(1, None), (2, Some(1)), (3, Some(2)), (4, Some(9))], &[]);
        assert_eq!(how[&id(1)], How::Full);
        assert_eq!(how[&id(2)], How::Delta(1));
        assert_eq!(how[&id(3)], How::Delta(2));
        assert_eq!(how[&id(4)], How::Delta(1));
        assert_eq!((degraded, loops), (0, 0));
    }

    /// Q10: a chain that ends at a base nobody has: its last member goes
    /// full, the rest stay differences.
    #[test]
    fn a_chain_to_a_lost_base_sends_only_its_last_member_full() {
        // 3 -> 2 -> 8 (neither on the server nor in the push).
        let (how, degraded, _) = plan(&[(2, Some(8)), (3, Some(2))], &[8]);
        assert_eq!(how[&id(2)], How::Full);
        assert_eq!(how[&id(3)], How::Delta(1));
        assert_eq!(degraded, 1);
    }

    /// A loop sends one piece full and the rest as differences on it.
    #[test]
    fn a_loop_sends_one_piece_full() {
        let (how, degraded, loops) = plan(&[(1, Some(2)), (2, Some(3)), (3, Some(1))], &[]);
        let full: Vec<_> = how.values().filter(|h| **h == How::Full).collect();
        assert_eq!(full.len(), 1);
        assert_eq!((degraded, loops), (0, 1));
        let mut levels: Vec<_> = how
            .values()
            .filter_map(|h| match h {
                How::Delta(l) => Some(*l),
                How::Full => None,
            })
            .collect();
        levels.sort_unstable();
        assert_eq!(levels, vec![1, 2]);
    }
}
