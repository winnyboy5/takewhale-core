// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! A push with more small files than one request may carry goes in several
//! packs. Its own test binary: the pack limit is a process-wide env variable.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, Once};

use axum::body::{Body, to_bytes};
use axum::extract::{Request, State};
use axum::http::StatusCode;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tempfile::TempDir;
use tokio::net::TcpListener;

use takewhale_protocol::{ProtocolClient, PushPhase, PushProgress, RefUpdate};
use takewhale_storage::{LocalBackend, StorageBackend};
use takewhale_versioning::{
    Commit, FileMode, ObjectDatabase, ObjectType, Oid, RefDatabase, Signature, StreamingPackReader,
    Tree, TreeEntry,
};

const LIMIT: u64 = 64 * 1024;
/// The limit counts file content; a pack also has headers and an index.
const REQUEST_CAP: u64 = LIMIT + 4096;
const FILE_SIZE: usize = 8 * 1024;
const FILES: usize = 40;
const REPO: &str = "many-packs";

fn small_packs() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        takewhale_test_utils::set_var("TAKEWHALE_METADATA_PACK_BYTES", LIMIT.to_string())
    });
}

/// Size and object ids of one pack request.
type Pack = (u64, Vec<Oid>);

/// What the server was asked.
#[derive(Clone, Default)]
struct Spy {
    packs: Arc<Mutex<Vec<Pack>>>,
    /// Which pack request (counted from 1) gets a 400; 0 for none.
    refuse: Arc<AtomicUsize>,
    verifies: Arc<AtomicUsize>,
    /// Answer every integrity check with a 400.
    fail_verify: Arc<AtomicBool>,
}

impl Spy {
    fn take(&self) -> Vec<Pack> {
        std::mem::take(&mut *self.packs.lock().unwrap())
    }
}

async fn spy_layer(State(spy): State<Spy>, req: Request, next: Next) -> Response {
    let path = req.uri().path();
    if path.ends_with("/objects/verify-integrity") {
        spy.verifies.fetch_add(1, Ordering::SeqCst);
        if spy.fail_verify.load(Ordering::SeqCst) {
            let _ = to_bytes(req.into_body(), usize::MAX).await;
            return StatusCode::BAD_REQUEST.into_response();
        }
    }
    if !(req.method() == "POST" && path.ends_with("/objects/pack")) {
        return next.run(req).await;
    }
    // The body is read before any refusal, so the client sees the status and
    // not a reset connection.
    let (parts, body) = req.into_parts();
    let bytes = to_bytes(body, usize::MAX).await.unwrap();
    let mut oids = Vec::new();
    let mut reader = StreamingPackReader::new(&bytes[..]).await.unwrap();
    while let Some(object) = reader.next_object().await {
        oids.push(object.unwrap().0);
    }
    let number = {
        let mut packs = spy.packs.lock().unwrap();
        packs.push((bytes.len() as u64, oids));
        packs.len()
    };
    if bytes.len() as u64 > REQUEST_CAP {
        return StatusCode::PAYLOAD_TOO_LARGE.into_response();
    }
    if number == spy.refuse.load(Ordering::SeqCst) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    next.run(Request::from_parts(parts, Body::from(bytes)))
        .await
}

/// Storage opened the way the server opens it.
async fn server_storage(repo_path: &Path) -> Arc<dyn StorageBackend> {
    let inner: Arc<dyn StorageBackend> = Arc::new(
        LocalBackend::new(repo_path.join(".takewhale"))
            .await
            .unwrap(),
    );
    let ns = takewhale_storage::sanitize_namespace(REPO);
    Arc::new(takewhale_storage::NamespacedBackend::new(inner, ns).unwrap())
}

struct Setup {
    _server_dir: TempDir,
    _client_dir: TempDir,
    server_repo: PathBuf,
    client: ProtocolClient,
    spy: Spy,
    odb: ObjectDatabase,
    commit: Oid,
    files: Vec<(Oid, Vec<u8>)>,
}

/// Bytes that differ everywhere, from a seed.
fn content(seed: usize) -> Vec<u8> {
    let mut x = (seed as u64 + 1).wrapping_mul(0x9E37_79B9_7F4A_7C15);
    (0..FILE_SIZE)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 32) as u8
        })
        .collect()
}

