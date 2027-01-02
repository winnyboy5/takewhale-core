// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

use super::*;

impl ProtocolClient {
    /// Check which chunks exist on the remote server
    ///
    /// Returns list of chunk IDs that are MISSING (need to be uploaded).
    /// #253: asked in batches of [`CHECK_BATCH`] ids, so a whole history
    /// goes in bounded requests.
    pub(crate) async fn check_chunks_exist(&self, chunk_ids: &[String]) -> Result<Vec<String>> {
        let url = format!("{}/chunks/check", self.base_url);
        tracing::debug!(
            count = chunk_ids.len(),
            "Checking chunk existence on remote"
        );

        let mut missing = Vec::new();
        for batch in chunk_ids.chunks(CHECK_BATCH) {
            // idempotent: read-only.
            let response = send_control("POST /chunks/check", Retry::Safe, || {
                self.client.post(&url).json(&batch).send()
            })
            .await
            .context("Failed to POST /chunks/check")?;

            if !response.status().is_success() {
                return Err(crate::http_error::fail("POST", "/chunks/check", response).await);
            }

            missing.extend(
                read_json::<Vec<String>>(
                    response,
                    per_id_cap(batch.len(), PER_ID_JSON_BYTES),
                    "the missing piece list",
                )
                .await
                .context("Failed to parse chunks check response")?,
            );
        }
        Ok(missing)
    }

    /// Request presigned PUT URLs for a batch of chunk IDs.
    ///
    /// Returns a map of `chunk_hex → Option<PresignedPutInfo>`.
    /// `None` means the backend doesn't support presigning — caller must use
    /// the server-proxied `PUT /chunks/:id` path instead.
    /// Any network/parse failure is treated as "no presign" (graceful degradation).
    pub(crate) async fn request_chunk_upload_urls(
        &self,
        chunk_ids: &[String],
        sizes: &std::collections::HashMap<String, u64>,
    ) -> std::collections::HashMap<String, Option<PresignedPutInfo>> {
        #[derive(serde::Serialize)]
        struct Req<'a> {
            chunk_ids: &'a [String],
            sizes: &'a std::collections::HashMap<String, u64>,
        }

        let url = format!("{}/chunks/upload-urls", self.base_url);
        let result = async {
            // idempotent: presign only.
            let resp = send_control("POST /chunks/upload-urls", Retry::Safe, || {
                self.client
                    .post(&url)
                    .json(&Req { chunk_ids, sizes })
                    .send()
            })
            .await?;
            if !resp.status().is_success() {
                return Err(crate::http_error::fail("POST", "/chunks/upload-urls", resp).await);
            }
            read_json::<std::collections::HashMap<String, Option<PresignedPutInfo>>>(
                resp,
                per_id_cap(chunk_ids.len(), PER_URL_JSON_BYTES),
                "the piece upload URLs",
            )
            .await
            .context("parse /chunks/upload-urls")
        }
        .await;

