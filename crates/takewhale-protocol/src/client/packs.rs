// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

use super::*;

/// Result of one concurrent pack upload, carried back through the in-flight
/// queue. A struct rather than a wide tuple because every field feeds a
/// different consumer: progress accounting, `[bench]`, and error rollback.
struct PackUploadOutcome {
    result: Result<()>,
    /// Whether the bytes went out over a presigned PUT rather than the proxy.
    presigned_direct: bool,
    /// Compressed bytes that actually crossed the wire.
    pack_bytes: u64,
    /// Manifest (uncompressed) bytes, the progress-bar numerator's unit.
    manifest_bytes: u64,
    /// Chunks bundled into this pack.
    chunks: u64,
    /// Their ids, handed to `on_landed` once the pack is registered (#253).
    ids: Vec<Oid>,
    /// Wall time for upload + register.
    elapsed: std::time::Duration,
}

/// Decide what the pack phase reports, given how far it got.
///
/// Extracted from `push_full_chunks_via_packs` so the one invariant that keeps a
/// partial pack failure from becoming DATA LOSS can be tested directly.
///
/// Reporting Ok because "most packs landed" would tell the caller the pack
/// path succeeded while the failed pack's chunks are uploaded NOWHERE. Any pack
/// failure must therefore surface as Err, no matter how many packs succeeded -
/// the caller (`push.rs` `send_plan`, #253) then sends by the per-chunk path
/// every chunk that `on_landed` did not report.
fn finish_pack_phase(
    chunks_done: u32,
    bytes_done: u64,
    pack_failure: Option<anyhow::Error>,
    outcome: Result<()>,
) -> Result<(u32, u64)> {
    outcome?;
    match pack_failure {
        Some(e) => Err(e),
        None => Ok((chunks_done, bytes_done)),
    }
}

#[cfg(test)]
mod pack_phase_tests {
    use super::finish_pack_phase;

    #[test]
    fn a_partial_pack_failure_is_reported_as_failure_not_partial_success() {
        // The trap this exists to guard. Before 20260821, one failed pack aborted
        // every queued pack; now they keep uploading, which makes "lots of packs
        // succeeded AND one failed" a reachable state for the first time.
        //
        // The tempting implementation returns Ok((chunks_done, bytes_done)) here
        // because real work got done. That sets pack_pushed = true in push.rs,
        // skips the per-chunk fallback, and silently drops the failed pack's
        // chunks - a push reporting success with data missing.
        let out = finish_pack_phase(
            9_999,
            8_888,
            Some(anyhow::anyhow!("pack 7 of 32 exhausted its retry budget")),
            Ok(()),
        );
        assert!(
            out.is_err(),
            "a pack failure must surface as Err even when other packs succeeded; \
             returning Ok skips the caller's fallback and loses that pack's chunks"
        );
    }

    #[test]
    fn a_clean_pack_phase_reports_its_totals() {
        // The other half: without this, "always Err" would pass the test above
        // while disabling the fast path entirely.
        let out = finish_pack_phase(42, 1024, None, Ok(())).expect("clean phase must be Ok");
        assert_eq!(
            out,
            (42, 1024),
            "a clean phase must report what it uploaded"
        );
    }

    #[test]
    fn a_hard_error_still_wins_over_the_totals() {
        let out = finish_pack_phase(5, 5, None, Err(anyhow::anyhow!("odb read failed")));
        assert!(
            out.is_err(),
            "an error from the build/upload loop must propagate"
        );
    }
}

impl ProtocolClient {
    // -----------------------------------------------------------------------
    // F4: Pack-mode push — bundle full chunks into cloud packs
    // -----------------------------------------------------------------------

    /// Bundle `full_chunks` into cloud packs and upload each via presigned PUT.
    /// Returns `(chunks_uploaded, bytes_uploaded)`.
    ///
    /// #253: `on_landed` gets the ids and wire bytes of each pack once it is
    /// registered, so a caller can store the manifests those pieces complete,
    /// count what was sent, and after an `Err` send only the pieces that never
    /// landed.
    #[allow(clippy::type_complexity)]
    pub(crate) async fn push_full_chunks_via_packs(
        &self,
        full_chunks: &[Oid],
        odb: &ObjectDatabase,
        chunk_manifest_sizes: &std::collections::HashMap<Oid, u64>,
        bytes_progress: &Arc<AtomicU64>,
        bench: Option<&Arc<crate::bench::BenchSession>>,
        on_landed: &mut (dyn FnMut(&[Oid], u64) + Send),
    ) -> Result<(u32, u64)> {
        use crate::pack_builder::{PackBuilder, upload_and_register};
        use futures::stream::{FuturesUnordered, StreamExt};

        // A pack being uploaded can be read fully into RAM (the single-PUT
        // path, which is what a server without presigned multipart takes), so
        // uploads are bounded by BYTES: `PACK_UPLOAD_BUDGET_MIB` of packs at
        // once, for all files of this process together (N9). A pack takes one
        // permit per MiB, at most the whole budget, so a pack larger than the
        // budget still goes, alone. This count is an upper bound on the packs
        // at once on top of that; =1 restores sequential uploads.
        //
        // #253: a count alone let 8 x 64 MiB packs be read at once (EXR push
        // peaked at 595 MB against 231-244 MB before), because every full
        // piece now goes in packs. 192 MiB was picked by measuring: it keeps
        // EXR push at 186 MB (under the old 231-244) and brings its loopback
        // push from 3.7 s (128 MiB) to 2.9 s; 512 MiB went back to 492 MB.
        //
        // ST-4: bounded above as well as below. 64 is already far past the
        // point where more concurrency buys throughput on a WAN-bound link.
        const MAX_PACK_UPLOAD_CONCURRENCY: usize = 64;
        const PACK_UPLOAD_BUDGET_MIB: u32 = 192;
        const MIB: u64 = 1024 * 1024;
        let pack_upload_concurrency: usize = std::env::var("TAKEWHALE_PACK_UPLOAD_CONCURRENCY")
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|&n| n > 0)
            .map(|n: usize| n.min(MAX_PACK_UPLOAD_CONCURRENCY))
            .unwrap_or(8);

        // N9: one limit for every file of this process, sized on first use:
        // packs at once, and MiB of packs at once.
        static PACK_UPLOADS: std::sync::OnceLock<tokio::sync::Semaphore> =
            std::sync::OnceLock::new();
        static PACK_UPLOAD_MIB: tokio::sync::Semaphore =
            tokio::sync::Semaphore::const_new(PACK_UPLOAD_BUDGET_MIB as usize);
        let uploads =
            PACK_UPLOADS.get_or_init(|| tokio::sync::Semaphore::new(pack_upload_concurrency));
        let upload_mib = &PACK_UPLOAD_MIB;
        // Permits one pack takes: its size in whole MiB, 1 to the budget.
        let mib_of = |len: u64| -> u32 {
            len.div_ceil(MIB)
                .clamp(1, u64::from(PACK_UPLOAD_BUDGET_MIB)) as u32
        };
        // MiB of the packs in `inflight` (queued or uploading).
        let mut inflight_mib: u32 = 0;

        let temp_dir = tempfile::TempDir::new().context("create pack temp dir")?;
        let mut builder = PackBuilder::new(temp_dir.path());

        // The bound scales with the pack, because the cost does. A pack BODY is
        // bounded, but the time to upload it is not: it is (pack size / share of
        // the link), and packs upload concurrently, so each one's share shrinks
        // as fan-out grows.
        //
        // Measured in 20260821-s5check. Azure moved 2048 MB in 2072s — ~1 MB/s
        // aggregate — and a 64 MB pack's wall time blew past the 300s ceiling
        // while it was still PROGRESSING. Only the 2 packs that got through
        // early survived; the other 30 were killed mid-flight and the push fell
        // back to the per-chunk path at 0.99 MB/s:
        //
        //   [azure] packsOffered=32 packsCompleted=2 perChunkProxyPUTs=724
        //   cause: "operation timed out" (x3 across azure+aws, x0 HTTP statuses)
        //
        // DROPPING `.timeout()` DID NOT FIX THAT, and this comment used to claim
        // it had. The shared builder's read_timeout took over as the ceiling: it
        // bounds the gap between bytes RECEIVED, and an upload receives nothing
        // until the body completes, so it never resets and lands on the same
        // 300s wall. The same drill reproduced it a fortnight later — azure
        // 6/32, and four packs dying at EXACTLY 300.0s within one second of each
        // other, which is a start-time deadline and not four independent stalls.
        // Raising ONLY that knob to 1800 took the same push from 6/32 in 918.66s
        // to 32/32 in 368.27s.
        //
        // So the fix is the shape, not the number: a total ceiling derived from
        // the bytes, i.e. "this pack must sustain MIN_UPLOAD_BYTES_PER_SEC". A
        // dead socket still fails; a slow-but-moving pack is left alone. Passing
        // the cap (not the actual pack size) keeps every pack on one client, and
        // the cap is the largest body any of them can hold.
        let direct_client =
            super::data_plane_upload_client_builder(takewhale_versioning::pack_bytes_cap())
                .build()
                .unwrap_or_else(|_| reqwest::Client::new());

        let mut chunks_done: u32 = 0;
        let mut bytes_done: u64 = 0;
        // Numerator (in manifest/uncompressed bytes — same unit as the denominator)
        // already added to `bytes_progress`. Tracked so we can roll back on error and
        // let the per-chunk fallback re-credit from a clean slate (no double-count).
        let mut credited: u64 = 0;
        // A pack that exhausts its retry budget used to `?` straight out of the
        // loop, abandoning every pack still queued. 20260821-ga12 measured the
        // cost on the AWS arm: 4 packs failed, 1 landed, and 27 were NEVER
        // ATTEMPTED - packsOffered=32 packsCompleted=1, 361 chunks proxied.
        //
        // The per-pack retry (ee80699) made each pack survive a flaky link; it
        // did nothing about the all-or-nothing structure above it. One pack's
        // bad luck still cost the whole push its fast path.
        //
        // Now a failure is RECORDED and the remaining packs keep going. The
        // failed pack's chunks are covered by the caller's per-chunk path for
        // every chunk `on_landed` did not report - see the note on the return
        // value below, which is the part that must not be got wrong.
        let mut pack_failure: Option<anyhow::Error> = None;
        let mut current_hashes: Vec<(String, String)> = Vec::new();
        let mut current_ids: Vec<Oid> = Vec::new();
        // Σ manifest size of the chunks accumulated into the currently-open pack.
        let mut pending_manifest_bytes: u64 = 0;
        // Boxed so the per-pack and final-pack upload futures (distinct anonymous
        // types) can share one queue.
        let mut inflight: FuturesUnordered<
            std::pin::Pin<Box<dyn std::future::Future<Output = PackUploadOutcome> + Send>>,
        > = FuturesUnordered::new();

        // Records one completed pack upload against the bench session.
        //
        // `record_batch` matters as much as the pack counters: it is what feeds
        // `throughput_mbs`, and pack mode is the DEFAULT push path. Without it
        // a pack-mode push reports `chunks=0 total_bytes=0 throughput_mbs=0.00`
        // and any throughput comparison silently measures nothing.
        let note_pack = |o: &PackUploadOutcome| {
            if let Some(b) = bench {
                b.record_pack(o.pack_bytes);
                if o.presigned_direct {
                    b.record_presign_urls(1);
                }
                b.record_batch(o.chunks, o.pack_bytes, o.elapsed);
            }
        };