async fn setup(file_count: usize) -> Setup {
    small_packs();
    let server_dir = TempDir::new().unwrap();
    let client_dir = TempDir::new().unwrap();
    let repos = server_dir.path().join("repos");
    let server_repo = repos.join(REPO);
    tokio::fs::create_dir_all(server_repo.join(".takewhale/refs/heads"))
        .await
        .unwrap();

    let spy = Spy::default();
    let state = Arc::new(takewhale_server::AppState::new(repos));
    let app = takewhale_server::create_router(state)
        .layer(axum::middleware::from_fn_with_state(spy.clone(), spy_layer));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = ProtocolClient::new(format!("http://{}/{REPO}", listener.local_addr().unwrap()));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let storage: Arc<dyn StorageBackend> =
        Arc::new(LocalBackend::new(client_dir.path()).await.unwrap());
    let odb = ObjectDatabase::new(storage, 1000);
    let mut tree = Tree::new();
    let mut files = Vec::new();
    for i in 0..file_count {
        let data = content(i);
        let oid = odb.write(ObjectType::Blob, &data).await.unwrap();
        tree.add_entry(TreeEntry::new(
            format!("file{i:03}.bin"),
            FileMode::Regular,
            oid,
        ));
        files.push((oid, data));
    }
    let tree_oid = tree.write(&odb).await.unwrap();
    let who = Signature::now("Test User".into(), "test@example.com".into());
    let commit = Commit::new(tree_oid, who.clone(), who, "many files".into())
        .write(&odb)
        .await
        .unwrap();

    Setup {
        _server_dir: server_dir,
        _client_dir: client_dir,
        server_repo,
        client,
        spy,
        odb,
        commit,
        files,
    }
}

impl Setup {
    fn updates(&self) -> Vec<RefUpdate> {
        vec![RefUpdate {
            name: "refs/heads/main".into(),
            old_oid: None,
            new_oid: self.commit.to_hex(),
            delete: false,
        }]
    }

    async fn server_branch(&self) -> Option<Oid> {
        RefDatabase::new(self.server_repo.join(".takewhale"))
            .read("refs/heads/main")
            .await
            .ok()
            .and_then(|r| r.oid)
    }

    async fn assert_server_files(&self) {
        // A new database each time: nothing cached.
        let odb =
            ObjectDatabase::with_smart_compression(server_storage(&self.server_repo).await, 1000);
        for (oid, data) in &self.files {
            assert_eq!(&odb.read(oid).await.unwrap(), data, "{oid}");
        }
    }

    async fn damage(&self, oid: &Oid) {
        let storage = server_storage(&self.server_repo).await;
        let mut stored = storage.get(&oid.to_hex()).await.unwrap().to_vec();
        *stored.last_mut().unwrap() ^= 0xFF;
        storage.put(&oid.to_hex(), &stored).await.unwrap();
    }
}

fn assert_split(packs: &[Pack]) {
    assert!(packs.len() > 1, "one pack only");
    for (size, _) in packs {
        assert!(*size <= REQUEST_CAP, "pack of {size} bytes");
    }
}

#[tokio::test]
async fn push_sends_several_packs() {
    let s = setup(FILES).await;
    let (response, stats) = s.client.push(&s.odb, s.updates(), false).await.unwrap();
    assert!(response.success, "{response:?}");
    let packs = s.spy.take();
    assert_split(&packs);
    assert_eq!(
        stats.bytes_uploaded as u64,
        packs.iter().map(|p| p.0).sum::<u64>()
    );
    assert_eq!(s.server_branch().await, Some(s.commit));
    s.assert_server_files().await;
}

#[tokio::test]
async fn push_with_progress_sends_several_packs() {
    let s = setup(FILES).await;
    let events: Mutex<Vec<PushProgress>> = Mutex::new(Vec::new());
    let (response, _) = s
        .client
        .push_with_progress(&s.odb, s.updates(), false, false, |p| {
            events.lock().unwrap().push(p)
        })
        .await
        .unwrap();
    assert!(response.success, "{response:?}");
    assert_split(&s.spy.take());
    assert_eq!(s.server_branch().await, Some(s.commit));
    s.assert_server_files().await;

    let events = events.into_inner().unwrap();
    let first_upload = events
        .iter()
        .position(|p| p.phase == PushPhase::Uploading)
        .unwrap();
    let uploads = &events[first_upload..];
    assert!(uploads.iter().all(|p| p.phase == PushPhase::Uploading));
    assert!(uploads.windows(2).all(|w| w[0].current <= w[1].current));
    let (last, before) = uploads.split_last().unwrap();
    assert_eq!(last.current, last.total);
    for p in before {
        assert!(p.current < p.total, "{} of {}", p.current, p.total);
    }
}

#[tokio::test]
async fn a_push_succeeds_when_the_server_cannot_be_asked() {
    let s = setup(FILES).await;
    s.spy.fail_verify.store(true, Ordering::SeqCst);
    let (response, _) = s.client.push(&s.odb, s.updates(), false).await.unwrap();
    assert!(response.success, "{response:?}");
    assert!(s.spy.verifies.load(Ordering::SeqCst) > 0);
    assert_split(&s.spy.take());
    assert_eq!(s.server_branch().await, Some(s.commit));
    s.assert_server_files().await;
}

