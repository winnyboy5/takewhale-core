// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #183: the server says when it is too busy, instead of taking on more work.
//!
//! Two limits guard the work that costs the most:
//!
//! - **Pack jobs** (`GET` and `POST /objects/pack`): each walks history and
//!   builds or unpacks a pack. At most `TAKEWHALE_MAX_PACK_JOBS` run at once
//!   (default: the CPU count, at least 4). `POST /objects/want` only records
//!   the request, so it is not limited.
//! - **Upload memory** (`PUT` of a chunk, chunk delta, manifest or proxied
//!   pack): each body is held in memory whole. Bodies in flight may add up to
//!   `TAKEWHALE_UPLOAD_MEMORY_MB` (default 2048, or a quarter of the
//!   machine's memory if that is less), counted from their `Content-Length`
//!   before any byte is read.
//!
//! A request that cannot get its share within a short wait is answered
//! `503` with `Retry-After`, which the client waits out and retries (#131).
//! A share is held until a streamed response (a pack download, which does
//! its work while streaming) has been sent, or for at most [`SHARE_LIMIT`],
//! so a client that stops reading cannot keep one for good.

use axum::body::Body;
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures::StreamExt;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use tokio::sync::Semaphore;

use crate::state::AppState;

const MIB: u64 = 1024 * 1024;
/// What a busy answer asks the client to wait, in seconds.
const RETRY_AFTER_SECS: &str = "1";
/// The longest a streamed response keeps its share, by default.
pub const SHARE_LIMIT: Duration = Duration::from_secs(600);

/// The server's limits on costly work, and how often it said it was busy.
pub struct LoadLimits {
    pack_jobs: Arc<Semaphore>,
    upload_mib: Arc<Semaphore>,
    upload_budget_mib: u32,
    wait: Duration,
    share_limit: Duration,
    shed: AtomicU64,
}

impl LoadLimits {
    /// `pack_jobs` packs at once, `upload_budget_mib` MiB of upload bodies at
    /// once, and `wait` for a share before answering busy.
    pub fn new(pack_jobs: usize, upload_budget_mib: u32, wait: Duration) -> Self {
        let upload_budget_mib = upload_budget_mib.max(1);
        Self {
            pack_jobs: Arc::new(Semaphore::new(pack_jobs.max(1))),
            upload_mib: Arc::new(Semaphore::new(upload_budget_mib as usize)),
            upload_budget_mib,
            wait,
            share_limit: SHARE_LIMIT,
            shed: AtomicU64::new(0),
        }
    }

    /// Keep a streamed response's share for at most `limit`.
    pub fn with_share_limit(mut self, limit: Duration) -> Self {
        self.share_limit = limit;
        self
    }

    /// The limits from `TAKEWHALE_MAX_PACK_JOBS` and
    /// `TAKEWHALE_UPLOAD_MEMORY_MB`, or their defaults.
    pub fn from_env() -> Self {
        fn env<T: std::str::FromStr>(name: &str) -> Option<T> {
            std::env::var(name).ok()?.trim().parse().ok()
        }
        let cpus = std::thread::available_parallelism().map_or(4, |n| n.get());
        let quarter_of_memory = total_memory_mib().map_or(2048, |m| (m / 4).max(64));
        Self::new(
            env::<usize>("TAKEWHALE_MAX_PACK_JOBS")
                .filter(|n| *n > 0)
                .unwrap_or(cpus.max(4)),
            env::<u32>("TAKEWHALE_UPLOAD_MEMORY_MB")
                .filter(|n| *n > 0)
                .unwrap_or(quarter_of_memory.min(2048)),
            Duration::from_secs(1),
        )
    }

    /// Pack shares free right now.
    pub fn free_pack_jobs(&self) -> usize {
        self.pack_jobs.available_permits()
    }

    /// Upload MiB free right now.
    pub fn free_upload_mib(&self) -> usize {
        self.upload_mib.available_permits()
    }

    /// How many requests were answered busy since the server started.
    pub fn busy_answers(&self) -> u64 {
        self.shed.load(Ordering::Relaxed)
    }
}

/// Stops a timer task when the response it guards is done.
struct StopOnDrop(tokio::task::AbortHandle);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// The machine's memory in MiB, where the system says (Linux).
fn total_memory_mib() -> Option<u32> {
    let info = std::fs::read_to_string("/proc/meminfo").ok()?;
    let kib: u64 = info
        .lines()
        .find_map(|l| l.strip_prefix("MemTotal:"))?
        .trim()
        .trim_end_matches("kB")
        .trim()
        .parse()
        .ok()?;
    u32::try_from(kib / 1024).ok()
}

/// Route layer for pack work: one share per request.
pub(crate) async fn pack_gate(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    let limits = &state.load;
    gate(limits, &limits.pack_jobs, 1, req, next).await
}

/// Route layer for buffered uploads: a share per MiB of the declared body,
/// the whole budget when no length is declared; downloads are not limited.
pub(crate) async fn upload_gate(
    State(state): State<Arc<AppState>>,
    req: Request,
    next: Next,
) -> Response {
    // A download from the same path (GET, HEAD) passes straight through.
    if !matches!(
        *req.method(),
        axum::http::Method::PUT | axum::http::Method::POST
    ) {
        return next.run(req).await;
    }
    let limits = &state.load;
    let budget = limits.upload_budget_mib;
    let mib = req
        .headers()
        .get(header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.parse::<u64>().ok())
        .map_or(budget, |len| {
            u32::try_from(len.div_ceil(MIB))
                .unwrap_or(u32::MAX)
                .clamp(1, budget)
        });
    gate(limits, &limits.upload_mib, mib, req, next).await
}