        // Build packs synchronously; upload them concurrently (bounded). Wrapped so a
        // failure mid-stream can roll back the numerator credits before propagating.
        let outcome: Result<()> = async {
            for chunk_id in full_chunks {
                // #235: packing runs inside the push deadline; local work counts.
                crate::client::note_progress();
                let data = odb
                    .get_compressed_chunk(chunk_id)
                    .await
                    .with_context(|| format!("read chunk {} for pack", chunk_id))?;

                // Record BLAKE3(compressed bytes) for per-slice pull-side verify.
                let comp_hash = Oid::hash(&data).to_hex();
                current_hashes.push((chunk_id.to_hex(), comp_hash));
                current_ids.push(*chunk_id);
                pending_manifest_bytes += chunk_manifest_sizes.get(chunk_id).copied().unwrap_or(0);

                if let Some(result) = builder
                    .add_chunk(*chunk_id, &data)
                    .await
                    .with_context(|| format!("pack chunk {}", chunk_id))?
                {
                    // The sealed pack includes the chunk just added (writer flushes on
                    // cap hit), so it covers every chunk accumulated since the last seal.
                    let hashes = std::mem::take(&mut current_hashes);
                    let ids = std::mem::take(&mut current_ids);
                    let manifest_bytes = std::mem::take(&mut pending_manifest_bytes);
                    let pack_byte_len = result.byte_len;
                    let pack_chunks = hashes.len() as u64;
                    let direct = direct_client.clone(); // cheap: reqwest::Client is Arc-internal
                    let mib = mib_of(pack_byte_len);
                    inflight_mib += mib;
                    inflight.push(Box::pin(async move {
                        // Taken before the pack is read, count then bytes
                        // (the same order everywhere); never closed.
                        let _permit = uploads.acquire().await;
                        let _bytes = upload_mib.acquire_many(mib).await;
                        let t = std::time::Instant::now();
                        let r = upload_and_register(
                            result,
                            &self.base_url,
                            &self.client,
                            &direct,
                            &hashes,
                        )
                        .await;
                        let elapsed = t.elapsed();
                        let (result, presigned_direct) = match r {
                            Ok(d) => (Ok(()), d),
                            Err(e) => (Err(e), false),
                        };
                        PackUploadOutcome {
                            result,
                            presigned_direct,
                            pack_bytes: pack_byte_len,
                            manifest_bytes,
                            chunks: pack_chunks,
                            ids,
                            elapsed,
                        }
                    }));

                    // Backpressure: never hold more than N packs, or more
                    // than the byte budget of packs (one pack over it at
                    // most, waiting on disk), in flight.
                    while inflight.len() >= pack_upload_concurrency
                        || inflight_mib > PACK_UPLOAD_BUDGET_MIB
                    {
                        if let Some(o) = inflight.next().await {
                            inflight_mib -= mib_of(o.pack_bytes);
                            note_pack(&o);
                            if let Err(e) = o.result {
                                // Keep the FIRST error: closest to the root
                                // cause; later ones are usually knock-on.
                                if pack_failure.is_none() {
                                    pack_failure = Some(e.context("upload_and_register pack"));
                                }
                            } else {
                                bytes_done += o.pack_bytes;
                                bytes_progress.fetch_add(o.manifest_bytes, Ordering::Relaxed);
                                credited += o.manifest_bytes;
                                on_landed(&o.ids, o.pack_bytes);
                            }
                        }
                    }
                }
                chunks_done += 1;
            }

            // Flush the final partial pack.
            if let Some(result) = builder.finish().await.context("finish final pack")? {
                let hashes = std::mem::take(&mut current_hashes);
                let ids = std::mem::take(&mut current_ids);
                let manifest_bytes = std::mem::take(&mut pending_manifest_bytes);
                let pack_byte_len = result.byte_len;
                let pack_chunks = hashes.len() as u64;
                let direct = direct_client.clone();
                let mib = mib_of(pack_byte_len);
                inflight.push(Box::pin(async move {
                    let _permit = uploads.acquire().await;
                    let _bytes = upload_mib.acquire_many(mib).await;
                    let t = std::time::Instant::now();
                    let r =
                        upload_and_register(result, &self.base_url, &self.client, &direct, &hashes)
                            .await;
                    let elapsed = t.elapsed();
                    let (result, presigned_direct) = match r {
                        Ok(d) => (Ok(()), d),
                        Err(e) => (Err(e), false),
                    };
                    PackUploadOutcome {
                        result,
                        presigned_direct,
                        pack_bytes: pack_byte_len,
                        manifest_bytes,
                        chunks: pack_chunks,
                        ids,
                        elapsed,
                    }
                }));
            }

            // Drain remaining uploads.
            while let Some(o) = inflight.next().await {
                note_pack(&o);
                if let Err(e) = o.result {
                    if pack_failure.is_none() {
                        pack_failure = Some(e.context("upload_and_register pack"));
                    }
                } else {
                    bytes_done += o.pack_bytes;
                    bytes_progress.fetch_add(o.manifest_bytes, Ordering::Relaxed);
                    credited += o.manifest_bytes;
                    on_landed(&o.ids, o.pack_bytes);
                }
            }
            Ok(())
        }
        .await;

        drop(temp_dir);

