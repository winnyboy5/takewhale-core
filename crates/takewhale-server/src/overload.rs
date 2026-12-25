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
//! its work while streaming) has been sent. A client that reads nothing for
//! [`IDLE_LIMIT`] has its transfer ended with an error, so it cannot keep a
//! share for good.
//!
//! Browse downloads of whole files have a memory budget of their own, the
//! same size as the upload one, so slow downloads cannot starve uploads.

use axum::body::{Body, Bytes};
use axum::extract::{Request, State};
use axum::http::{StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use futures::StreamExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::task::{Context, Poll, Wake, Waker};
use std::time::Duration;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

use crate::state::AppState;

const MIB: u64 = 1024 * 1024;
/// What a busy answer asks the client to wait, in seconds.
const RETRY_AFTER_SECS: &str = "1";
/// #184: how many whole-file reads may run at once. Each holds its whole file
/// in memory before its size is known.
pub(crate) const WHOLE_READ_TURNS: usize = 8;
/// The largest piece of a streamed response handed to hyper. It asks for more
/// only once little is left buffered, so a client must drain about one piece
/// within [`IDLE_LIMIT`]: about 1 KiB/s at this size.
const PIECE: usize = 64 * 1024;
/// How long a client may read nothing before its transfer is ended.
pub const IDLE_LIMIT: Duration = Duration::from_secs(60);

/// The server's limits on costly work, and how often it said it was busy.
pub struct LoadLimits {
    pack_jobs: Arc<Semaphore>,
    upload_mib: Arc<Semaphore>,
    browse_mib: Arc<Semaphore>,
    whole_reads: Arc<Semaphore>,
    upload_budget_mib: u32,
    wait: Duration,
    idle_limit: Duration,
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
            browse_mib: Arc::new(Semaphore::new(upload_budget_mib as usize)),
            whole_reads: Arc::new(Semaphore::new(WHOLE_READ_TURNS)),
            upload_budget_mib,
            wait,
            idle_limit: IDLE_LIMIT,
            shed: AtomicU64::new(0),
        }
    }

    /// End a transfer whose client has read nothing for `limit`.
    pub fn with_idle_limit(mut self, limit: Duration) -> Self {
        self.idle_limit = limit;
        self
    }

    /// The turns for whole-file reads.
    pub(crate) fn whole_reads(&self) -> &Arc<Semaphore> {
        &self.whole_reads
    }

    pub(crate) fn idle_limit(&self) -> Duration {
        self.idle_limit
    }

    pub(crate) fn upload_budget_bytes(&self) -> u64 {
        u64::from(self.upload_budget_mib) * MIB
    }

    /// Memory for a `bytes`-long browse body, or `None` when it does not come
    /// free within the wait. A body larger than the whole budget takes all of
    /// it. It takes all or nothing and gives up after the wait, so it cannot
    /// deadlock.
    pub(crate) async fn browse_share(&self, bytes: u64) -> Option<OwnedSemaphorePermit> {
        let mib = share_mib(bytes, self.upload_budget_mib);
        let free = Arc::clone(&self.browse_mib).acquire_many_owned(mib);
        let got = tokio::time::timeout(self.wait, free)
            .await
            .ok()
            .and_then(Result::ok);
        if got.is_none() {
            self.shed.fetch_add(1, Ordering::Relaxed);
        }
        got
    }

    /// Browse MiB free right now.
    #[cfg(test)]
    pub(crate) fn free_browse_mib(&self) -> usize {
        self.browse_mib.available_permits()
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

/// The share for a body of `bytes`: at least 1 MiB, at most the whole budget.
fn share_mib(bytes: u64, budget: u32) -> u32 {
    u32::try_from(bytes.div_ceil(MIB))
        .unwrap_or(u32::MAX)
        .clamp(1, budget)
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
        .map_or(budget, |len| share_mib(len, budget));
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
    // A streamed body keeps the share until it has been sent (or dropped).
    let body = guard_stream(body, permit, limits.idle_limit);
    Response::from_parts(parts, body)
}

/// Since when the client has had the next move; `None` while the server is
/// producing the next piece.
struct IdleSince(Mutex<Option<Instant>>);

/// Passes a wake on, and starts the client's clock: a piece is ready.
struct ClockWaker {
    clock: Arc<IdleSince>,
    client: Waker,
}

impl Wake for ClockWaker {
    fn wake(self: Arc<Self>) {
        *lock(&self.clock.0) = Some(Instant::now());
        self.client.wake_by_ref();
    }
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// The next piece of a buffer too large to hand out whole. A copy: a stalled
/// connection still holding it must not keep the whole buffer alive after a
/// cut.
fn cut_piece(rest: &mut Bytes) -> Bytes {
    Bytes::copy_from_slice(&rest.split_to(rest.len().min(PIECE)))
}

/// Sends `body`, keeping `held` until it has been sent or dropped. When the
/// client reads nothing for `limit`, both are dropped and the stream fails, so
/// a cut transfer is never taken for a complete one. Time spent waiting for the
/// server's next piece does not count.
///
/// The limit is watched by a task of its own: a client that stops reading also
/// stops the body being polled.
pub(crate) fn guard_stream<H: Send + 'static>(body: Body, held: H, limit: Duration) -> Body {
    // The producer's piece not yet handed out is kept with the stream, so a cut
    // drops it too.
    let live = Arc::new(Mutex::new(Some((
        body.into_data_stream(),
        Bytes::new(),
        held,
    ))));
    let clock = Arc::new(IdleSince(Mutex::new(Some(Instant::now()))));
    let (watched, watched_clock) = (Arc::clone(&live), Arc::clone(&clock));
    let watchdog = tokio::spawn(async move {
        loop {
            let next_look = {
                let mut live = lock(&watched);
                if live.is_none() {
                    return;
                }
                match *lock(&watched_clock.0) {
                    Some(since) if since.elapsed() >= limit => {
                        live.take();
                        tracing::warn!("ending a transfer: the client stopped reading");
                        return;
                    }
                    Some(since) => since + limit,
                    None => Instant::now() + limit / 4,
                }
            };
            tokio::time::sleep_until(next_look).await;
        }
    });
    let stop = StopOnDrop(watchdog.abort_handle());
    let mut over = false;
    Body::from_stream(futures::stream::poll_fn(move |cx| {
        let _stop = &stop;
        if over {
            return Poll::Ready(None);
        }
        let mut live = lock(&live);
        let Some((stream, rest, _)) = live.as_mut() else {
            over = true;
            return Poll::Ready(Some(Err(axum::Error::new(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "the client stopped reading",
            )))));
        };
        if !rest.is_empty() {
            *lock(&clock.0) = Some(Instant::now());
            return Poll::Ready(Some(Ok(cut_piece(rest))));
        }
        *lock(&clock.0) = None;
        let waker = Waker::from(Arc::new(ClockWaker {
            clock: Arc::clone(&clock),
            client: cx.waker().clone(),
        }));
        let mut polled = stream.poll_next_unpin(&mut Context::from_waker(&waker));
        match &mut polled {
            Poll::Ready(Some(Ok(piece))) => {
                *lock(&clock.0) = Some(Instant::now());
                if piece.len() > PIECE {
                    *rest = std::mem::take(piece);
                    *piece = cut_piece(rest);
                }
            }
            Poll::Ready(_) => {
                over = true;
                live.take();
            }
            Poll::Pending => {}
        }
        polled
    }))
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
            .with_idle_limit(Duration::from_millis(200)));
        let _unread = router.clone().oneshot(put_req("/pack", 0)).await.unwrap();
        assert_eq!(state.load.free_pack_jobs(), 0);
        tokio::time::sleep(Duration::from_millis(400)).await;
        assert_eq!(state.load.free_pack_jobs(), 1);
    }

    /// A stream that yields one piece every 90 s, four times.
    fn slow_producer() -> Body {
        Body::from_stream(futures::stream::unfold(0, |n| async move {
            if n == 4 {
                return None;
            }
            tokio::time::sleep(Duration::from_secs(90)).await;
            Some((
                Ok::<_, std::io::Error>(axum::body::Bytes::from_static(b"pack")),
                n + 1,
            ))
        }))
    }

    fn slow_app() -> (Router, Arc<AppState>) {
        let tmp = tempfile::tempdir().unwrap().keep();
        let mut state = AppState::new(tmp);
        state.load = Arc::new(
            LoadLimits::new(1, 8, Duration::from_millis(50))
                .with_idle_limit(Duration::from_secs(60)),
        );
        let state = Arc::new(state);
        let router = Router::new().route(
            "/pack",
            put(|| async { slow_producer() }).layer(axum::middleware::from_fn_with_state(
                Arc::clone(&state),
                pack_gate,
            )),
        );
        (router, state)
    }

    /// The limit counts only time the client is not reading: a transfer that
    /// takes far longer keeps its share while it is read, however slowly the
    /// server produces it.
    #[tokio::test(start_paused = true)]
    async fn a_long_transfer_keeps_its_share_while_it_is_read() {
        let (router, state) = slow_app();
        let resp = router.oneshot(put_req("/pack", 0)).await.unwrap();
        let mut body = resp.into_body().into_data_stream();
        let mut pieces = 0;
        // Bounded, so a transfer cut while the server is producing fails the
        // test instead of hanging it.
        let hour = Duration::from_secs(3600);
        while let Some(piece) = tokio::time::timeout(hour, body.next()).await.unwrap() {
            piece.unwrap();
            pieces += 1;
            if pieces < 4 {
                assert_eq!(state.load.free_pack_jobs(), 0, "after piece {pieces}");
            }
        }
        assert_eq!(pieces, 4);
        drop(body);
        assert_eq!(state.load.free_pack_jobs(), 1);
    }

    /// However large the producer's pieces are, a slow client only has to
    /// drain a small one within the limit.
    #[tokio::test]
    async fn a_large_piece_is_handed_out_in_small_ones() {
        let data: Vec<u8> = (0..1024 * 1024 + 5).map(|i| i as u8).collect();
        let body = guard_stream(Body::from(data.clone()), (), IDLE_LIMIT);
        let pieces: Vec<Bytes> = body.into_data_stream().map(|p| p.unwrap()).collect().await;
        assert!(pieces.iter().all(|p| p.len() <= PIECE));
        assert_eq!(pieces.concat(), data);
    }

    /// A transfer cut for idleness ends in an error: a clean end would look
    /// complete to the client.
    #[tokio::test(start_paused = true)]
    async fn a_stream_left_unread_ends_in_an_error() {
        let (router, state) = slow_app();
        let resp = router.oneshot(put_req("/pack", 0)).await.unwrap();
        tokio::time::sleep(Duration::from_secs(90)).await;
        assert_eq!(state.load.free_pack_jobs(), 1);
        assert!(axum::body::to_bytes(resp.into_body(), 64).await.is_err());
    }
}