async fn gate(
    limits: &LoadLimits,
    shares: &Arc<Semaphore>,
    n: u32,
    req: Request,
    next: Next,
) -> Response {
    let got = tokio::time::timeout(limits.wait, Arc::clone(shares).acquire_many_owned(n)).await;
    let Ok(Ok(permit)) = got else {
        let n = limits.shed.fetch_add(1, Ordering::Relaxed) + 1;
        // Once per hundred, so an overload does not flood the log.
        if n % 100 == 1 {
            tracing::warn!(path = %req.uri().path(), busy_answers = n, "server busy; asking clients to retry");
        }
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            [(header::RETRY_AFTER, RETRY_AFTER_SECS)],
            "the server is busy; try again shortly",
        )
            .into_response();
    };
    let (parts, body) = next.run(req).await.into_parts();
    // A body of known size (an upload's answer, an error) is ready: the work
    // is done, so the share goes back now and the body keeps its length.
    if axum::body::HttpBody::size_hint(&body).exact().is_some() {
        return Response::from_parts(parts, body);
    }
    // A streamed body keeps the share until it has been sent (or dropped),
    // or SHARE_LIMIT passes.
    let held = Arc::new(std::sync::Mutex::new(Some(permit)));
    let timer = Arc::downgrade(&held);
    let limit = limits.share_limit;
    let timer = tokio::spawn(async move {
        tokio::time::sleep(limit).await;
        if let Some(held) = timer.upgrade() {
            held.lock().unwrap_or_else(|e| e.into_inner()).take();
        }
    });
    // The body owns both: when it is done the share goes back and the timer
    // stops.
    let guard = (held, StopOnDrop(timer.abort_handle()));
    let body = Body::from_stream(body.into_data_stream().map(move |chunk| {
        let _held = &guard;
        chunk
    }));
    Response::from_parts(parts, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::Router;
    use axum::routing::put;
    use tower::ServiceExt;

    fn app(limits: LoadLimits) -> (Router, Arc<AppState>) {
        let tmp = tempfile::tempdir().unwrap().keep();
        let mut state = AppState::new(tmp);
        state.load = Arc::new(limits);
        let state = Arc::new(state);
        let router = Router::new()
            .route(
                "/up",
                put(|| async { "ok" }).layer(axum::middleware::from_fn_with_state(
                    Arc::clone(&state),
                    upload_gate,
                )),
            )
            .route(
                "/pack",
                put(|| async {
                    // Streamed, like a pack download.
                    Body::from_stream(futures::stream::iter([Ok::<_, std::io::Error>(
                        axum::body::Bytes::from_static(b"pack"),
                    )]))
                })
                .layer(axum::middleware::from_fn_with_state(
                    Arc::clone(&state),
                    pack_gate,
                )),
            );
        (router, state)
    }

    fn put_req(uri: &str, len: u64) -> Request {
        Request::builder()
            .method("PUT")
            .uri(uri)
            .header(header::CONTENT_LENGTH, len)
            .body(Body::empty())
            .unwrap()
    }

    /// Past its limit the server answers 503 with Retry-After; once the
    /// share is given back the same request goes through.
    #[tokio::test]
    async fn a_full_limit_answers_busy_until_a_share_is_free() {
        let (router, state) = app(LoadLimits::new(1, 8, Duration::from_millis(50)));

        // A pack job in flight: its response body is not yet sent.
        let first = router.clone().oneshot(put_req("/pack", 0)).await.unwrap();
        let busy = router.clone().oneshot(put_req("/pack", 0)).await.unwrap();
        assert_eq!(busy.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(busy.headers()[header::RETRY_AFTER], RETRY_AFTER_SECS);
        assert_eq!(state.load.busy_answers(), 1);
        assert_eq!(
            state.load.free_pack_jobs(),
            0,
            "held until the body is sent"
        );
        axum::body::to_bytes(first.into_body(), 64).await.unwrap();
        let again = router.clone().oneshot(put_req("/pack", 0)).await.unwrap();
        assert_eq!(again.status(), StatusCode::OK);

        // Uploads count MiB, and give them back once answered.
        let up = router
            .clone()
            .oneshot(put_req("/up", 6 * MIB))
            .await
            .unwrap();
        assert_eq!(up.status(), StatusCode::OK);
        assert_eq!(
            state.load.free_upload_mib(),
            8,
            "an answered upload holds nothing"
        );
        assert_eq!(
            up.headers()[header::CONTENT_LENGTH],
            "2",
            "a sized answer keeps its length"
        );
        let held = Arc::clone(&state.load.upload_mib)
            .acquire_many_owned(6)
            .await
            .unwrap();
        let fits = router
            .clone()
            .oneshot(put_req("/up", 2 * MIB))
            .await
            .unwrap();
        assert_eq!(fits.status(), StatusCode::OK);
        let over = router
            .clone()
            .oneshot(put_req("/up", 3 * MIB))
            .await
            .unwrap();
        assert_eq!(over.status(), StatusCode::SERVICE_UNAVAILABLE);
        drop(held);
        let after = router.oneshot(put_req("/up", 3 * MIB)).await.unwrap();
        assert_eq!(after.status(), StatusCode::OK);
    }

    /// A client that stops reading a streamed answer gives its share back
    /// after the share limit, so it cannot lock others out for good.
    #[tokio::test]
    async fn an_unread_stream_gives_its_share_back_after_the_limit() {
        let (router, state) = app(LoadLimits::new(1, 8, Duration::from_millis(50))
            .with_share_limit(Duration::from_millis(200)));
        let _unread = router.clone().oneshot(put_req("/pack", 0)).await.unwrap();
        assert_eq!(state.load.free_pack_jobs(), 0);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(state.load.free_pack_jobs(), 1);
    }
}