        match result {
            Ok(map) => map,
            Err(e) => {
                tracing::debug!(err = %e, "presign URL request failed; using proxy PUT for all chunks");
                std::collections::HashMap::new()
            }
        }
    }

    /// Request presigned GET URLs for a batch of chunk IDs.
    ///
    /// Returns a map of `chunk_hex → Option<PresignedGetInfo>`.
    /// `None` means the backend doesn't support presigning or chunk doesn't exist yet
    /// — caller must use the server-proxied `GET /chunks/:id` path instead.
    /// Any network/parse failure is treated as "no presign" (graceful degradation).
    pub(crate) async fn request_chunk_download_urls(
        &self,
        chunk_ids: &[String],
    ) -> std::collections::HashMap<String, Option<PresignedGetInfo>> {
        if chunk_ids.is_empty() {
            return std::collections::HashMap::new();
        }

        #[derive(serde::Serialize)]
        struct Req<'a> {
            chunks: &'a [String],
        }

        use futures::stream::StreamExt;

        // Split into smaller batches so each HTTP round-trip is bounded in size/latency.
        // Batches are fired concurrently (up to 4 in-flight) and merged into one map.
        let batch_size: usize = std::env::var("TAKEWHALE_PRESIGN_BATCH")
            .ok()
            .and_then(|s| s.parse().ok())
            .filter(|n: &usize| *n > 0)
            .unwrap_or(512);

        let batches: Vec<&[String]> = chunk_ids.chunks(batch_size).collect();
        let base_url = &self.base_url;
        let client = &self.client;

        let results: Vec<_> = futures::stream::iter(batches)
            .map(|batch| async move {
                let url = format!("{}/chunks/download-urls", base_url);
                let result = async {
                    // not retried: on any error the caller falls back to proxy GET; retrying would turn its 20 s timeout into minutes.
                    let resp = send_control("POST /chunks/download-urls", Retry::Never, || {
                        client
                            .post(&url)
                            .json(&Req { chunks: batch })
                            .timeout(std::time::Duration::from_secs(20))
                            .send()
                    })
                    .await?;
                    if !resp.status().is_success() {
                        return Err(crate::http_error::fail("POST", "/chunks/download-urls", resp).await);
                    }
                    read_json::<std::collections::HashMap<String, Option<PresignedGetInfo>>>(
                        resp,
                        per_id_cap(batch.len(), PER_URL_JSON_BYTES),
                        "the piece download URLs",
                    )
                    .await
                    .context("parse /chunks/download-urls")
                }
                .await;
                match result {
                    Ok(map) => map,
                    Err(e) => {
                        tracing::debug!(err = %e, "presign batch request failed; affected chunks use proxy GET");
                        std::collections::HashMap::new()
                    }
                }
            })
            .buffer_unordered(4)
            .collect()
            .await;

        let mut merged = std::collections::HashMap::with_capacity(chunk_ids.len());
        for map in results {
            merged.extend(map);
        }
        merged
    }
    pub(crate) async fn verify_chunk_uploads(
        &self,
        chunk_ids: &[String],
    ) -> anyhow::Result<Vec<String>> {
        #[derive(serde::Serialize)]
        struct Req<'a> {
            chunk_ids: &'a [String],
        }
        #[derive(serde::Deserialize)]
        struct Resp {
            missing: Vec<String>,
        }

        let url = format!("{}/chunks/complete", self.base_url);
        // idempotent: the server only reads and verifies.
        let resp = send_control("POST /chunks/complete", Retry::Safe, || {
            self.client.post(&url).json(&Req { chunk_ids }).send()
        })
        .await?;
        if !resp.status().is_success() {
            return Err(crate::http_error::fail("POST", "/chunks/complete", resp).await);
        }
        let r = read_json::<Resp>(
            resp,
            per_id_cap(chunk_ids.len(), PER_ID_JSON_BYTES),
            "the upload check",
        )
        .await
        .context("parse /chunks/complete")?;
        Ok(r.missing)
    }

    /// POST /:repo/chunks/verify-integrity — BLAKE3 re-hash of every stored chunk
    /// (loose or packed — the server falls through to the pack index on a loose
    /// miss). Only called when `TAKEWHALE_STRONG_VERIFY=1` or by `repair_remote`.
    /// Returns chunk ids whose stored content does not match their claimed hash.
    ///
    /// When `evict_invalid` is set, the server drops any invalid entry it finds
    /// in a cloud pack from that pack's manifest so it isn't served again.
    /// Requests are batched at 10k chunk ids per POST.
    pub(crate) async fn strong_verify_chunks(
        &self,
        chunk_ids: &[String],
        evict_invalid: bool,
    ) -> anyhow::Result<Vec<String>> {
        #[derive(serde::Serialize)]
        struct Req<'a> {
            chunk_ids: &'a [String],
            evict_invalid: bool,
        }
        #[derive(serde::Deserialize)]
        struct Resp {
            invalid: Vec<String>,
            #[serde(default)]
            #[allow(dead_code)]
            evicted: Vec<String>,
        }

        const BATCH_SIZE: usize = 10_000;
        let url = format!("{}/chunks/verify-integrity", self.base_url);
        let mut invalid = Vec::new();
        for batch in chunk_ids.chunks(BATCH_SIZE) {
            // idempotent: read-only or idempotent eviction.
            let resp = send_control("POST /chunks/verify-integrity", Retry::Safe, || {
                self.client
                    .post(&url)
                    .json(&Req {
                        chunk_ids: batch,
                        evict_invalid,
                    })
                    .send()
            })
            .await?;
            if !resp.status().is_success() {
                return Err(
                    crate::http_error::fail("POST", "/chunks/verify-integrity", resp).await,
                );
            }
            let r = read_json::<Resp>(
                resp,
                per_id_cap(batch.len(), PER_ID_JSON_BYTES),
                "the piece check",
            )
            .await
            .context("parse /chunks/verify-integrity")?;
            invalid.extend(r.invalid);
        }
        Ok(invalid)
    }

    /// POST /:repo/objects/verify-integrity — read + BLAKE3 re-hash whole
    /// objects (commits/trees/blobs) server-side. Companion to
    /// `strong_verify_chunks` for blobs stored un-chunked, which the
    /// chunk-manifest walk never covers. Same eviction + batching semantics.
    pub(crate) async fn strong_verify_objects(
        &self,
        oids: &[String],
        evict_invalid: bool,
    ) -> anyhow::Result<Vec<String>> {
        #[derive(serde::Serialize)]
        struct Req<'a> {
            oids: &'a [String],
            evict_invalid: bool,
        }
        #[derive(serde::Deserialize)]
        struct Resp {
            invalid: Vec<String>,
            #[serde(default)]
            #[allow(dead_code)]
            evicted: Vec<String>,
        }

        const BATCH_SIZE: usize = 10_000;
        let url = format!("{}/objects/verify-integrity", self.base_url);
        let mut invalid = Vec::new();
        for batch in oids.chunks(BATCH_SIZE) {
            // idempotent: read-only or idempotent eviction.
            let resp = send_control("POST /objects/verify-integrity", Retry::Safe, || {
                self.client
                    .post(&url)
                    .json(&Req {
                        oids: batch,
                        evict_invalid,
                    })
                    .send()
            })
            .await?;
            if !resp.status().is_success() {
                return Err(
                    crate::http_error::fail("POST", "/objects/verify-integrity", resp).await,
                );
            }
            let r = read_json::<Resp>(
                resp,
                per_id_cap(batch.len(), PER_ID_JSON_BYTES),
                "the object check",
            )
            .await
            .context("parse /objects/verify-integrity")?;
            invalid.extend(r.invalid);
        }
        Ok(invalid)
    }
    /// Ask the server which of the given chunk IDs exist as chunk-deltas.
    ///
    /// Returns a map `chunk_id → base_chunk_id` (both as `Oid`). Chunks not
    /// in the response are stored as full chunks (use `download_chunk`).
    ///
    /// #253: asked in batches of [`CHECK_BATCH`] ids; a batch that fails
    /// (transport, any non-2xx, 404 included, or an unreadable answer) is
    /// asked again up to [`DELTA_CHECK_TRIES`] times, then the call fails.
    /// An error is never read as "no differences": a clone would then fetch
    /// every difference whole, or fail on a piece the server holds only as
    /// a difference. Every server of this protocol has the endpoint (#140).
    pub(crate) async fn check_chunk_deltas(
        &self,
        chunk_ids: &[Oid],
    ) -> Result<std::collections::HashMap<Oid, Oid>> {
        let mut map = std::collections::HashMap::new();
        for batch in chunk_ids.chunks(CHECK_BATCH) {
            let mut attempt = 0u32;
            let answer = loop {
                match self.check_chunk_deltas_once(batch).await {
                    Ok(m) => break m,
                    Err(e) if attempt + 1 < DELTA_CHECK_TRIES => {
                        let wait = crate::client::pack_put_backoff_ms(attempt);
                        tracing::warn!(
                            error = %format!("{e:#}"),
                            attempt = attempt + 1,
                            wait_ms = wait,
                            "chunk-deltas/check failed; asking again"
                        );
                        tokio::time::sleep(std::time::Duration::from_millis(wait)).await;
                        attempt += 1;
                    }
                    Err(e) => {
                        return Err(e.context(format!(
                            "the server did not say which of {} piece(s) it holds as differences",
                            batch.len()
                        )));
                    }
                }
            };
            map.extend(answer);
        }
        Ok(map)
    }

    async fn check_chunk_deltas_once(
        &self,
        chunk_ids: &[Oid],
    ) -> Result<std::collections::HashMap<Oid, Oid>> {
        let url = format!("{}/chunk-deltas/check", self.base_url);
        let payload: Vec<String> = chunk_ids.iter().map(|o| o.to_hex()).collect();

        // idempotent: read-only.
        let response = send_control("POST /chunk-deltas/check", Retry::Safe, || {
            self.client.post(&url).json(&payload).send()
        })
        .await
        .context("Failed to POST /chunk-deltas/check")?;
        if !response.status().is_success() {
            return Err(crate::http_error::fail("POST", "/chunk-deltas/check", response).await);
        }
        let answer: std::collections::HashMap<String, String> = read_json(
            response,
            per_id_cap(chunk_ids.len(), PER_ID_JSON_BYTES),
            "the piece difference list",
        )
        .await
        .context("parse the chunk-deltas/check answer")?;

        let mut map = std::collections::HashMap::with_capacity(answer.len());
        for (id_hex, base_hex) in answer {
            if let (Ok(id), Ok(base)) = (Oid::from_hex(&id_hex), Oid::from_hex(&base_hex)) {
                map.insert(id, base);
            }
        }
        Ok(map)
    }
}