#[tokio::test]
async fn repair_counts_the_packs_that_arrived_before_a_refused_one() {
    let s = setup(FILES).await;
    s.client.push(&s.odb, s.updates(), false).await.unwrap();
    s.spy.take();
    for (oid, _) in &s.files {
        s.damage(oid).await;
    }
    s.spy.refuse.store(2, Ordering::SeqCst);

    let report = s
        .client
        .repair_remote(&s.odb, vec![s.commit])
        .await
        .unwrap();
    let packs = s.spy.take();
    assert_eq!(packs.len(), 2);
    let arrived = packs[0].1.len();
    assert_eq!(
        (report.repaired, report.unrepairable.len()),
        (arrived, FILES - arrived),
        "{:?}",
        report.unrepairable
    );
}

/// The third pack is refused, so the branch does not move and two packs are on
/// the server. Returns what was sent before the refusal.
async fn interrupted_push() -> (Setup, Vec<Pack>) {
    let s = setup(FILES).await;
    s.spy.refuse.store(3, Ordering::SeqCst);
    s.client
        .push(&s.odb, s.updates(), false)
        .await
        .expect_err("the third pack is refused");
    assert_eq!(s.server_branch().await, None);
    s.spy.refuse.store(0, Ordering::SeqCst);
    let first = s.spy.take();
    assert_eq!(first.len(), 3);
    (s, first)
}

#[tokio::test]
async fn a_second_push_does_not_resend_arrived_packs() {
    let (s, first) = interrupted_push().await;
    let (response, stats) = s.client.push(&s.odb, s.updates(), false).await.unwrap();
    assert!(response.success, "{response:?}");

    let second = s.spy.take();
    let arrived: HashSet<Oid> = first[..2].iter().flat_map(|p| p.1.clone()).collect();
    assert!(!second.is_empty());
    assert!(
        second
            .iter()
            .all(|p| p.1.iter().all(|o| !arrived.contains(o)))
    );
    assert_eq!(
        stats.bytes_uploaded as u64,
        second.iter().map(|p| p.0).sum::<u64>(),
        "a skipped pack counts nothing"
    );
    assert_eq!(s.server_branch().await, Some(s.commit));
    s.assert_server_files().await;
}

/// The pack holding `damaged` is sent again, the one holding `intact` is not,
/// and the server's copy is right afterwards.
async fn resends_the_damaged_pack(s: Setup, damaged: Oid, intact: Oid) {
    s.damage(&damaged).await;

    let (response, _) = s.client.push(&s.odb, s.updates(), false).await.unwrap();
    assert!(response.success, "{response:?}");

    let sent: HashSet<Oid> = s.spy.take().into_iter().flat_map(|p| p.1).collect();
    assert!(sent.contains(&damaged));
    assert!(!sent.contains(&intact), "an intact pack was sent again");
    assert_eq!(s.server_branch().await, Some(s.commit));
    s.assert_server_files().await;
}

#[tokio::test]
async fn a_second_push_resends_a_pack_with_a_damaged_object() {
    let (s, first) = interrupted_push().await;
    // A file in the middle of the first pack.
    resends_the_damaged_pack(s, first[0].1[2], first[1].1[0]).await;
}

#[tokio::test]
async fn a_second_push_resends_a_pack_with_a_damaged_last_object() {
    let (s, first) = interrupted_push().await;
    // The object the single first question asks about.
    let last = *first[1].1.last().unwrap();
    resends_the_damaged_pack(s, last, first[0].1[2]).await;
}

#[tokio::test]
async fn repair_remote_sends_several_packs() {
    let s = setup(FILES).await;
    s.client.push(&s.odb, s.updates(), false).await.unwrap();
    s.spy.take();
    for (oid, _) in &s.files {
        s.damage(oid).await;
    }

    let report = s
        .client
        .repair_remote(&s.odb, vec![s.commit])
        .await
        .unwrap();
    assert_eq!(
        (report.repaired, report.unrepairable.len()),
        (FILES, 0),
        "{:?}",
        report.unrepairable
    );
    assert_split(&s.spy.take());
    s.assert_server_files().await;
}

#[tokio::test]
async fn a_push_in_one_pack_asks_nothing_extra() {
    let s = setup(2).await;
    let (response, _) = s.client.push(&s.odb, s.updates(), false).await.unwrap();
    assert!(response.success, "{response:?}");
    assert_eq!(s.spy.take().len(), 1);
    assert_eq!(s.spy.verifies.load(Ordering::SeqCst), 0);
    s.assert_server_files().await;
}