        // A pack failure is reported as Err even though the remaining packs were
        // uploaded, and that is deliberate - it is the whole safety argument.
        //
        // Returning Ok here because "most packs landed" would read as success
        // and leave the FAILED pack's chunks uploaded nowhere - a push that
        // reports success with chunks missing. That is a data-loss bug.
        //
        // On Err the caller (#253) sends by the per-chunk path every chunk that
        // `on_landed` did not report, and re-credits the landed ones. Chunks in
        // the packs that DID land are skipped, so the fallback handles only the
        // failed pack's chunks.
        //
        // Credits are rolled back for the same reason: the caller re-credits
        // what landed, so leaving ours in place would double-count.
        if credited > 0 && (pack_failure.is_some() || outcome.is_err()) {
            // Roll back our credits so the per-chunk fallback re-credits from zero.
            bytes_progress.fetch_sub(credited, Ordering::Relaxed);
        }
        finish_pack_phase(chunks_done, bytes_done, pack_failure, outcome)
    }

    // -----------------------------------------------------------------------
    // F7: Pack-based pull (locate → presign → Range-GET → ODB)
    // F8: Per-slice BLAKE3 verify
    // -----------------------------------------------------------------------

    /// Locate chunks in the server's pack manifest index.
    ///
    /// `wants_full_repo=true` fetches the entire map in one response (full-clone).
    async fn locate_chunks_in_packs(
        &self,
        chunk_ids: &[String],
        wants_full_repo: bool,
    ) -> Result<std::collections::HashMap<String, PackLocInfo>> {
        #[derive(serde::Serialize)]
        struct Req<'a> {
            chunk_ids: &'a [String],
            wants_full_repo: bool,
        }
        #[derive(serde::Deserialize)]
        struct LocEntry {
            pack_oid: String,
            offset: u64,
            length: u32,
            #[serde(default)]
            compressed_hash: Option<String>,
        }

        // #268: room for every asked id; a full-repo answer lists every
        // piece the server holds, which the client cannot count in advance,
        // so it gets a fixed cap (some four million locations) when that is
        // larger.
        const FULL_REPO_LOCATE_BYTES: u64 = 1024 * 1024 * 1024;
        let asked = crate::client::per_id_cap(chunk_ids.len(), crate::client::PER_ID_JSON_BYTES);
        let cap = if wants_full_repo {
            asked.max(FULL_REPO_LOCATE_BYTES)
        } else {
            asked
        };
        let url = format!("{}/chunks/locate", self.base_url);
        // idempotent: read-only.
        let resp = send_control("POST /chunks/locate", Retry::Safe, || {
            self.client
                .post(&url)
                .json(&Req {
                    chunk_ids,
                    wants_full_repo,
                })
                .send()
        })
        .await
        .context("POST /chunks/locate")?;
        if !resp.status().is_success() {
            return Err(crate::http_error::fail("POST", "/chunks/locate", resp).await);
        }
        let map: std::collections::HashMap<String, LocEntry> =
            crate::client::read_json(resp, cap, "the piece locations")
                .await
                .context("parse /chunks/locate")?;
        Ok(map
            .into_iter()
            .map(|(oid, e)| {
                (
                    oid,
                    PackLocInfo {
                        pack_oid: e.pack_oid,
                        offset: e.offset,
                        length: e.length,
                        compressed_hash: e.compressed_hash,
                    },
                )
            })
            .collect())
    }
    /// Request presigned GET URLs for a batch of pack objects.
    /// Presigned GET URLs for `pack_ids`, and how many `batch-get` requests
    /// the server serves at once (#234; `None` when it did not say).
    async fn request_pack_download_urls(
        &self,
        pack_ids: &[String],
    ) -> (
        std::collections::HashMap<String, Option<PresignedGetInfo>>,
        Option<usize>,
    ) {
        if pack_ids.is_empty() {
            return (std::collections::HashMap::new(), None);
        }
        #[derive(serde::Serialize)]
        struct Req<'a> {
            pack_ids: &'a [String],
        }
        let url = format!("{}/packs/presign-download-urls", self.base_url);
        let result = async {
            // idempotent: presign only (its background verify is de-duplicated, server transfer.rs:1215).
            let resp = send_control("POST /packs/presign-download-urls", Retry::Safe, || {
                self.client.post(&url).json(&Req { pack_ids }).send()
            })
            .await?;
            if !resp.status().is_success() {
                return Err(
                    crate::http_error::fail("POST", "/packs/presign-download-urls", resp).await,
                );
            }
            let slots = batch_get_slots(resp.headers());
            let map: std::collections::HashMap<String, Option<PresignedGetInfo>> =
                crate::client::read_json(
                    resp,
                    crate::client::per_id_cap(pack_ids.len(), crate::client::PER_URL_JSON_BYTES),
                    "the pack download URLs",
                )
                .await
                .context("parse /packs/presign-download-urls")?;
            Ok((map, slots))
        }
        .await;
        match result {
            Ok(answer) => answer,
            Err(e) => {
                tracing::warn!(err = %e, "request_pack_download_urls failed");
                (std::collections::HashMap::new(), None)
            }
        }
    }

    /// Pull a set of chunks via pack-mode Range-GET (F7 + F8).
    ///
    /// Returns the set of chunk OIDs successfully written to ODB.
    /// Caller diffs against the requested set to find any that were skipped
    /// (bounds error or hash mismatch) and falls back to per-chunk download.
    pub(crate) async fn pull_chunks_via_packs(
        &self,
        chunk_ids: &[Oid],
        odb: &ObjectDatabase,
        on_progress: Option<std::sync::Arc<dyn Fn(u64) + Send + Sync>>,
        bench: Option<&Arc<crate::bench::BenchSession>>,
    ) -> Result<std::collections::HashSet<Oid>> {
        use futures::{StreamExt, TryStreamExt};

        if chunk_ids.is_empty() {
            return Ok(std::collections::HashSet::new());
        }

        // Integrity model: pack bytes are compressed (matching local ODB storage format).
        // chunk_oid = BLAKE3(uncompressed), so per-slice BLAKE3 would not match.
        // Integrity is covered by: (a) pack_oid = BLAKE3(full pack bytes) verified at push
        // upload time via complete_pack; (b) clone-SHA / fsck tests on the pulled working tree.
        // Per-slice hash verification requires storing compressed hashes in the manifest
        // and is deferred as a future improvement.
        // NOTE: `TAKEWHALE_DOWNLOAD_CONCURRENCY` is read in TWO places with
        // DIFFERENT defaults - 24 here (pack range-GETs) and 32 in
        // `pull.rs::pull_streaming` (per-chunk downloads). Setting the env var
        // makes both agree; leaving it unset does not.
        //
        // MEASURED 2026-08-25, and the answer is leave it alone. 384MB / 302
        // chunks over loopback, `TAKEWHALE_BENCH=1`:
        //
        //   conc=1        wall=4.42s  87 MB/s   util_pct=54%
        //   conc=default  wall=3.67s 105 MB/s   util_pct=2%
        //   conc=32       wall=3.57s 107 MB/s   util_pct=2%
        //
        // The knob is LIVE - conc=1 is measurably slower and util_pct moves
        // 54% -> 2%, so the value really does reach the download loop. But 24 vs
        // 32 is 3.67s vs 3.57s, inside run-to-run noise. Unifying the defaults
        // would be churn with no measurable benefit, so the split stays.
        //
        // The load-bearing number is util_pct=2%: at the default the pipeline is
        // nowhere near saturating even 24 slots, so this path is NOT
        // concurrency-limited. Anyone chasing the clone-vs-push asymmetry should
        // read that as "raising download concurrency will not help" - and note
        // both defaults already exceed the pack UPLOAD concurrency (8, above),
        // so "clone is less parallel than push" is not the explanation either.
        //
        // Caveat on scope: measured over loopback against the filesystem backend.
        // A WAN/cloud backend has entirely different latency, so re-measure there
        // before drawing conclusions about cloud clone throughput.
        let download_concurrency: usize = std::env::var("TAKEWHALE_DOWNLOAD_CONCURRENCY")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|n: &usize| *n > 0)
            .or(self.concurrent_downloads)
            .unwrap_or(24);

        let coalesce_max_gap: u64 = std::env::var("TAKEWHALE_PACK_RANGE_COALESCE_MAX_GAP")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1_048_576);
        let coalesce_max_bytes: u64 = std::env::var("TAKEWHALE_PACK_RANGE_COALESCE_MAX_BYTES")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(8_388_608);

        let all_hex: Vec<String> = chunk_ids.iter().map(|o| o.to_hex()).collect();
        let wants_full_repo = all_hex.len() > 512;
        let loc_map = self
            .locate_chunks_in_packs(&all_hex, wants_full_repo)
            .await?;
        if loc_map.is_empty() {
            return Ok(std::collections::HashSet::new());
        }

        // Build chunk → compressed_hash lookup for per-slice verify.
        let compressed_hashes: std::collections::HashMap<String, String> = loc_map
            .iter()
            .filter_map(|(hex, loc)| {
                loc.compressed_hash
                    .as_ref()
                    .map(|h| (hex.clone(), h.clone()))
            })
            .collect();
        let compressed_hashes = std::sync::Arc::new(compressed_hashes);

        // Group by pack_oid, sort by offset.
        let mut by_pack: std::collections::HashMap<String, Vec<(String, u64, u32)>> =
            std::collections::HashMap::new();
        for hex in &all_hex {
            if let Some(loc) = loc_map.get(hex) {
                by_pack.entry(loc.pack_oid.clone()).or_default().push((
                    hex.clone(),
                    loc.offset,
                    loc.length,
                ));
            }
        }

        let pack_ids: Vec<String> = by_pack.keys().cloned().collect();
        let (presign_map, server_slots) = self.request_pack_download_urls(&pack_ids).await;
        // Count URLs actually issued, not packs asked about: a backend that
        // cannot presign (GCS + ADC) answers with `None` and the fetch quietly
        // takes the server-proxy path instead.
        if let Some(b) = bench {
            b.record_presign_urls(presign_map.values().filter(|o| o.is_some()).count() as u64);
        }

        // No presigned GET (e.g. GCS + ADC): batch-fetch via the server proxy
        // instead of dropping the pack and falling all the way back to one
        // per-chunk HTTP round-trip each. TAKEWHALE_PACK_PROXY_BATCH=0 restores
        // the old drop-and-per-chunk-fallback behavior.
        let use_batch_proxy = std::env::var("TAKEWHALE_PACK_PROXY_BATCH")
            .map(|v| v != "0")
            .unwrap_or(true);

        enum PackFetchTask {
            Presigned {
                chunks: Vec<(String, u64, u32)>,
                url: String,
                pack_oid: String,
            },
            Batch {
                chunks: Vec<(String, u64, u32)>,
                pack_oid: String,
            },
        }

        let tasks: Vec<PackFetchTask> = by_pack
            .into_iter()
            .filter_map(|(pack_oid, mut chunks)| {
                chunks.sort_unstable_by_key(|(_, off, _)| *off);
                match presign_map.get(&pack_oid).and_then(|o| o.as_ref()) {
                    Some(p) => Some(PackFetchTask::Presigned {
                        chunks,
                        url: p.url.clone(),
                        pack_oid,
                    }),
                    None if use_batch_proxy => Some(PackFetchTask::Batch { chunks, pack_oid }),
                    None => None,
                }
            })
            .collect();

        // TWO clients, deliberately, and they are not interchangeable.
        //
        // `client` (control plane) talks to OUR server: /packs/batch-get needs
        // the `x-api-key` default header it carries.
        //
        // `direct_client` (data plane) talks to the BUCKET via presigned URLs,
        // and this path was using the control-plane client for that until
        // 2026-09-15. Two consequences, both real:
        //
        //  1. The control-plane client enables HTTP/2 (adaptive window, 32 MiB
        //     connection window). Against a backend that negotiates h2 — GCS
        //     does — all 24 concurrent Range-GETs multiplex onto ONE TCP
        //     connection and share one congestion/flow-control window. Measured
        //     on the 16 GB corpus: the gcs clone held **1** established
        //     connection where aws held 24 and azure 18-25.
        //     `data_plane_client_builder` is `.http1_only()` precisely because
        //     "parallel TCP sockets beat h2 multiplexing for large bodies,
        //     since parallel congestion windows beat one" — its own words, and
        //     this call site was the one place not honouring them.
        //  2. It sends `x-api-key` to the bucket. The data-plane builder states
        //     the rule outright ("must never reach a bucket"), and the sibling
        //     per-chunk path in pull.rs repeats it; only this path broke it.
        //
        // Credential-free fallback for the same reason as pull.rs:845.
        let client = self.client.clone();
        // #234: the server serves only so many batch-gets at once, for every
        // project together (4 unless it says otherwise). Asking for more only
        // queues them there, ahead of other clones; presigned packs come from
        // the bucket and are not limited by this.
        let batch_slots = std::sync::Arc::new(tokio::sync::Semaphore::new(
            server_slots.unwrap_or(4).min(download_concurrency),
        ));
        // When a batch-get of this download last succeeded, or first met a
        // busy server (see `BATCH_BUSY_BUDGET`).
        let batch_last_ok = std::sync::Arc::new(std::sync::Mutex::new(None));
        let direct_client = super::data_plane_client_builder()
            .build()
            .unwrap_or_else(|_| reqwest::Client::new());
        let base_url = self.base_url.clone();
        // Clone odb so it can move into concurrent async tasks (all fields are Arc-wrapped).
        let odb = odb.clone();

        // Counted, because per-pack warnings alone do not answer "how bad was
        // it" when reading a log after the fact - which is exactly the question
        // the p26 clone investigation had to reconstruct by hand.
        let failed_packs = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let total_packs = tasks.len();

        let written_set: std::collections::HashSet<Oid> = futures::stream::iter(tasks)
            .map(|task| {
                let failed_packs = std::sync::Arc::clone(&failed_packs);
                let client = client.clone();
                let direct_client = direct_client.clone();
                let base_url = base_url.clone();
                let cmg = coalesce_max_gap;
                let cmb = coalesce_max_bytes;
                let comp_hashes = std::sync::Arc::clone(&compressed_hashes);
                let odb = odb.clone();
                let progress = on_progress.clone();
                let bench = bench.cloned();
                let batch_slots = std::sync::Arc::clone(&batch_slots);
                let batch_last_ok = std::sync::Arc::clone(&batch_last_ok);
                async move {
                    // Chunks are written to the ODB AS EACH RANGE ARRIVES, via
                    // the sink, rather than collected per-pack and written
                    // after. Under buffer_unordered this is the difference
                    // between holding one coalesced range and holding a whole
                    // 66 MB pack, per in-flight task — measured 1,594 MB client
                    // peak before. See PackChunkSink.
                    let mut sink = PackChunkSink::new(&odb, progress.as_ref());
                    // #234: a batch-get takes one of the server's slots first
                    // (never closed, so the permit always comes), before the
                    // clock starts, so waiting is not counted as transfer.
                    let _slot = match &task {
                        PackFetchTask::Batch { .. } => Some(batch_slots.acquire().await),
                        PackFetchTask::Presigned { .. } => None,
                    };
                    let fetch_start = std::time::Instant::now();
                    let pack_oid_log = match &task {
                        PackFetchTask::Presigned { pack_oid, .. } => pack_oid.clone(),
                        PackFetchTask::Batch { pack_oid, .. } => pack_oid.clone(),
                    };
                    let fetched = match task {
                        PackFetchTask::Presigned {
                            chunks,
                            url,
                            pack_oid,
                        } => {
                            fetch_pack_slices_presigned(
                                // Bucket-bound: data-plane client, h1, no creds.
                                &direct_client,
                                &url,
                                &pack_oid,
                                &chunks,
                                cmg,
                                cmb,
                                &comp_hashes,
                                bench.as_ref(),
                                &mut sink,
                            )
                            .await
                        }
                        PackFetchTask::Batch { chunks, pack_oid } => {
                            fetch_pack_slices_batch(
                                &client,
                                &base_url,
                                &pack_oid,
                                &chunks,
                                &comp_hashes,
                                &mut sink,
                                &batch_last_ok,
                            )
                            .await
                        }
                    };

                    // ONE PACK'S FAILURE IS ONE PACK'S FAILURE.
                    //
                    // This used to be `?`, which under `try_fold` short-circuited
                    // the WHOLE stream - and the caller in pull.rs then discarded
                    // the partial result entirely (`Err(_) => HashSet::new()`), so
                    // every other pack's chunks went to the per-chunk path too.
                    //
                    // Measured on the p26 16 GB clone (2026-09-17): 4 presign
                    // requests, 0 batch-gets, and 1,568 per-chunk requests, single
                    // chunks re-requested up to 16 times, while the server logged
                    // 56 mid-body `streaming error` aborts reading S3. A healthy
                    // run of the same corpus (p24) used 0 per-chunk requests. One
                    // bad pack cost the entire clone its fast path.
                    //
                    // A retry budget was added for this in 2026-09-15
                    // (TAKEWHALE_PACK_RANGE_GET_RETRY_BUDGET_SECS). It reduces how
                    // OFTEN a pack fails but cannot change what one failure costs.
                    // That blast radius is the actual defect, and it is here.
                    //
                    // `sink.written` is kept deliberately: the sink writes chunks
                    // to the ODB as each range arrives, so a pack that died 80%
                    // through has already stored - and verified - 80% of its
                    // chunks. Only what it did NOT fetch falls back.
                    if let Err(e) = fetched {
                        failed_packs.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        tracing::warn!(
                            pack = %pack_oid_log,
                            recovered_chunks = sink.written.len(),
                            err = %e,
                            "pack fetch failed; only ITS unfetched chunks fall back to per-chunk - other packs are unaffected"
                        );
                    }
                    if let Some(b) = &bench {
                        b.record_pack(sink.bytes);
                        // Feeds throughput_mbs; pack mode is the default pull
                        // path, so without this a pack-mode clone reports zero
                        // throughput. Transfer-only accounting, to match the
                        // push side: the ODB writes now happen INSIDE the fetch,
                        // so their accumulated time is subtracted rather than
                        // silently folded into throughput.
                        let net = fetch_start.elapsed().saturating_sub(sink.write_time);
                        b.record_batch(sink.written.len() as u64, sink.bytes, net);
                    }
                    Ok::<Vec<Oid>, anyhow::Error>(sink.written)
                }
            })
            .buffer_unordered(download_concurrency)
            .try_fold(
                std::collections::HashSet::<Oid>::new(),
                |mut acc, oids: Vec<Oid>| async move {
                    acc.extend(oids);
                    Ok(acc)
                },
            )
            .await
            .map_err(|e| {
                e.context("pack Range-GET failed; caller should use per-chunk fallback")
            })?;

        let failed = failed_packs.load(std::sync::atomic::Ordering::Relaxed);
        if failed > 0 {
            tracing::warn!(
                failed_packs = failed,
                total_packs,
                "pack-mode pull: some packs fell back to per-chunk; the rest kept the fast path"
            );
        }
        if written_set.is_empty() && !loc_map.is_empty() {
            // Two very different causes, and reporting only the first one sent
            // the p26 investigation looking at manifests when the fault was
            // transport.
            if failed == total_packs && total_packs > 0 {
                tracing::error!(
                    located = loc_map.len(),
                    total_packs,
                    "pack-mode pull: every pack FAILED TO FETCH (transport, not verify); falling back to per-chunk for all {} chunks (slow)",
                    loc_map.len()
                );
            } else {
                tracing::error!(
                    located = loc_map.len(),
                    "pack-mode pull: 0/{} chunks passed verify — all slices failed \
                     compressed-hash check or bounds; server JSONL may be stale or \
                     from a different binary. Falling back to per-chunk (slow).",
                    loc_map.len()
                );
            }
        }
        Ok(written_set)
    }
}

/// Where a pack fetch puts each verified chunk, and what it reports back.
///
/// EXISTS TO BOUND MEMORY. Both fetch functions used to return
/// `Vec<(Oid, Vec<u8>)>` — every chunk of one pack — and the caller wrote them
/// afterwards. Under `buffer_unordered(N)` that is N WHOLE PACKS resident at
/// once. Measured 2026-09-15 on the 16 GB corpus: 66 MB packs at N=24 gave a
/// client peak of 1,594 MB (gcs) / 1,157 MB (aws, azure) — against a push peak
/// of ~293 MB on the same run, and a figure this project had previously driven
/// from 1,075 MB down to 289 MB.
///
/// Writing each chunk as its range is sliced holds ONE RANGE (<= the coalesce
/// cap, 8 MiB) per task instead of a whole pack, without touching concurrency,
/// so there is no throughput trade.
///
/// The integrity check is unchanged and unmoved: `put_compressed_chunk`
/// decompresses and refuses to store unless BLAKE3 matches the chunk_id the
/// client itself asked for. This runs exactly where the caller's loop used to
/// run it, only earlier in time.
///
/// `write_time` is accumulated so the caller can subtract it and keep `[bench]`
/// throughput meaning transfer-only, which is what it documented before the
/// writes moved inside.
struct PackChunkSink<'a> {
    odb: &'a ObjectDatabase,
    progress: Option<&'a std::sync::Arc<dyn Fn(u64) + Send + Sync>>,
    written: Vec<Oid>,
    bytes: u64,
    write_time: std::time::Duration,
}