/// Ids per `/chunks/check` or `/chunk-deltas/check` request (#253): about
/// 660 KB of JSON, far below the server's body limit.
pub(crate) const CHECK_BATCH: usize = 10_000;

/// Tries per `/chunk-deltas/check` batch before the call fails (#253).
const DELTA_CHECK_TRIES: u32 = 3;

#[cfg(test)]
mod tests {
    use crate::http_error::{HttpError, HttpErrorKind};
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    /// M1: a 401 on a control-plane call is the typed error, so the CLI can
    /// answer `not_signed_in` and drop the saved sign-in.
    #[tokio::test]
    async fn control_plane_status_failure_is_typed() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf).await;
            let _ = s
                .write_all(
                    b"HTTP/1.1 401 Unauthorized\r\ncontent-length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
        });
        let client = crate::ProtocolClient::new(format!("http://{addr}/repo"));
        let err = client
            .verify_chunk_uploads(&["a".to_string()])
            .await
            .unwrap_err();
        let typed = err.downcast_ref::<HttpError>().expect("typed error");
        assert_eq!(typed.kind, HttpErrorKind::Unauthorized);
    }
}

/// #253: the difference query of a clone. An error is never read as "no
/// differences" (that brings the full size back), a failed batch is asked
/// again, and a long list goes in batches.
#[cfg(test)]
mod delta_check_tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use takewhale_versioning::Oid;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    type Map = std::collections::HashMap<Oid, Oid>;

    /// The answer as a `Result`, whatever the function returns.
    trait IntoResult {
        fn into_result(self) -> anyhow::Result<Map>;
    }
    impl IntoResult for Map {
        fn into_result(self) -> anyhow::Result<Map> {
            Ok(self)
        }
    }
    impl IntoResult for anyhow::Result<Map> {
        fn into_result(self) -> anyhow::Result<Map> {
            self
        }
    }

    /// A server that answers `POST /chunk-deltas/check`: the first `fail`
    /// requests with 500, the rest with `body`. Counts the requests.
    async fn stub(fail: usize, body: &'static str) -> (String, Arc<AtomicUsize>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let seen = Arc::new(AtomicUsize::new(0));
        let count = seen.clone();
        tokio::spawn(async move {
            while let Ok((mut s, _)) = listener.accept().await {
                let count = count.clone();
                tokio::spawn(async move {
                    // Read the head, then the whole body.
                    let mut buf = Vec::new();
                    let mut tmp = [0u8; 65536];
                    let head_end = loop {
                        let n = s.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                            break i + 4;
                        }
                    };
                    let head = String::from_utf8_lossy(&buf[..head_end]).to_lowercase();
                    let len: usize = head
                        .lines()
                        .find_map(|l| l.strip_prefix("content-length:"))
                        .and_then(|v| v.trim().parse().ok())
                        .unwrap_or(0);
                    while buf.len() < head_end + len {
                        let n = s.read(&mut tmp).await.unwrap_or(0);
                        if n == 0 {
                            return;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                    }
                    let nth = count.fetch_add(1, Ordering::SeqCst);
                    let reply = if nth < fail {
                        "HTTP/1.1 500 Internal Server Error\r\ncontent-length: 0\r\nconnection: close\r\n\r\n".to_string()
                    } else {
                        format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        )
                    };
                    let _ = s.write_all(reply.as_bytes()).await;
                });
            }
        });
        (format!("http://{addr}/repo"), seen)
    }

    fn ids(n: usize) -> Vec<Oid> {
        (0..n).map(|i| Oid::hash(&i.to_le_bytes())).collect()
    }

    #[tokio::test]
    async fn a_failed_difference_query_is_asked_again() {
        let piece = Oid::hash(b"piece");
        let base = Oid::hash(b"base");
        let body: &'static str =
            Box::leak(format!(r#"{{"{}":"{}"}}"#, piece.to_hex(), base.to_hex()).into_boxed_str());
        let (url, seen) = stub(1, body).await;
        let client = crate::ProtocolClient::new(url);
        let map = client
            .check_chunk_deltas(&[piece])
            .await
            .into_result()
            .unwrap();
        assert_eq!(map.get(&piece), Some(&base), "the second answer is used");
        assert_eq!(seen.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_difference_query_that_keeps_failing_is_an_error_not_an_empty_answer() {
        let (url, _) = stub(usize::MAX, "{}").await;
        let client = crate::ProtocolClient::new(url);
        let got = client.check_chunk_deltas(&ids(3)).await.into_result();
        assert!(got.is_err(), "an error, never an empty map: {got:?}");
    }

    #[tokio::test]
    async fn ten_thousand_and_one_ids_go_in_two_queries() {
        let (url, seen) = stub(0, "{}").await;
        let client = crate::ProtocolClient::new(url);
        let map = client
            .check_chunk_deltas(&ids(10_001))
            .await
            .into_result()
            .unwrap();
        assert!(map.is_empty());
        assert_eq!(seen.load(Ordering::SeqCst), 2, "batches of 10,000");
    }

    #[tokio::test]
    async fn ten_thousand_and_one_piece_checks_go_in_two_queries() {
        let (url, seen) = stub(0, "[]").await;
        let client = crate::ProtocolClient::new(url);
        let hex: Vec<String> = ids(10_001).iter().map(Oid::to_hex).collect();
        let missing = client.check_chunks_exist(&hex).await.unwrap();
        assert!(missing.is_empty());
        assert_eq!(seen.load(Ordering::SeqCst), 2, "batches of 10,000");
    }
}
