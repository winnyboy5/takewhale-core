// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! A piece that two jobs meet at the same time is stored once, and no file
//! is staged whose pieces cannot be read.

use async_trait::async_trait;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use takewhale_storage::mock::MockBackend;
use takewhale_storage::{PutOutcome, StorageBackend};
use takewhale_versioning::{ChunkStrategy, ObjectDatabase, ObjectType, Oid};

const PIECE: usize = 256 * 1024;
const UNIT: usize = 4 * 1024 * 1024;

fn noise(seed: u64, len: usize) -> Vec<u8> {
    let mut x = seed * 2 + 1;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

fn base() -> Vec<u8> {
    noise(1, UNIT)
}

/// `base()` with one small edit in every piece, so they are stored as
/// differences.
fn edited() -> Vec<u8> {
    let mut v = base();
    for k in (1000..UNIT).step_by(PIECE) {
        v[k..k + 64].fill(7);
    }
    v
}

/// `first`, then bytes nothing else holds.
fn file_with(mut first: Vec<u8>, seed: u64) -> Vec<u8> {
    first.extend(noise(seed, UNIT / 2));
    first
}

/// The piece id of a `chunks/` or `chunk-deltas/` payload key.
fn piece_of(key: &str) -> Option<&str> {
    let id = key
        .strip_prefix("chunks/")
        .or_else(|| key.strip_prefix("chunk-deltas/"))?;
    (!id.ends_with(".meta")).then_some(id)
}

/// Holds the first write under a prefix until `release()`, until another job
/// asks whether that piece is a difference (when `release_on_ask`), or until
/// `limit` has passed. A fixed job no longer asks, so the limit ends the hold.
#[derive(Debug, Default)]
struct Gate {
    inner: MockBackend,
    hold: Mutex<Option<Hold>>,
    /// The id of the held piece.
    held: Mutex<Option<String>>,
    released: AtomicBool,
    writes: Mutex<Vec<String>>,
}

#[derive(Debug, Clone)]
struct Hold {
    prefix: &'static str,
    release_on_ask: bool,
    limit: Duration,
    fail: bool,
}

impl Gate {
    fn arm(&self, prefix: &'static str, release_on_ask: bool, limit_secs: u64, fail: bool) {
        *self.hold.lock().unwrap() = Some(Hold {
            prefix,
            release_on_ask,
            limit: Duration::from_secs(limit_secs),
            fail,
        });
    }

    fn release(&self) {
        self.released.store(true, Ordering::SeqCst);
    }

    fn held(&self) -> Option<String> {
        self.held.lock().unwrap().clone()
    }

    async fn gate(&self, key: &str) -> anyhow::Result<()> {
        let Some(id) = piece_of(key) else {
            return Ok(());
        };
        self.writes.lock().unwrap().push(key.to_string());
        let hold = self.hold.lock().unwrap().clone();
        let Some(hold) = hold.filter(|h| key.starts_with(h.prefix)) else {
            return Ok(());
        };
        {
            let mut held = self.held.lock().unwrap();
            if held.is_some() {
                return Ok(());
            }
            *held = Some(id.to_string());
        }
        let started = Instant::now();
        while !self.released.load(Ordering::SeqCst) && started.elapsed() < hold.limit {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        anyhow::ensure!(!hold.fail, "the write failed");
        Ok(())
    }

    /// No piece was written twice, and none is stored in both forms.
    async fn assert_stored_once(&self, what: &str) {
        let writes = self.writes.lock().unwrap().clone();
        let mut ids = std::collections::HashSet::new();
        let twice: Vec<_> = writes
            .iter()
            .filter(|k| !ids.insert(piece_of(k).unwrap().to_string()))
            .collect();
        assert!(
            twice.is_empty(),
            "{what}: {} pieces encoded and stored twice, first {}",
            twice.len(),
            twice[0]
        );
    }

    /// The held piece is stored as a difference and not in full.
    async fn assert_held_is_a_difference(&self, what: &str) {
        let id = self.held().expect("fixture: a write was held");
        let meta = format!("chunk-deltas/{id}.meta");
        let full = format!("chunks/{id}");
        assert!(
            self.inner.exists(&meta).await.unwrap() && !self.inner.exists(&full).await.unwrap(),
            "{what}: the held piece is not stored as a difference only"
        );
    }

    /// A difference over the held piece is in the store.
    async fn has_difference_over_held(&self) -> bool {
        let Some(id) = self.held() else {
            return false;
        };
        let over = format!("base:{id}");
        for key in self.inner.list_objects("chunk-deltas/").await.unwrap() {
            if key.ends_with(".meta") && self.inner.get(&key).await.unwrap() == over.as_bytes() {
                return true;
            }
        }
        false
    }
}

#[async_trait]
impl StorageBackend for Gate {
    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
        self.inner.get(key).await
    }
    async fn get_range(&self, key: &str, offset: u64, len: u64) -> anyhow::Result<Vec<u8>> {
        self.inner.get_range(key, offset, len).await
    }
    async fn put(&self, key: &str, data: &[u8]) -> anyhow::Result<()> {
        self.gate(key).await?;
        self.inner.put(key, data).await
    }
    async fn put_new(&self, key: &str, data: &[u8]) -> anyhow::Result<PutOutcome> {
        self.gate(key).await?;
        self.inner.put_new(key, data).await
    }
    async fn exists(&self, key: &str) -> anyhow::Result<bool> {
        let found = self.inner.exists(key).await;
        let release_on_ask = self
            .hold
            .lock()
            .unwrap()
            .as_ref()
            .is_some_and(|h| h.release_on_ask);
        if release_on_ask
            && self
                .held()
                .is_some_and(|id| key == format!("chunk-deltas/{id}.meta"))
        {
            self.release();
        }
        found
    }
    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        self.inner.delete(key).await
    }
    async fn list_objects(&self, prefix: &str) -> anyhow::Result<Vec<String>> {
        self.inner.list_objects(prefix).await
    }
    async fn head(&self, key: &str) -> anyhow::Result<Option<u64>> {
        self.inner.head(key).await
    }
}