impl<'a> PackChunkSink<'a> {
    fn new(
        odb: &'a ObjectDatabase,
        progress: Option<&'a std::sync::Arc<dyn Fn(u64) + Send + Sync>>,
    ) -> Self {
        Self {
            odb,
            progress,
            written: Vec::new(),
            bytes: 0,
            write_time: std::time::Duration::ZERO,
        }
    }

    /// Store one verified slice. `data` is borrowed and not retained, so the
    /// range body it points into can be dropped as soon as the range is done.
    async fn accept(&mut self, oid: Oid, data: &[u8]) -> Result<()> {
        let started = std::time::Instant::now();
        self.odb
            .put_compressed_chunk(&oid, data)
            .await
            .with_context(|| format!("write chunk {} to ODB", oid))?;
        self.write_time += started.elapsed();
        self.bytes += data.len() as u64;
        if let Some(cb) = self.progress {
            cb(data.len() as u64);
        }
        self.written.push(oid);
        Ok(())
    }
}

/// Wall-clock budget for retrying ONE pack Range-GET, via
/// `TAKEWHALE_PACK_RANGE_GET_RETRY_BUDGET_SECS` (default 120s).
///
/// Deliberately a separate name from `TAKEWHALE_RETRY_BUDGET_SECS`:
/// they bound opposite directions of transfer, and this codebase has already
/// paid for one env var silently driving two axes. Same default, because the
/// same reasoning applies — long enough to ride out a WAN blip, short enough
/// that a genuinely dead range reaches the per-chunk fallback while the clone
/// still has somewhere to go.
fn pack_range_get_retry_budget() -> std::time::Duration {
    let secs = std::env::var("TAKEWHALE_PACK_RANGE_GET_RETRY_BUDGET_SECS")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .filter(|&n| n > 0)
        .unwrap_or(120);
    std::time::Duration::from_secs(secs)
}

/// Whether a Range-GET's HTTP status can be sliced with `rel = off - range_start`.
///
/// A compliant server answers a Range request with 206 (partial content). A 200
/// means it ignored the Range and returned the whole object from offset 0, so
/// the `off - range_start` math only lands correctly when `range_start == 0`
/// (body offset 0 == range_start). Any other status/offset combination would
/// mis-slice — the caller must reject it and fall back to the per-chunk path.
/// ST-3: decide whether a pack slice may be accepted.
///
/// A slice is accepted only when the manifest records a `compressed_hash` for
/// it *and* the bytes match. The previous rule verified only when a hash
/// happened to be present and accepted the slice otherwise — fail-open on an
/// integrity check. `compressed_hash` is `#[serde(default)] Option`, so a
/// manifest from an older binary, or one with a truncated line, silently
/// disabled verification for that chunk while still yielding its bytes.
///
/// Failing closed is cheap: a refused slice falls through to the per-chunk
/// download path, which verifies. The cost is throughput on an unverifiable
/// manifest, never correctness.
///
/// Extracted so the Range-GET and batch-get paths cannot drift apart — they
/// must apply the same rule, and previously each had its own copy of it.
fn slice_verifies(
    hex: &str,
    data: &[u8],
    comp_hashes: &std::collections::HashMap<String, String>,
) -> bool {
    match comp_hashes.get(hex) {
        Some(expected) => {
            let computed = Oid::hash(data).to_hex();
            if &computed != expected {
                tracing::warn!(
                    chunk = %hex,
                    expected = %expected,
                    computed = %computed,
                    "compressed-hash mismatch on pack slice; refusing"
                );
                return false;
            }
            true
        }
        None => {
            tracing::warn!(
                chunk = %hex,
                "pack manifest carries no compressed_hash for this chunk; \
                    refusing the slice unverified and falling back to per-chunk"
            );
            false
        }
    }
}

fn range_status_trusted(status: u16, range_start: u64) -> bool {
    status == 206 || (status == 200 && range_start == 0)
}

/// Fetch requested (chunk_oid, offset, length) slices out of one pack via
/// presigned Range-GET requests directly against cloud storage.
///
/// Returns the (Oid, compressed_bytes) pairs that passed bounds + per-slice
/// compressed-hash verification. Entries that fail either check are silently
/// skipped (logged), not errored — the caller falls back to the per-chunk
/// path for anything missing from the returned set. A response that cannot be
/// trusted whole (non-206 for a non-zero-offset range, or a truncated body)
/// errors instead, so the caller re-fetches the range via per-chunk fallback.
#[allow(clippy::too_many_arguments)]
async fn fetch_pack_slices_presigned(
    client: &reqwest::Client,
    url: &str,
    pack_oid: &str,
    chunks: &[(String, u64, u32)],
    coalesce_max_gap: u64,
    coalesce_max_bytes: u64,
    comp_hashes: &std::collections::HashMap<String, String>,
    bench: Option<&Arc<crate::bench::BenchSession>>,
    sink: &mut PackChunkSink<'_>,
) -> Result<()> {
    let ranges = coalesce_chunk_ranges(chunks, coalesce_max_gap, coalesce_max_bytes);

    for (range_start, range_end) in ranges {
        // A request is "coalesced" when this one Range covers more than one
        // logical chunk — the ratio of these is what tells us whether range
        // merging is actually earning its keep.
        if let Some(b) = bench {
            let covered = chunks
                .iter()
                .filter(|(_, off, len)| *off >= range_start && *off + *len as u64 <= range_end)
                .count();
            b.record_range_get(covered > 1);
        }
        let hdr = format!("bytes={}-{}", range_start, range_end.saturating_sub(1));

        // The requested range maps 1:1 onto real chunk offsets, so a compliant
        // body is at least `range_end - range_start` long. A shorter body means a
        // truncated/partial response (a backend degrading under load returns
        // short reads) — a chunk near the tail would then mis-slice or silently
        // shrink, so a short body is a failed attempt, never trusted.
        let expected_len = (range_end - range_start) as usize;

        // RETRIED, since 2026-09-15. This had NO retry at all: one transport
        // error, one non-206, or one short body bailed the whole range, and
        // `pull_chunks_via_packs`'s `try_fold` then short-circuited the batch —
        // dropping the clone onto the per-chunk proxy path, which on the 16 GB
        // corpus is 4,073 requests against 155. A single blip on a WAN link
        // therefore cost a ~26x slowdown. The upload side already learned this
        // (TAKEWHALE_RETRY_BUDGET_SECS); the download side had nothing.
        //
        // Budget is elapsed-time, not an attempt count, and is measured from the
        // first attempt so a slow failing attempt spends its own time — the same
        // shape as the PUT budget, and deliberately NOT a fixed per-attempt
        // timer, which is a cliff against bandwidth-dependent work.
        //
        // Permanent outcomes still bail immediately: falling back to per-chunk
        // is correct for a genuinely absent or forbidden object, and retrying it
        // would burn the budget to reach the same place. `RefreshUrl` (an
        // expired signature) also bails, because this function holds no server
        // handle to re-presign with — the per-chunk fallback re-presigns
        // naturally. That is a real limitation, recorded rather than hidden.
        //
        // Presigned direct-to-bucket GET — not routed through
        // send_control, which only applies to the server's own
        // 429s and Retry-After semantics.
        let started = std::time::Instant::now();
        let budget = pack_range_get_retry_budget();
        let mut attempt: u32 = 0;
        let body = loop {
            attempt += 1;
            let why: String = match client
                .get(url)
                .header("Range", &hdr)
                .send()
                .await
                .map_err(crate::http_error::redact)
            {
                Ok(resp) => {
                    let status = resp.status().as_u16();
                    if !range_status_trusted(status, range_start) {
                        let text =
                            crate::client::read_error_text(resp, crate::client::ERROR_BODY_BYTES)
                                .await;
                        match crate::error_class::classify_auto_get(status, url, "", "", &text) {
                            crate::error_class::TransferOutcome::Transient => {
                                format!("status {status} (want 206)")
                            }
                            other => anyhow::bail!(
                                "Range-GET returned {} (want 206) for pack {} range {} — \
                                 not retryable ({:?}); falling back to per-chunk",
                                status,
                                pack_oid,
                                hdr,
                                other
                            ),
                        }
                    } else {
                        // #268: a 206 carries at most the range asked for; a
                        // 200 (only trusted from offset 0) is the whole pack,
                        // at most the largest one a client builds.
                        let cap = if status == 206 {
                            expected_len as u64
                        } else {
                            takewhale_versioning::limits::LARGEST_PACK_BYTES
                        };
                        match crate::client::read_body(resp, cap, "a pack range").await {
                            Ok(b) if b.len() >= expected_len => break b,
                            Ok(b) => {
                                format!("short body: got {} of {} bytes", b.len(), expected_len)
                            }
                            // The server's answer: asking again gets the same,
                            // so the range falls back to per-chunk at once.
                            Err(e) if e.is::<crate::client::BodyTooLarge>() => {
                                return Err(e.context(format!(
                                    "Range-GET for pack {pack_oid} range {hdr}"
                                )));
                            }
                            Err(e) => format!("read body: {e}"),
                        }
                    }
                }
                Err(e) => format!("transport: {e}"),
            };

            let elapsed = started.elapsed();
            if elapsed >= budget {
                anyhow::bail!(
                    "Range-GET for pack {} range {} failed after {} attempt(s) in {:?} \
                     (budget {:?}, TAKEWHALE_PACK_RANGE_GET_RETRY_BUDGET_SECS): {}",
                    pack_oid,
                    hdr,
                    attempt,
                    elapsed,
                    budget,
                    why
                );
            }
            tracing::debug!(
                pack = %pack_oid, range = %hdr, attempt, elapsed_ms = elapsed.as_millis() as u64,
                why = %why, "pack Range-GET attempt failed; retrying"
            );
            // 200ms, 400, 800, 1600, 3200, then flat — capped so a long budget
            // does not turn into a few very late attempts.
            let shift = attempt.min(5) - 1;
            tokio::time::sleep(std::time::Duration::from_millis(200u64 << shift)).await;
        };

        for (hex, off, len) in chunks {
            if *off < range_start || *off + *len as u64 > range_end {
                continue;
            }
            let rel = (*off - range_start) as usize;
            let slice_end = rel + *len as usize;
            if slice_end > body.len() || *len < 5 {
                tracing::warn!(chunk = %hex, "pack slice bounds error");
                continue;
            }
            // Pack object layout: type(1) + size(4) + data
            let data = &body[rel + 5..slice_end];

            let oid = match Oid::from_hex(hex) {
                Ok(o) => o,
                Err(_) => continue,
            };

            if !slice_verifies(hex, data, comp_hashes) {
                continue;
            }

            // Written HERE, not accumulated: `data` borrows `body`, so the range
            // body is the only pack bytes resident and it is dropped at the end
            // of this iteration. See PackChunkSink for the measurement.
            sink.accept(oid, data).await?;
        }
    }
    Ok(())
}

/// #234: how long a download keeps asking a busy server (503 with
/// Retry-After) for pack batches since its last batch that succeeded.
const BATCH_BUSY_BUDGET: std::time::Duration = std::time::Duration::from_secs(30 * 60);

/// Fetch requested (chunk_oid, offset, length) slices out of one pack via
/// the server-proxied `POST /packs/batch-get` endpoint (D2) — used when no
/// presigned GET URL is available (e.g. GCS + ADC), so pulling a pack's
/// worth of chunks costs one request instead of one per chunk.
///
/// Frame format matches `batch_get_pack_chunks` on the server:
/// `[chunk_oid: 32 raw bytes][len: u32 LE][data: len bytes]`, one frame per
/// requested entry in request order. A zero-length frame is a miss (entry
/// not found in the server's pack index) and is skipped here, falling
/// through to the per-chunk path same as a presigned-slice verify failure.
///
/// On HTTP 404 (server predates this endpoint) returns `Ok(())` having written
/// nothing, so only this pack's chunks fall back to per-chunk — other packs in
/// the same pull are unaffected.
///
/// MEMORY, stated honestly: writing through the sink removes the accumulated
/// copy of the pack, but this path still buffers the whole RESPONSE body plus
/// the frames parsed out of it, because batch-get answers one pack in one
/// response — that is the endpoint's shape, not something this function can
/// stream around. So it improves from roughly 3x pack size to 2x, where the
/// presigned path (the default, and the one measured at 1,594 MB) drops to one
/// coalesced range. This path is the GCS-ADC fallback and was not exercised in
/// the 16 GB runs (`presign_urls == pack_count` on all three backends).
async fn fetch_pack_slices_batch(
    client: &reqwest::Client,
    base_url: &str,
    pack_oid: &str,
    chunks: &[(String, u64, u32)],
    comp_hashes: &std::collections::HashMap<String, String>,
    sink: &mut PackChunkSink<'_>,
    last_ok: &std::sync::Mutex<Option<std::time::Instant>>,
) -> Result<()> {
    #[derive(serde::Serialize, Clone)]
    struct Entry<'a> {
        chunk_oid: &'a str,
        offset: u64,
        length: u32,
    }
    #[derive(serde::Serialize)]
    struct Req<'a> {
        pack_oid: &'a str,
        entries: Vec<Entry<'a>>,
    }

    let entries: Vec<Entry> = chunks
        .iter()
        .map(|(hex, off, len)| Entry {
            chunk_oid: hex,
            offset: *off,
            length: *len,
        })
        .collect();

    let url = format!("{}/packs/batch-get", base_url);
    // #234: a server whose slots are all in use answers 503 with Retry-After
    // after a bounded wait. A busy answer proves the server is alive, so this
    // pack keeps asking (with jitter) well past `send_control`'s own budget
    // rather than falling back to one request per chunk, which would only
    // add load. The budget runs from the last batch-get of this download
    // that succeeded (`last_ok`, shared by every pack), so a server whose
    // slots are stuck costs it once, not once per pack.
    let mut busy_rounds = 0u32;
    let resp = loop {
        // idempotent: read-only.
        let resp = send_control("POST /packs/batch-get", Retry::Safe, || {
            client
                .post(&url)
                .json(&Req {
                    pack_oid,
                    entries: entries.clone(),
                })
                .send()
        })
        .await
        .with_context(|| format!("POST /packs/batch-get for pack {}", pack_oid))?;
        if resp.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE
            && last_ok
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .get_or_insert_with(std::time::Instant::now)
                .elapsed()
                < BATCH_BUSY_BUDGET
            && let Some(ra) = resp.headers().get(reqwest::header::RETRY_AFTER)
        {
            let wait = crate::client::rate_limit_backoff(busy_rounds.min(4), Some(ra));
            if busy_rounds == 0 {
                tracing::info!(pack = %pack_oid, "the server's pack downloads are all in use; waiting for a turn");
            }
            tracing::debug!(pack = %pack_oid, wait_ms = wait.as_millis() as u64, "batch-get busy; asking again");
            tokio::time::sleep(wait).await;
            busy_rounds += 1;
            continue;
        }
        break resp;
    };

    if resp.status() == reqwest::StatusCode::NOT_FOUND {
        tracing::debug!(pack = %pack_oid, "batch-get 404 (old server); pack falls back to per-chunk");
        return Ok(());
    }
    if resp.status() == reqwest::StatusCode::SERVICE_UNAVAILABLE
        && resp.headers().contains_key(reqwest::header::RETRY_AFTER)
    {
        anyhow::bail!(
            "the server stayed busy (503) for pack {pack_oid}, so its files download \
             piece by piece instead (slower, same data)"
        );
    }
    if !resp.status().is_success() {
        return Err(crate::http_error::fail("POST", "/packs/batch-get", resp).await);
    }

    *last_ok.lock().unwrap_or_else(|e| e.into_inner()) = Some(std::time::Instant::now());
    // #268: one frame per requested slice at most: 32-byte id, 4-byte
    // length, then the slice (the server sends it without its 5-byte entry
    // header, or nothing for a miss).
    let cap = chunks
        .iter()
        .map(|(_, _, len)| 36 + u64::from(*len))
        .sum::<u64>();
    let body = crate::client::read_body(resp, cap, "a batch of pack slices")
        .await
        .context("read batch-get body")?;
    let frames = parse_batch_get_frames(&body, pack_oid);

    for (oid, data) in frames {
        if data.is_empty() {
            // Miss frame — entry not in server's pack index. Falls through
            // to per-chunk fallback for this one chunk.
            continue;
        }
        let hex = oid.to_hex();
        if !slice_verifies(&hex, &data, comp_hashes) {
            continue;
        }

        sink.accept(oid, &data).await?;
    }
    Ok(())
}

/// #234: the server's `batch-get` slot count from [`crate::HEADER_BATCH_GET_SLOTS`].
/// Anything that is not a positive number counts as not said.
fn batch_get_slots(headers: &reqwest::header::HeaderMap) -> Option<usize> {
    headers
        .get(crate::HEADER_BATCH_GET_SLOTS)?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
        .filter(|&n: &usize| n > 0)
}