fn new_odb(gate: &Arc<Gate>) -> ObjectDatabase {
    ObjectDatabase::with_optimizations(
        gate.clone(),
        10_000_000,
        Some(ChunkStrategy::Fixed { size: PIECE }),
        true,
        0,
    )
}

#[derive(Debug, Clone, Copy)]
enum Writer {
    Sequential,
    Parallel,
    FromFile,
}

async fn add(odb: ObjectDatabase, how: Writer, data: Vec<u8>) -> anyhow::Result<Oid> {
    match how {
        Writer::Sequential => {
            odb.write_chunked(ObjectType::Blob, &data, "asset.psd")
                .await
        }
        Writer::Parallel => {
            odb.write_chunked_parallel(ObjectType::Blob, &data, "asset.psd")
                .await
        }
        Writer::FromFile => {
            let dir = tempfile::tempdir()?;
            let path = dir.path().join("asset.psd");
            std::fs::write(&path, &data)?;
            odb.write_chunked_from_file(&path, "asset.psd", None, None)
                .await
        }
    }
}

async fn wait_until(what: &str, mut done: impl AsyncFnMut() -> bool) {
    let started = Instant::now();
    while !done().await {
        assert!(
            started.elapsed() < Duration::from_secs(20),
            "fixture: {what}"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

async fn assert_reads_back(gate: &Arc<Gate>, oid: &Oid, data: &[u8], what: &str) {
    let got = new_odb(gate).read(oid).await;
    assert!(
        got.as_ref().is_ok_and(|g| g == data),
        "{what} does not read back: {:?}",
        got.err()
    );
}

/// A database that already holds `base()`, cut the way `how` cuts it.
async fn with_base(gate: &Arc<Gate>, how: Writer) -> ObjectDatabase {
    let odb = new_odb(gate);
    add(odb.clone(), how, base()).await.unwrap();
    gate.writes.lock().unwrap().clear();
    odb
}

/// A piece repeats in one file while its base is still being written. A second
/// worker would find the difference unreadable and write the piece again.
async fn repeated_piece(how: Writer) {
    let what = format!("{how:?}");
    let gate = Arc::new(Gate::default());
    gate.arm("chunks/", false, 2, false);
    let mut data = base();
    data.extend(edited().repeat(2));
    let oid = add(new_odb(&gate), how, data.clone()).await.unwrap();
    gate.assert_stored_once(&what).await;
    assert_reads_back(&gate, &oid, &data, &what).await;
}

#[tokio::test]
async fn a_piece_repeated_in_one_file_is_stored_once() {
    repeated_piece(Writer::Parallel).await;
}

#[tokio::test]
async fn a_piece_repeated_in_one_file_from_disk_is_stored_once() {
    repeated_piece(Writer::FromFile).await;
}

/// Job 1 is held while it writes a difference; job 2 meets the same pieces.
async fn two_jobs(how: Writer, first_fails: bool) -> (Arc<Gate>, anyhow::Result<Oid>, Oid) {
    let gate = Arc::new(Gate::default());
    let odb = with_base(&gate, how).await;
    gate.arm("chunk-deltas/", true, 5, first_fails);
    let first = tokio::spawn(add(odb.clone(), how, file_with(edited(), 20)));
    wait_until("job 1 never wrote a difference", async || {
        gate.held().is_some()
    })
    .await;
    let second = add(odb, how, file_with(edited(), 30)).await.unwrap();
    (gate, first.await.unwrap(), second)
}

async fn two_jobs_store_once(how: Writer) {
    let what = format!("{how:?}");
    let (gate, first, second) = two_jobs(how, false).await;
    gate.assert_stored_once(&what).await;
    gate.assert_held_is_a_difference(&what).await;
    assert_reads_back(&gate, &first.unwrap(), &file_with(edited(), 20), "file 1").await;
    assert_reads_back(&gate, &second, &file_with(edited(), 30), "file 2").await;
}

#[tokio::test]
async fn two_sequential_jobs_store_a_piece_once() {
    two_jobs_store_once(Writer::Sequential).await;
}

#[tokio::test]
async fn two_parallel_jobs_store_a_piece_once() {
    two_jobs_store_once(Writer::Parallel).await;
}

#[tokio::test]
async fn two_jobs_from_file_store_a_piece_once() {
    two_jobs_store_once(Writer::FromFile).await;
}

#[tokio::test]
async fn the_second_job_stores_the_piece_when_the_first_fails() {
    for how in [Writer::Sequential, Writer::Parallel, Writer::FromFile] {
        let (gate, first, second) = two_jobs(how, true).await;
        assert!(first.is_err(), "{how:?}: fixture: job 1 must fail");
        let data = file_with(edited(), 30);
        assert_reads_back(&gate, &second, &data, &format!("{how:?}")).await;
    }
}

/// Job 1 writes `base()` and is held on its first piece; job 2 stores a
/// difference over that piece and finishes.
async fn difference_before_base(
    gate: &Arc<Gate>,
    how: Writer,
    fail: bool,
) -> (
    ObjectDatabase,
    tokio::task::JoinHandle<anyhow::Result<Oid>>,
    Oid,
) {
    let odb = new_odb(gate);
    gate.arm("chunks/", false, 60, fail);
    let first = tokio::spawn(add(odb.clone(), how, base()));
    wait_until("job 1 never wrote a piece", async || gate.held().is_some()).await;
    let second = add(odb.clone(), how, file_with(edited(), 40))
        .await
        .unwrap();
    assert!(
        gate.has_difference_over_held().await,
        "{how:?}: fixture: job 2 stored nothing over the held piece"
    );
    (odb, first, second)
}

#[tokio::test]
async fn a_difference_whose_base_is_still_being_written_is_not_relied_on() {
    for how in [Writer::Parallel, Writer::FromFile] {
        let gate = Arc::new(Gate::default());
        let (odb, first, second) = difference_before_base(&gate, how, false).await;
        let third = add(odb, how, file_with(edited(), 50)).await.unwrap();
        gate.release();
        let first = first.await.unwrap().unwrap();
        let what = format!("{how:?}");
        assert_reads_back(&gate, &first, &base(), &what).await;
        assert_reads_back(&gate, &second, &file_with(edited(), 40), &what).await;
        assert_reads_back(&gate, &third, &file_with(edited(), 50), &what).await;
    }
}

/// The base is never written, but job 2's manifest is. Adding that file again
/// must not reuse the manifest.
async fn unreadable_manifest(how: Writer) {
    let gate = Arc::new(Gate::default());
    let (_, first, second) = difference_before_base(&gate, how, true).await;
    gate.release();
    assert!(first.await.unwrap().is_err(), "fixture: job 1 must fail");

    let data = file_with(edited(), 40);
    let again = add(new_odb(&gate), how, data.clone()).await.unwrap();
    assert_eq!(again, second);
    assert_reads_back(&gate, &second, &data, &format!("{how:?}")).await;
}

#[tokio::test]
async fn a_manifest_with_an_unreadable_piece_is_not_reused() {
    unreadable_manifest(Writer::Parallel).await;
}

#[tokio::test]
async fn a_manifest_with_an_unreadable_piece_is_not_reused_from_disk() {
    unreadable_manifest(Writer::FromFile).await;
}

#[tokio::test]
async fn a_piece_that_is_only_in_a_pack_counts_as_readable() {
    let gate = Arc::new(Gate::default());
    let data = file_with(base(), 60);
    let oid = add(new_odb(&gate), Writer::Parallel, data.clone())
        .await
        .unwrap();
    new_odb(&gate).repack(0, true).await.unwrap();
    let loose = gate.inner.list_objects("chunks/").await.unwrap();
    assert!(loose.is_empty(), "fixture: a loose piece is left");
    gate.writes.lock().unwrap().clear();

    let again = add(new_odb(&gate), Writer::Parallel, data.clone())
        .await
        .unwrap();
    assert_eq!(again, oid);
    assert_eq!(gate.writes.lock().unwrap().len(), 0, "a piece was written");
    assert_reads_back(&gate, &oid, &data, "packed").await;
}

#[tokio::test]
async fn a_manifest_that_cannot_be_parsed_is_written_again() {
    let gate = Arc::new(Gate::default());
    let data = file_with(base(), 70);
    let oid = add(new_odb(&gate), Writer::Parallel, data.clone())
        .await
        .unwrap();
    let key = format!("manifests/{}", oid.to_hex());
    gate.inner.put(&key, b"not a manifest").await.unwrap();

    let again = add(new_odb(&gate), Writer::Parallel, data.clone())
        .await
        .unwrap();
    assert_eq!(again, oid);
    assert_reads_back(&gate, &oid, &data, "unparsable").await;
}