/// Parse a batch-get response body into `(chunk_oid, data)` frames.
///
/// Frame format: `[chunk_oid: 32 raw bytes][len: u32 LE][data: len bytes]`,
/// repeated. A frame with `data` empty is a valid "miss" marker (caller
/// decides how to treat it). Stops (without erroring) on a truncated
/// trailing frame — the whole body is untrusted network input.
fn parse_batch_get_frames(body: &[u8], pack_oid: &str) -> Vec<(Oid, Vec<u8>)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos + 36 <= body.len() {
        let oid_bytes: [u8; 32] = body[pos..pos + 32]
            .try_into()
            .expect("slice is exactly 32 bytes");
        let oid = Oid::from_bytes(oid_bytes);
        pos += 32;
        let len = u32::from_le_bytes(
            body[pos..pos + 4]
                .try_into()
                .expect("slice is exactly 4 bytes"),
        ) as usize;
        pos += 4;
        if pos + len > body.len() {
            tracing::warn!(pack = %pack_oid, "batch-get response truncated mid-frame");
            break;
        }
        let data = body[pos..pos + len].to_vec();
        pos += len;
        out.push((oid, data));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// #131 pass 3: `POST /chunks/locate` is read-only, so a lost reply is resent.
    #[tokio::test]
    async fn locate_chunks_retries_a_dropped_connection() {
        crate::ensure_crypto_provider();
        let (base, seen) = crate::client::get_retry_tests::drop_then("200 OK", b"{}").await;
        let located = ProtocolClient::new(base)
            .locate_chunks_in_packs(&["a".to_string()], false)
            .await
            .expect("retried");
        assert!(located.is_empty());
        assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 2);
    }

    fn frame(oid: &Oid, data: &[u8]) -> Vec<u8> {
        let mut buf = Vec::new();
        buf.extend_from_slice(oid.as_bytes());
        buf.extend_from_slice(&(data.len() as u32).to_le_bytes());
        buf.extend_from_slice(data);
        buf
    }

    #[test]
    fn range_status_trust_rejects_ignored_range() {
        // 206 partial is always fine.
        assert!(range_status_trusted(206, 0));
        assert!(range_status_trusted(206, 4096));
        // A 200 (range ignored -> whole object from offset 0) is only safe when
        // the range started at 0; at any non-zero offset it mis-slices.
        assert!(range_status_trusted(200, 0));
        assert!(!range_status_trusted(200, 1));
        assert!(!range_status_trusted(200, 4096));
        // Anything else is a hard reject.
        assert!(!range_status_trusted(416, 0));
        assert!(!range_status_trusted(500, 0));
    }

    #[test]
    fn parses_multiple_frames_including_a_miss() {
        let oid_a = Oid::hash(b"chunk a");
        let oid_b = Oid::hash(b"chunk b");
        let mut body = Vec::new();
        body.extend_from_slice(&frame(&oid_a, b"payload-a"));
        body.extend_from_slice(&frame(&oid_b, &[])); // miss frame

        let frames = parse_batch_get_frames(&body, "pack1");

        assert_eq!(frames.len(), 2);
        assert_eq!(frames[0].0, oid_a);
        assert_eq!(frames[0].1, b"payload-a");
        assert_eq!(frames[1].0, oid_b);
        assert!(frames[1].1.is_empty());
    }

    #[test]
    fn stops_cleanly_on_truncated_trailing_frame() {
        let oid_a = Oid::hash(b"chunk a");
        let mut body = frame(&oid_a, b"full payload");
        // Append a truncated second frame: valid header, claims 100 bytes,
        // but the body ends after only a few.
        let oid_b = Oid::hash(b"chunk b");
        body.extend_from_slice(oid_b.as_bytes());
        body.extend_from_slice(&100u32.to_le_bytes());
        body.extend_from_slice(b"short");

        let frames = parse_batch_get_frames(&body, "pack1");

        // Only the complete first frame is returned; no panic on the truncated tail.
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].0, oid_a);
        assert_eq!(frames[0].1, b"full payload");
    }

    #[test]
    fn empty_body_parses_to_no_frames() {
        assert!(parse_batch_get_frames(&[], "pack1").is_empty());
    }

    /// ST-3: an unverifiable slice must be refused, not trusted.
    #[test]
    fn slice_without_recorded_hash_is_refused() {
        let data = b"chunk bytes";
        let hex = Oid::hash(data).to_hex();
        let empty = std::collections::HashMap::new();

        assert!(
            !slice_verifies(&hex, data, &empty),
            "a manifest with no compressed_hash left the slice unverified and \
                accepted it — fail-open on an integrity check"
        );
    }

    #[test]
    fn slice_with_matching_hash_is_accepted() {
        let data = b"chunk bytes";
        let hex = Oid::hash(data).to_hex();
        let mut m = std::collections::HashMap::new();
        // The manifest records BLAKE3 of the compressed bytes as they are
        // stored; here the "compressed" bytes are the payload itself.
        m.insert(hex.clone(), Oid::hash(data).to_hex());

        assert!(slice_verifies(&hex, data, &m));
    }

    #[test]
    fn slice_with_wrong_hash_is_refused() {
        let data = b"chunk bytes";
        let hex = Oid::hash(data).to_hex();
        let mut m = std::collections::HashMap::new();
        m.insert(hex.clone(), Oid::hash(b"different").to_hex());

        assert!(
            !slice_verifies(&hex, data, &m),
            "a slice whose bytes do not match the manifest was accepted"
        );
    }

    /// A pack's chunks must reach the ODB AS EACH RANGE ARRIVES, not be
    /// collected and written after the whole pack is fetched.
    ///
    /// This is the gate for the memory fix, and it is deliberately not a
    /// correctness test: the accumulating version this replaces produced
    /// byte-identical results, so nothing about the stored chunks can
    /// distinguish the two. What distinguishes them is TIMING — with
    /// accumulation, nothing is written until every range is done.
    ///
    /// The payload is split across two ranges (the coalesce byte cap is set
    /// below one entry's size so the two entries cannot merge). The mock bucket
    /// checks, at the moment it is asked for the SECOND range, whether the
    /// first chunk is already in the ODB. Under streaming it is; under
    /// accumulation it cannot be.
    ///
    /// Why it matters: under `buffer_unordered(24)`, accumulation means 24
    /// whole packs resident. Measured 2026-09-15 on the 16 GB corpus at 66 MB
    /// packs — 1,594 MB client peak on gcs, 1,157 MB on aws and azure, against
    /// a ~293 MB push peak in the same run.
    #[tokio::test]
    async fn pack_chunks_are_written_as_ranges_arrive_not_after_the_whole_pack() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        crate::ensure_crypto_provider();

        // Two entries, each `type(1) + size(4) + data`, laid end to end.
        let d1 = b"first-chunk-stored-bytes".to_vec();
        let d2 = b"second-chunk-stored-bytes".to_vec();
        let oid1 = Oid::hash(&d1);
        let oid2 = Oid::hash(&d2);
        let e1: u32 = (5 + d1.len()) as u32;
        let e2: u32 = (5 + d2.len()) as u32;
        let mut pack = vec![0u8];
        pack.extend_from_slice(&(d1.len() as u32).to_le_bytes());
        pack.extend_from_slice(&d1);
        pack.push(0u8);
        pack.extend_from_slice(&(d2.len() as u32).to_le_bytes());
        pack.extend_from_slice(&d2);

        let chunks = vec![(oid1.to_hex(), 0u64, e1), (oid2.to_hex(), e1 as u64, e2)];
        let mut comp = std::collections::HashMap::new();
        comp.insert(oid1.to_hex(), Oid::hash(&d1).to_hex());
        comp.insert(oid2.to_hex(), Oid::hash(&d2).to_hex());

        let (_tmp, odb) = test_odb().await;

        // Serves byte ranges out of `pack`, and on the second request records
        // whether chunk 1 has already landed in the ODB.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen_first_before_second =
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let flag = seen_first_before_second.clone();
        let probe_odb = odb.clone();
        let pack_for_server = pack.clone();
        let srv = tokio::spawn(async move {
            let mut n = 0usize;
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                n += 1;
                let mut buf = [0u8; 4096];
                let read = sock.read(&mut buf).await.unwrap_or(0);
                let head = String::from_utf8_lossy(&buf[..read]).to_string();

                if n == 2 {
                    // THE ASSERTION, made from the server side: by the time the
                    // client asks for the second range, the first range's chunk
                    // must already be stored.
                    if probe_odb.chunk_exists(&oid1).await.unwrap_or(false) {
                        flag.store(true, std::sync::atomic::Ordering::SeqCst);
                    }
                }

                // Parse "Range: bytes=START-END" (inclusive end).
                let (mut start, mut end) = (0usize, pack_for_server.len() - 1);
                if let Some(idx) = head.to_lowercase().find("range: bytes=") {
                    let tail = &head[idx + "range: bytes=".len()..];
                    let spec: String = tail
                        .chars()
                        .take_while(|c| *c != '\r' && *c != '\n')
                        .collect();
                    if let Some((a, b)) = spec.split_once('-') {
                        start = a.trim().parse().unwrap_or(0);
                        end = b.trim().parse().unwrap_or(pack_for_server.len() - 1);
                    }
                }
                let end = end.min(pack_for_server.len().saturating_sub(1));
                let body = &pack_for_server[start..=end];
                let mut resp = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .into_bytes();
                resp.extend_from_slice(body);
                let _ = sock.write_all(&resp).await;
                let _ = sock.flush().await;
            }
        });

        let mut sink = PackChunkSink::new(&odb, None);
        let client = reqwest::Client::new();
        // max_gap 0 and a byte cap below one entry: the two entries cannot be
        // coalesced, so this is genuinely two Range-GETs.
        fetch_pack_slices_presigned(
            &client,
            &format!("http://{addr}/pack"),
            "packtest",
            &chunks,
            0,
            (e1 as u64).saturating_sub(1),
            &comp,
            None,
            &mut sink,
        )
        .await
        .expect("two-range fetch must succeed");

        srv.abort();

        assert_eq!(
            sink.written.len(),
            2,
            "expected both chunks stored, got {:?}",
            sink.written.len()
        );
        assert!(
            seen_first_before_second.load(std::sync::atomic::Ordering::SeqCst),
            "the first chunk was NOT in the ODB when the second range was requested — \
             the fetch is accumulating the whole pack before writing, which is what \
             put 24 concurrent packs (1,594 MB) in memory on a 16 GB clone"
        );
    }

    /// Presigned pack Range-GETs must go out on the DATA-PLANE client, not the
    /// control-plane one.
    ///
    /// Two independent defects when they don't, both observed on the 16 GB runs
    /// of 2026-09-15:
    ///
    ///  1. CREDENTIAL LEAK. The control-plane client carries `x-api-key` as a
    ///     default header, so every Range-GET hands the caller's API key to a
    ///     third-party bucket. `data_plane_client_builder` states the rule
    ///     outright ("must never reach a bucket") and the sibling per-chunk path
    ///     in pull.rs repeats it; this call site was the one that broke it.
    ///  2. ONE CONNECTION. The control-plane client enables HTTP/2 with a 32 MiB
    ///     connection window. Against a backend that negotiates h2 — GCS does —
    ///     all 24 concurrent Range-GETs collapse onto a single TCP connection
    ///     and share one flow-control window. Measured: the gcs clone held 1
    ///     established connection where aws held 24 and azure 18-25.
    ///     `data_plane_client_builder` is `.http1_only()` for exactly this
    ///     reason.
    ///
    /// ONE bad pack must not cost every OTHER pack its fast path.
    ///
    /// The p26 16 GB clone (2026-09-17) fell to 1,568 per-chunk requests with
    /// single chunks re-requested up to 16 times, while a healthy run of the
    /// same corpus used 0. The cause was not the failure itself - WAN mid-body
    /// aborts are expected and retried - it was the BLAST RADIUS: `try_fold`
    /// short-circuited the whole stream on the first pack error, and the caller
    /// in pull.rs then threw the partial result away (`Err(_) => HashSet::new()`),
    /// so all 155 packs' chunks went per-chunk.
    ///
    /// Two packs here: one serves its range, one is permanently absent. The
    /// healthy pack's chunk MUST still arrive by the pack path. Before the fix
    /// this returned `Err` and the caller recovered nothing.
    #[tokio::test]
    async fn one_failing_pack_does_not_drop_the_others_to_per_chunk() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        crate::ensure_crypto_provider();

        let good = b"the-healthy-pack-chunk".to_vec();
        let good_oid = Oid::hash(&good);
        let good_hex = good_oid.to_hex();
        let good_len = (5 + good.len()) as u32;
        let mut good_pack = vec![0u8];
        good_pack.extend_from_slice(&(good.len() as u32).to_le_bytes());
        good_pack.extend_from_slice(&good);

        let bad = b"the-chunk-in-the-doomed-pack".to_vec();
        let bad_oid = Oid::hash(&bad);
        let bad_hex = bad_oid.to_hex();
        let bad_len = (5 + bad.len()) as u32;

        let pack_a = "aa".repeat(32);
        let pack_b = "bb".repeat(32);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");

        // Counts per-chunk fallback requests. The fix is only real if the
        // healthy pack never reaches this path.
        let per_chunk_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let pch = per_chunk_hits.clone();

        let (gh, bh2) = (good_hex.clone(), bad_hex.clone());
        let (pa, pb) = (pack_a.clone(), pack_b.clone());
        let base_srv = base.clone();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let (gh, bh2, pa, pb) = (gh.clone(), bh2.clone(), pa.clone(), pb.clone());
                let base_srv = base_srv.clone();
                let good_pack = good_pack.clone();
                let pch = pch.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 16384];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let first = head.lines().next().unwrap_or("").to_string();

                    let reply = |status: &str, body: Vec<u8>| {
                        let mut r = format!(
                            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        r.extend_from_slice(&body);
                        r
                    };

                    let resp = if first.contains("/chunks/locate") {
                        let body = format!(
                            r#"{{"{gh}":{{"pack_oid":"{pa}","offset":0,"length":{good_len},"compressed_hash":"{gh}"}},"{bh2}":{{"pack_oid":"{pb}","offset":0,"length":{bad_len},"compressed_hash":"{bh2}"}}}}"#
                        );
                        reply("200 OK", body.into_bytes())
                    } else if first.contains("/packs/presign-download-urls") {
                        // BOTH packs get a URL: the failure must come from the
                        // fetch, not from presign declining, or the test would
                        // exercise a different branch entirely.
                        let body = format!(
                            r#"{{"{pa}":{{"url":"{base_srv}/bucket/good","headers":[],"method":"GET","expires_in_secs":3600}},"{pb}":{{"url":"{base_srv}/bucket/doomed","headers":[],"method":"GET","expires_in_secs":3600}}}}"#
                        );
                        reply("200 OK", body.into_bytes())
                    } else if first.contains("/bucket/good") {
                        let mut r = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            good_pack.len()
                        )
                        .into_bytes();
                        r.extend_from_slice(&good_pack);
                        r
                    } else if first.contains("/bucket/doomed") {
                        // 404 is PERMANENT: it bails immediately instead of
                        // burning the 120s retry budget, so this test stays fast
                        // and still exercises the blast-radius path.
                        reply("404 Not Found", b"gone".to_vec())
                    } else if first.contains("/chunks/") {
                        pch.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        reply("404 Not Found", b"no".to_vec())
                    } else {
                        reply("404 Not Found", b"{}".to_vec())
                    };
                    let _ = sock.write_all(&resp).await;
                    let _ = sock.flush().await;
                });
            }
        });

        let (_tmp, odb) = test_odb().await;
        let client = crate::ProtocolClient::new(&base);

        let written = client
            .pull_chunks_via_packs(&[good_oid, bad_oid], &odb, None, None)
            .await
            .expect(
                "one failing pack must not fail the whole pack-mode pull - that is \
                 what sent the p26 clone onto the per-chunk path for every pack",
            );

        srv.abort();

        assert!(
            written.contains(&good_oid),
            "the HEALTHY pack's chunk did not arrive via the pack path; a single \
             unrelated pack failure still costs every other pack its fast path"
        );
        assert!(
            !written.contains(&bad_oid),
            "the doomed pack's chunk must NOT be reported as written - its chunks \
             are exactly what should fall back to per-chunk"
        );
        assert_eq!(
            per_chunk_hits.load(std::sync::atomic::Ordering::SeqCst),
            0,
            "pull_chunks_via_packs must not itself issue per-chunk requests; the \
             caller does that for whatever this returns as missing"
        );
    }

    /// Drives the REAL `pull_chunks_via_packs` rather than calling the fetch
    /// helper directly, because the bug was never in the helper — it was in
    /// which client the caller handed it. A test that passed its own client
    /// would have stayed green through all of it.
    ///
    /// One mock stands in for both the control plane and the bucket, so the
    /// assertion is simply "which requests carried the key".
    #[tokio::test]
    async fn presigned_pack_range_gets_do_not_carry_control_plane_credentials() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        crate::ensure_crypto_provider();

        let data = b"the-stored-chunk-bytes".to_vec();
        let oid = Oid::hash(&data);
        let hex = oid.to_hex();
        let entry_len = (5 + data.len()) as u32;
        let mut pack = vec![0u8];
        pack.extend_from_slice(&(data.len() as u32).to_le_bytes());
        pack.extend_from_slice(&data);

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let base = format!("http://{addr}");

        // Records, per request path, whether an api key rode along.
        let bucket_saw_key = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let control_saw_key = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let bucket_hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        // #140: the protocol header is for our server only, never a bucket.
        let bucket_saw_protocol = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let (bk, ck, bh, bp) = (
            bucket_saw_key.clone(),
            control_saw_key.clone(),
            bucket_hits.clone(),
            bucket_saw_protocol.clone(),
        );

        let hex_srv = hex.clone();
        let base_srv = base.clone();
        let srv = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let (bk, ck, bh, bp) = (bk.clone(), ck.clone(), bh.clone(), bp.clone());
                let hex_srv = hex_srv.clone();
                let base_srv = base_srv.clone();
                let pack = pack.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 16384];
                    let n = sock.read(&mut buf).await.unwrap_or(0);
                    let head = String::from_utf8_lossy(&buf[..n]).to_string();
                    let first = head.lines().next().unwrap_or("").to_string();
                    let has_key = head.to_lowercase().contains("x-api-key");

                    let reply = |status: &str, body: Vec<u8>| {
                        let mut r = format!(
                            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        r.extend_from_slice(&body);
                        r
                    };

                    let resp = if first.contains("/chunks/locate") {
                        if has_key {
                            ck.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        let body = format!(
                            r#"{{"{hex_srv}":{{"pack_oid":"{}","offset":0,"length":{entry_len},"compressed_hash":"{hex_srv}"}}}}"#,
                            "bb".repeat(32)
                        );
                        reply("200 OK", body.into_bytes())
                    } else if first.contains("/packs/presign-download-urls") {
                        if has_key {
                            ck.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        // Point the "presigned" URL back at this same server.
                        let body = format!(
                            r#"{{"{}":{{"url":"{base_srv}/bucket/pack","headers":[],"method":"GET","expires_in_secs":3600}}}}"#,
                            "bb".repeat(32)
                        );
                        reply("200 OK", body.into_bytes())
                    } else if first.contains("/bucket/pack") {
                        bh.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        if has_key {
                            bk.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        if head.to_lowercase().contains(crate::PROTOCOL_HEADER) {
                            bp.store(true, std::sync::atomic::Ordering::SeqCst);
                        }
                        let mut r = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            pack.len()
                        )
                        .into_bytes();
                        r.extend_from_slice(&pack);
                        r
                    } else {
                        reply("404 Not Found", b"{}".to_vec())
                    };
                    let _ = sock.write_all(&resp).await;
                    let _ = sock.flush().await;
                });
            }
        });

        let (_tmp, odb) = test_odb().await;
        let client = crate::ProtocolClient::new(&base)
            .with_credentials(crate::client::Credentials::ApiKey("secret-key".into()));

        let written = client
            .pull_chunks_via_packs(&[oid], &odb, None, None)
            .await
            .expect("pack-mode pull must succeed against the mock");

        srv.abort();

        assert!(
            bucket_hits.load(std::sync::atomic::Ordering::SeqCst) > 0,
            "the bucket was never contacted — the test did not exercise the presigned \
             path, so its assertions prove nothing"
        );
        assert!(
            control_saw_key.load(std::sync::atomic::Ordering::SeqCst),
            "the control plane did NOT receive x-api-key; the fixture is wrong, and a \
             'bucket saw no key' result would be vacuous"
        );
        assert!(
            !bucket_saw_protocol.load(std::sync::atomic::Ordering::SeqCst),
            "x-takewhale-protocol was sent to the BUCKET on a presigned Range-GET"
        );
        assert!(
            !bucket_saw_key.load(std::sync::atomic::Ordering::SeqCst),
            "x-api-key was sent to the BUCKET on a presigned Range-GET. That is the \
             control-plane client being used for data-plane traffic: it leaks the \
             caller's credential to a third party, and it enables HTTP/2, which \
             collapses 24 parallel Range-GETs onto one connection (measured: gcs 1 \
             connection vs aws 24)."
        );
        assert_eq!(written.len(), 1, "expected the chunk to land in the ODB");
    }

    /// A pack Range-GET must RIDE OUT a transient failure rather than bailing
    /// the whole range on the first one.
    ///
    /// Before 2026-09-15 this path had no retry at all: one transport error,
    /// one non-206, or one short body bailed, and `pull_chunks_via_packs`'s
    /// `try_fold` short-circuited the batch, dropping the clone onto the
    /// per-chunk proxy path — 4,073 requests against 155 packs on the 16 GB
    /// corpus. A single WAN blip therefore bought a ~26x slowdown.
    ///
    /// Serves 503 twice, then the real bytes. Asserts the slice comes back AND
    /// that it took more than one request, so this cannot pass against a server
    /// that never failed in the first place.
    #[tokio::test]
    async fn pack_range_get_rides_out_a_transient_failure() {
        // Required before building a reqwest::Client: the rustls provider is
        // process-global and installed by whichever test runs first, so without
        // this the test passes in a full run and panics when run filtered.
        crate::ensure_crypto_provider();
        let (url, hits, _srv) = spawn_range_server(RangeServerMode::FailThenServe(2)).await;

        let (chunks, comp_hashes, want_oid, want_data) = single_chunk_fixture();
        let (_tmp, odb) = test_odb().await;
        let mut sink = PackChunkSink::new(&odb, None);
        let client = reqwest::Client::new();
        fetch_pack_slices_presigned(
            &client,
            &url,
            "packtest",
            &chunks,
            1 << 20,
            8 << 20,
            &comp_hashes,
            None,
            &mut sink,
        )
        .await
        .expect("transient failures must be retried, not fatal");

        assert_eq!(sink.written.len(), 1, "expected the slice after retrying");
        assert_eq!(sink.written[0], want_oid);
        // The ODB accepted it, which means put_compressed_chunk's BLAKE3 check
        // passed against the requested chunk_id — a stronger statement than
        // comparing the returned buffer used to be.
        assert_eq!(
            sink.bytes,
            want_data.len() as u64,
            "retried slice stored the wrong number of bytes"
        );
        let seen = hits.load(std::sync::atomic::Ordering::SeqCst);
        assert!(
            seen >= 3,
            "server saw only {seen} request(s) — the transient failures were not \
             retried, so this test would also pass against a server that never failed"
        );
    }

    /// The other half: a PERMANENT status must NOT be retried. Burning the
    /// budget to reach the same answer only delays the per-chunk fallback, which
    /// is the correct destination for a genuinely absent object.
    #[tokio::test]
    async fn pack_range_get_does_not_retry_a_permanent_status() {
        crate::ensure_crypto_provider();
        let (url, hits, _srv) = spawn_range_server(RangeServerMode::AlwaysStatus(404)).await;

        let (chunks, comp_hashes, _, _) = single_chunk_fixture();
        let (_tmp, odb) = test_odb().await;
        let mut sink = PackChunkSink::new(&odb, None);
        let client = reqwest::Client::new();
        let started = std::time::Instant::now();
        let res = fetch_pack_slices_presigned(
            &client,
            &url,
            "packtest",
            &chunks,
            1 << 20,
            8 << 20,
            &comp_hashes,
            None,
            &mut sink,
        )
        .await;

        assert!(
            res.is_err(),
            "a 404 range must surface as an error, not as an empty success"
        );
        assert_eq!(
            hits.load(std::sync::atomic::Ordering::SeqCst),
            1,
            "a permanent status was retried; it must bail straight to the per-chunk fallback"
        );
        assert!(
            started.elapsed() < std::time::Duration::from_secs(5),
            "permanent failure took {:?} — it burned retry budget it should not have",
            started.elapsed()
        );
    }

    /// A pack whose bytes do not match the manifest must be REFUSED by the
    /// fetch path, not returned to the caller.
    ///
    /// `slice_verifies` has three unit tests above, but they call it directly.
    /// They prove the function is correct; they prove NOTHING about whether
    /// `fetch_pack_slices_presigned` actually calls it — the same "unit-tested
    /// guard that is never invoked" shape that was found in
    /// `presign_pack_downloads` on 2026-09-15, where sabotaging the call site
    /// left four unit tests green while the gate did nothing.
    ///
    /// This matters more since presigned URLs are now minted for UNVERIFIED
    /// packs: the client's own refusal is what makes that safe. Returning an
    /// empty set is the correct outcome — the caller's set-diff then refetches
    /// those chunks via the per-chunk path, which verifies independently.
    #[tokio::test]
    async fn a_corrupted_pack_slice_is_refused_by_the_fetch_path() {
        crate::ensure_crypto_provider();
        let (url, _hits, _srv) = spawn_range_server(RangeServerMode::ServeCorrupted).await;

        let (chunks, comp_hashes, _oid, _want_data) = single_chunk_fixture();
        let (_tmp, odb) = test_odb().await;
        let mut sink = PackChunkSink::new(&odb, None);
        let client = reqwest::Client::new();
        fetch_pack_slices_presigned(
            &client,
            &url,
            "packtest",
            &chunks,
            1 << 20,
            8 << 20,
            &comp_hashes,
            None,
            &mut sink,
        )
        .await
        .expect("a failed hash check is a skip, not a hard error — the caller falls back");

        assert!(
            sink.written.is_empty(),
            "fetch_pack_slices_presigned accepted {} slice(s) whose bytes do not match \
             the manifest hash. slice_verifies is not wired into this path, so corrupt \
             pack bytes would reach put_compressed_chunk — and a presigned URL is now \
             minted for unverified packs precisely because this refusal exists.",
            sink.written.len()
        );
        assert_eq!(
            sink.bytes, 0,
            "corrupt bytes were written to the ODB rather than refused"
        );
    }

    enum RangeServerMode {
        /// Answer 503 this many times, then serve the real bytes.
        FailThenServe(usize),
        /// Always answer this status.
        AlwaysStatus(u16),
        /// Serve 206 with bytes that do NOT match the manifest's hash.
        ServeCorrupted,
    }

    /// `(chunks, comp_hashes, expected_oid, expected_stored_bytes)` — the four
    /// things every range-fetch test needs to drive the call and check it.
    type ChunkFixture = (
        Vec<(String, u64, u32)>,
        std::collections::HashMap<String, String>,
        Oid,
        Vec<u8>,
    );

    /// A temp-backed ObjectDatabase for the sink to write into.
    ///
    /// Unkeyed, so `smart_compressor` is `None` and `put_compressed_chunk`
    /// takes its plain arm: it hashes the stored bytes directly, which is why
    /// the fixture below uses `Oid::hash(&data)` as the chunk id. A real ODB
    /// rather than a stand-in, so these tests exercise the actual
    /// write-and-verify path the production sink uses.
    async fn test_odb() -> (tempfile::TempDir, ObjectDatabase) {
        let tmp = tempfile::TempDir::new().expect("tempdir");
        let backend = std::sync::Arc::new(
            takewhale_storage::LocalBackend::new(tmp.path().to_str().unwrap())
                .await
                .expect("local backend"),
        );
        let odb = ObjectDatabase::new(backend, 16);
        (tmp, odb)
    }

    /// #234: one chunk per pack, `n` packs, ids made from `tag`.
    fn slot_packs(tag: &str, n: usize) -> Vec<(String, Oid, Vec<u8>)> {
        (0..n)
            .map(|i| {
                let data = format!("{tag} chunk {i}").into_bytes();
                let oid = Oid::hash(&data);
                (
                    Oid::hash(format!("{tag} pack {i}").as_bytes()).to_hex(),
                    oid,
                    data,
                )
            })
            .collect()
    }

    /// What a [`spawn_slot_server`] saw.
    #[derive(Default)]
    struct SlotStats {
        now: std::sync::atomic::AtomicUsize,
        peak: std::sync::atomic::AtomicUsize,
        busy: std::sync::atomic::AtomicUsize,
        per_chunk: std::sync::atomic::AtomicUsize,
    }

    /// #234: a server with no presigned URLs (so every pack takes the
    /// batch-get path) that serves `server_slots` batch-gets at once for all
    /// projects together and holds each for `hold`. Like the real handler
    /// (`acquire_batch_slot`), a project that holds a slot is answered 503
    /// with `Retry-After: 0` after waiting `wait`, one that holds none after
    /// ten times that. The project is the first path segment of the URL.
    /// `advertise` is the slot count it tells clients (`None`: an older
    /// server).
    async fn spawn_slot_server(
        packs: Vec<(String, Oid, Vec<u8>)>,
        advertise: Option<usize>,
        server_slots: usize,
        hold: std::time::Duration,
        wait: std::time::Duration,
    ) -> (
        String,
        std::sync::Arc<SlotStats>,
        tokio::task::JoinHandle<()>,
    ) {
        use std::sync::atomic::Ordering;
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let packs = std::sync::Arc::new(packs);
        let stats = std::sync::Arc::new(SlotStats::default());
        let slots = std::sync::Arc::new(tokio::sync::Semaphore::new(server_slots));
        let held = std::sync::Arc::new(std::sync::Mutex::new(std::collections::HashMap::<
            String,
            usize,
        >::new()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let stats2 = stats.clone();
        let handle = tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let (packs, stats, slots) = (packs.clone(), stats2.clone(), slots.clone());
                let held = held.clone();
                tokio::spawn(async move {
                    let mut buf = vec![0u8; 65536];
                    let mut req = Vec::new();
                    loop {
                        let n = sock.read(&mut buf).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        req.extend_from_slice(&buf[..n]);
                        let text = String::from_utf8_lossy(&req);
                        if let Some(end) = text.find("\r\n\r\n") {
                            let len = text[..end]
                                .lines()
                                .find_map(|l| {
                                    l.to_ascii_lowercase()
                                        .strip_prefix("content-length:")
                                        .map(|v| v.trim().parse::<usize>().unwrap())
                                })
                                .unwrap_or(0);
                            if req.len() >= end + 4 + len {
                                break;
                            }
                        }
                    }
                    let text = String::from_utf8_lossy(&req).to_string();
                    let first = text.lines().next().unwrap_or("").to_string();
                    let (status, extra, body): (&str, String, Vec<u8>) = if first
                        .contains("/chunks/locate")
                    {
                        let entries: Vec<String> = packs
                                .iter()
                                .filter(|(_, oid, _)| text.contains(&oid.to_hex()))
                                .map(|(pack, oid, data)| {
                                    let hex = oid.to_hex();
                                    format!(
                                        r#""{hex}":{{"pack_oid":"{pack}","offset":0,"length":{},"compressed_hash":"{hex}"}}"#,
                                        data.len() + 5
                                    )
                                })
                                .collect();
                        (
                            "200 OK",
                            String::new(),
                            format!("{{{}}}", entries.join(",")).into_bytes(),
                        )
                    } else if first.contains("/packs/presign-download-urls") {
                        let none: Vec<String> = packs
                            .iter()
                            .filter(|(pack, _, _)| text.contains(pack.as_str()))
                            .map(|(pack, _, _)| format!(r#""{pack}":null"#))
                            .collect();
                        let extra = advertise
                            .map(|n| format!("x-takewhale-batch-get-slots: {n}\r\n"))
                            .unwrap_or_default();
                        (
                            "200 OK",
                            extra,
                            format!("{{{}}}", none.join(",")).into_bytes(),
                        )
                    } else if first.contains("/packs/batch-get") {
                        let repo = first
                            .split_whitespace()
                            .nth(1)
                            .and_then(|p| p.split('/').nth(1))
                            .unwrap_or("")
                            .to_string();
                        let holds = held.lock().unwrap().contains_key(&repo);
                        // As `acquire_batch_slot` in the server's chunks.rs.
                        let wait = if holds {
                            wait
                        } else {
                            (wait * 10).min(std::time::Duration::from_secs(240))
                        };
                        match tokio::time::timeout(wait, slots.acquire_owned()).await {
                            Ok(Ok(slot)) => {
                                *held.lock().unwrap().entry(repo.clone()).or_default() += 1;
                                let in_flight = stats.now.fetch_add(1, Ordering::SeqCst) + 1;
                                stats.peak.fetch_max(in_flight, Ordering::SeqCst);
                                // The holder of `small_clone_beside_a_large_one`
                                // keeps its slot until somebody is told busy
                                // (10 s at most: fail, do not hang).
                                if text.contains("x-test-hold: until-busy") {
                                    let end = std::time::Instant::now()
                                        + std::time::Duration::from_secs(10);
                                    while stats.busy.load(Ordering::SeqCst) == 0
                                        && std::time::Instant::now() < end
                                    {
                                        tokio::time::sleep(std::time::Duration::from_millis(5))
                                            .await;
                                    }
                                } else {
                                    tokio::time::sleep(hold).await;
                                }
                                stats.now.fetch_sub(1, Ordering::SeqCst);
                                {
                                    let mut held = held.lock().unwrap();
                                    let n = held.get_mut(&repo).unwrap();
                                    *n -= 1;
                                    if *n == 0 {
                                        held.remove(&repo);
                                    }
                                }
                                drop(slot);
                                let (_, oid, data) = packs
                                    .iter()
                                    .find(|(pack, _, _)| text.contains(pack.as_str()))
                                    .expect("known pack");
                                let mut frame = oid.as_bytes().to_vec();
                                frame.extend_from_slice(&(data.len() as u32).to_le_bytes());
                                frame.extend_from_slice(data);
                                ("200 OK", String::new(), frame)
                            }
                            _ => {
                                stats.busy.fetch_add(1, Ordering::SeqCst);
                                (
                                    "503 Service Unavailable",
                                    "retry-after: 0\r\n".into(),
                                    Vec::new(),
                                )
                            }
                        }
                    } else {
                        if first.contains("/chunks/") {
                            stats.per_chunk.fetch_add(1, Ordering::SeqCst);
                        }
                        ("404 Not Found", String::new(), b"{}".to_vec())
                    };
                    let mut resp = format!(
                        "HTTP/1.1 {status}\r\n{extra}content-length: {}\r\nConnection: close\r\n\r\n",
                        body.len()
                    )
                    .into_bytes();
                    resp.extend_from_slice(&body);
                    let _ = sock.write_all(&resp).await;
                });
            }
        });
        (base, stats, handle)
    }

    async fn pull_packs(base: &str, packs: &[(String, Oid, Vec<u8>)]) -> usize {
        let (_tmp, odb) = test_odb().await;
        let oids: Vec<Oid> = packs.iter().map(|(_, oid, _)| *oid).collect();
        crate::ProtocolClient::new(base)
            .pull_chunks_via_packs(&oids, &odb, None, None)
            .await
            .expect("pack pull")
            .len()
    }

    /// #234: the client keeps no more batch-gets in flight than the server
    /// serves (fails on the old code: 8 of 8 at once), and every pack still
    /// comes by the pack path.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn batch_gets_in_flight_follow_the_server_slots() {
        use std::sync::atomic::Ordering;
        let ms = std::time::Duration::from_millis;
        for (advertise, expected) in [(Some(2), 2), (None, 4)] {
            let packs = slot_packs("peak", 8);
            let (base, stats, srv) =
                spawn_slot_server(packs.clone(), advertise, 64, ms(150), ms(5000)).await;
            assert_eq!(
                pull_packs(&format!("{base}/peak"), &packs).await,
                8,
                "every pack by the pack path"
            );
            srv.abort();
            // An older server says nothing; it served 4.
            assert_eq!(stats.peak.load(Ordering::SeqCst), expected, "{advertise:?}");
        }
    }

    /// #234 acceptance, against a server with 2 slots and 200 ms packs:
    /// while a large clone (12 packs) runs, a small clone of another project
    /// gets a slot after about one pack and finishes long before the large
    /// one, and the large clone loses nothing (all 12 packs by the pack path,
    /// no per-chunk requests). `wait` is how long the server lets a request
    /// wait for a slot before it answers busy; the returned count is how
    /// many busy answers it gave. With `large_holds_a_slot` the large
    /// project has one before its clone starts, until the first busy answer.
    async fn small_clone_beside_a_large_one(
        wait: std::time::Duration,
        large_holds_a_slot: bool,
    ) -> usize {
        use std::sync::atomic::Ordering;
        let ms = std::time::Duration::from_millis;
        let large = slot_packs("large", 12);
        let small = slot_packs("small", 1);
        let all: Vec<_> = large.iter().chain(&small).cloned().collect();
        let (base, stats, srv) = spawn_slot_server(all, Some(2), 2, ms(200), wait).await;

        // Only a project that holds a slot is told busy after `wait`. Whether
        // the large clone's first requests find it holding one is a race, so
        // one request takes a slot before the clone starts.
        let holder = if large_holds_a_slot {
            crate::ensure_crypto_provider();
            let request = reqwest::Client::new()
                .post(format!("{base}/large/packs/batch-get"))
                .header("x-test-hold", "until-busy")
                .body(large[0].0.clone())
                .send();
            let holder = tokio::spawn(request);
            tokio::time::timeout(ms(10_000), async {
                while stats.now.load(Ordering::SeqCst) == 0 {
                    tokio::time::sleep(ms(5)).await;
                }
            })
            .await
            .expect("the holder got no slot");
            Some(holder)
        } else {
            None
        };

        let start = std::time::Instant::now();
        let big = {
            let (base, large) = (format!("{base}/large"), large.clone());
            tokio::spawn(async move {
                let n = pull_packs(&base, &large).await;
                (n, std::time::Instant::now())
            })
        };
        tokio::time::sleep(ms(100)).await;
        let small_done = pull_packs(&format!("{base}/small"), &small).await;
        let small_took = start.elapsed();
        let (big_done, big_end) = big.await.unwrap();
        if let Some(holder) = holder {
            let answer = holder.await.unwrap().expect("holder request");
            assert_eq!(answer.status(), 200);
        }
        srv.abort();

        assert_eq!(small_done, 1);
        assert_eq!(big_done, 12, "the large clone fell back to per-chunk");
        assert_eq!(stats.per_chunk.load(Ordering::SeqCst), 0);
        assert!(stats.peak.load(Ordering::SeqCst) <= 2);
        let big_took = big_end - start;
        // 12 packs over 2 slots at 200 ms is at least 1.2 s.
        assert!(big_took >= ms(1200), "{big_took:?}");
        assert!(
            small_took < big_took / 2,
            "small {small_took:?}, large {big_took:?}"
        );
        let busy = stats.busy.load(Ordering::SeqCst);
        println!(
            "wait {wait:?}: small clone {small_took:?}, large clone {big_took:?}, busy answers {busy}"
        );
        busy
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn a_small_clone_finishes_while_a_large_one_runs() {
        // Slots free up before anyone waits long enough to be told busy.
        assert_eq!(
            small_clone_beside_a_large_one(std::time::Duration::from_secs(2), false).await,
            0
        );
        // Requests wait less than a pack takes, so some are told busy. This
        // checks the CLIENT: it asks again and gets every pack without falling
        // back. The server's fairness rule is guarded by the tests in its
        // chunks.rs.
        let wait = std::time::Duration::from_millis(50);
        assert!(small_clone_beside_a_large_one(wait, true).await > 0);
    }

    /// One pack entry laid out as `type(1) + size(4) + data`, at offset 0.
    fn single_chunk_fixture() -> ChunkFixture {
        let data = b"the-stored-chunk-bytes".to_vec();
        // Must be the hash of the STORED bytes: that is what the ODB recomputes
        // on write, and what slice_verifies compares against.
        let oid = Oid::hash(&data);
        let hex = oid.to_hex();
        let entry_len = (5 + data.len()) as u32;
        let mut m = std::collections::HashMap::new();
        // slice_verifies compares BLAKE3 of the STORED bytes.
        m.insert(hex.clone(), Oid::hash(&data).to_hex());
        (vec![(hex, 0u64, entry_len)], m, oid, data)
    }

    fn pack_body() -> Vec<u8> {
        let (_, _, _, data) = single_chunk_fixture();
        let mut body = vec![0u8];
        body.extend_from_slice(&(data.len() as u32).to_le_bytes());
        body.extend_from_slice(&data);
        body
    }

    /// Minimal HTTP/1.1 server answering one Range-GET per connection. Raw TCP
    /// rather than a framework: this crate has no test HTTP server, and the
    /// status line needs to be controlled exactly.
    #[allow(clippy::type_complexity)]
    async fn spawn_range_server(
        mode: RangeServerMode,
    ) -> (
        String,
        std::sync::Arc<std::sync::atomic::AtomicUsize>,
        tokio::task::JoinHandle<()>,
    ) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let hits2 = hits.clone();
        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut sock, _)) = listener.accept().await else {
                    return;
                };
                let n = hits2.fetch_add(1, std::sync::atomic::Ordering::SeqCst) + 1;
                let mut buf = [0u8; 4096];
                let _ = sock.read(&mut buf).await;
                let resp: Vec<u8> = match mode {
                    RangeServerMode::AlwaysStatus(code) => format!(
                        "HTTP/1.1 {code} Err\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    )
                    .into_bytes(),
                    RangeServerMode::FailThenServe(fail_n) if n <= fail_n => {
                        "HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            .to_string()
                            .into_bytes()
                    }
                    RangeServerMode::FailThenServe(_) | RangeServerMode::ServeCorrupted => {
                        let mut body = pack_body();
                        if matches!(mode, RangeServerMode::ServeCorrupted) {
                            // Flip a payload byte: same length, same framing,
                            // wrong content — exactly what a mis-assembled
                            // multipart object or a bit-flip looks like.
                            *body.last_mut().unwrap() ^= 0xFF;
                        }
                        let mut head = format!(
                            "HTTP/1.1 206 Partial Content\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                            body.len()
                        )
                        .into_bytes();
                        head.extend_from_slice(&body);
                        head
                    }
                };
                let _ = sock.write_all(&resp).await;
                let _ = sock.flush().await;
            }
        });
        (format!("http://{addr}/pack"), hits, handle)
    }

    /// #268: a `batch-get` answer may hold at most one frame per requested
    /// slice (36 bytes of id and length plus the slice); a server that keeps
    /// sending is cut off there.
    #[tokio::test]
    async fn a_batch_get_body_stops_at_the_sum_of_its_slices() {
        use crate::client::body_cap_support::*;
        let (url, _) = endless_body_server("200 OK", PAST).await;
        let (_tmp, odb) = test_odb().await;
        let mut sink = PackChunkSink::new(&odb, None);
        let chunks = vec![("ab".repeat(32), 100u64, 50u32)];
        let last_ok = std::sync::Mutex::new(None);
        let err = within(
            30,
            fetch_pack_slices_batch(
                &reqwest::Client::new(),
                &url,
                "packtest",
                &chunks,
                &Default::default(),
                &mut sink,
                &last_ok,
            ),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:#}").contains("sent more than"), "{err:#}");
    }

    /// #268 guard: a `batch-get` answer of exactly the sum of its slices
    /// (each frame carrying the whole requested length) is read.
    #[tokio::test]
    async fn a_batch_get_body_of_exactly_its_slices_passes() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        crate::ensure_crypto_provider();
        let data = vec![7u8; 50];
        let oid = Oid::hash(&data);
        let body = frame(&oid, &data);
        assert_eq!(body.len(), 36 + 50);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move {
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 64 * 1024];
                let _ = sock.read(&mut buf).await;
                let mut resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                    body.len()
                )
                .into_bytes();
                resp.extend_from_slice(&body);
                let _ = sock.write_all(&resp).await;
                let _ = sock.flush().await;
            }
        });
        let (_tmp, odb) = test_odb().await;
        let mut sink = PackChunkSink::new(&odb, None);
        let hex = oid.to_hex();
        let chunks = vec![(hex.clone(), 100u64, 50u32)];
        let comp: std::collections::HashMap<String, String> =
            [(hex, oid.to_hex())].into_iter().collect();
        let last_ok = std::sync::Mutex::new(None);
        fetch_pack_slices_batch(
            &reqwest::Client::new(),
            &url,
            "packtest",
            &chunks,
            &comp,
            &mut sink,
            &last_ok,
        )
        .await
        .expect("a body of exactly the cap is read");
        assert_eq!(sink.written, vec![oid]);
    }

    /// #268: a range GET answer may be at most the range it asked for; past
    /// that it is refused at once (no retry: the server answered).
    #[tokio::test]
    async fn a_range_get_stops_at_the_range_length() {
        use crate::client::body_cap_support::*;
        let (url, seen) = endless_body_server("206 Partial Content", PAST).await;
        let (_tmp, odb) = test_odb().await;
        let mut sink = PackChunkSink::new(&odb, None);
        let chunks = vec![("ab".repeat(32), 100u64, 50u32)];
        let err = within(
            30,
            fetch_pack_slices_presigned(
                &reqwest::Client::new(),
                &url,
                "packtest",
                &chunks,
                0,
                1 << 20,
                &Default::default(),
                None,
                &mut sink,
            ),
        )
        .await
        .unwrap_err();
        assert!(format!("{err:#}").contains("sent more than"), "{err:#}");
        assert_eq!(seen.load(std::sync::atomic::Ordering::SeqCst), 1);
    }
}
