// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! D8: a write that reuses a stored object must renew its age, or a gc that
//! sees it as old and unreferenced deletes what the writer now depends on.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};
use takewhale_storage::{LocalBackend, NamespacedBackend, StorageBackend};
use takewhale_versioning::{ObjectDatabase, ObjectType, Oid};

const DAY: Duration = Duration::from_secs(24 * 3600);

/// Set every file under `dir` to two days old.
fn age_all(dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            age_all(&path);
        } else {
            std::fs::OpenOptions::new()
                .write(true)
                .open(&path)
                .unwrap()
                .set_modified(SystemTime::now() - 2 * DAY)
                .unwrap();
        }
    }
}

async fn assert_recent(storage: &Arc<dyn StorageBackend>, key: &str) {
    let modified = storage.modified_at(key).await.unwrap().unwrap();
    assert!(
        modified.elapsed().unwrap_or_default() < DAY,
        "{key} is still old"
    );
}

#[tokio::test]
async fn writing_stored_content_again_renews_its_age() {
    let dir = tempfile::TempDir::new().unwrap();
    let local: Arc<dyn StorageBackend> = Arc::new(LocalBackend::new(dir.path()).await.unwrap());
    let namespaced: Arc<dyn StorageBackend> =
        Arc::new(NamespacedBackend::new(local.clone(), "ns").unwrap());

    for (storage, data) in [(local, &b"plain"[..]), (namespaced, &b"namespaced"[..])] {
        let odb = ObjectDatabase::new(storage.clone(), 10);
        let oid = odb.write(ObjectType::Blob, data).await.unwrap();
        age_all(dir.path());
        odb.write(ObjectType::Blob, data).await.unwrap();
        assert_recent(&storage, &oid.to_hex()).await;
        age_all(dir.path());
        odb.write_with_path(ObjectType::Blob, data, "a.txt")
            .await
            .unwrap();
        assert_recent(&storage, &oid.to_hex()).await;
    }
}

/// C is a difference on B, B one on A: gc judges each file by its own age, so
/// a new difference on C, and a reuse of C, must renew all of them.
#[tokio::test]
async fn a_reused_difference_renews_its_whole_chain() {
    let dir = tempfile::TempDir::new().unwrap();
    let storage: Arc<dyn StorageBackend> = Arc::new(LocalBackend::new(dir.path()).await.unwrap());
    let odb = ObjectDatabase::with_optimizations(storage.clone(), 10, None, true, 0);

    let mut data: Vec<u8> = (0..20_000u32)
        .flat_map(|i| format!("line {i}\n").into_bytes())
        .collect();
    let a = odb.write(ObjectType::Blob, &data).await.unwrap();
    let mut versions = Vec::new();
    let mut base = a;
    for at in [1000, 5000] {
        data[at..at + 6].copy_from_slice(b"EDITED");
        base = odb
            .write_delta_against_base(ObjectType::Blob, &data, "a.txt", base)
            .await
            .unwrap()
            .expect("must be stored as a difference");
        versions.push((base, data.clone()));
    }
    let (b, c) = (versions[0].0, versions[1].0);
    let chain = [
        a.to_hex(),
        format!("deltas/{}", b.to_hex()),
        format!("deltas/{}.meta", b.to_hex()),
        format!("deltas/{}", c.to_hex()),
        format!("deltas/{}.meta", c.to_hex()),
    ];

    age_all(dir.path());
    data[9000..9006].copy_from_slice(b"EDITED");
    odb.write_delta_against_base(ObjectType::Blob, &data, "a.txt", c)
        .await
        .unwrap()
        .expect("must be stored as a difference");
    for key in &chain {
        assert_recent(&storage, key).await;
    }

    age_all(dir.path());
    odb.write(ObjectType::Blob, &versions[1].1).await.unwrap();
    for key in &chain {
        assert_recent(&storage, key).await;
    }
}

/// A backend that cannot renew an age and says every object is two days old.
#[derive(Debug)]
struct OldStore {
    inner: LocalBackend,
    puts: AtomicUsize,
    refuse_puts: AtomicBool,
    /// Say the objects are new, and fail `exists` so that a write is tried.
    young: AtomicBool,
}

#[async_trait::async_trait]
impl StorageBackend for OldStore {
    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
        self.inner.get(key).await
    }
    async fn put(&self, key: &str, data: &[u8]) -> anyhow::Result<()> {
        anyhow::ensure!(!self.refuse_puts.load(Ordering::SeqCst), "rename blocked");
        self.puts.fetch_add(1, Ordering::SeqCst);
        self.inner.put(key, data).await
    }
    async fn exists(&self, key: &str) -> anyhow::Result<bool> {
        anyhow::ensure!(!self.young.load(Ordering::SeqCst), "cannot tell");
        self.inner.exists(key).await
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
    async fn modified_at(&self, _key: &str) -> anyhow::Result<Option<SystemTime>> {
        let age = if self.young.load(Ordering::SeqCst) {
            Duration::ZERO
        } else {
            2 * DAY
        };
        Ok(Some(SystemTime::now() - age))
    }
}

#[tokio::test]
async fn an_old_object_that_cannot_be_renewed_is_stored_again() {
    let dir = tempfile::TempDir::new().unwrap();
    let storage = Arc::new(OldStore {
        inner: LocalBackend::new(dir.path()).await.unwrap(),
        puts: AtomicUsize::new(0),
        refuse_puts: AtomicBool::new(false),
        young: AtomicBool::new(false),
    });
    let odb = ObjectDatabase::new(storage.clone(), 10);
    let oid = odb.write(ObjectType::Blob, b"payload").await.unwrap();
    let first = storage.puts.load(Ordering::SeqCst);
    assert_eq!(oid, Oid::hash(b"payload"));
    odb.write(ObjectType::Blob, b"payload").await.unwrap();
    assert_eq!(storage.puts.load(Ordering::SeqCst), first + 1);

    // A replace another program blocks is fine only over a young copy that
    // reads back as these bytes.
    storage.refuse_puts.store(true, Ordering::SeqCst);
    assert!(odb.write(ObjectType::Blob, b"payload").await.is_err());
    storage.young.store(true, Ordering::SeqCst);
    odb.write(ObjectType::Blob, b"payload").await.unwrap();
    storage.inner.put(&oid.to_hex(), b"damaged").await.unwrap();
    assert!(odb.write(ObjectType::Blob, b"payload").await.is_err());
}

/// gc removed the base of C's difference while it ran. Storing C again must
/// leave it readable: the difference is read before the full copy.
#[tokio::test]
async fn content_stored_again_over_a_difference_without_base_reads() {
    for full_copy_there in [false, true] {
        let dir = tempfile::TempDir::new().unwrap();
        let storage: Arc<dyn StorageBackend> =
            Arc::new(LocalBackend::new(dir.path()).await.unwrap());
        let fresh = || ObjectDatabase::with_optimizations(storage.clone(), 10, None, true, 0);

        let mut data = lines();
        let writer = fresh();
        let a = writer.write(ObjectType::Blob, &data).await.unwrap();
        data[1000..1006].copy_from_slice(b"EDITED");
        let c = writer
            .write_delta_against_base(ObjectType::Blob, &data, "a.txt", a)
            .await
            .unwrap()
            .expect("must be stored as a difference");
        storage.delete(&a.to_hex()).await.unwrap();
        if full_copy_there {
            let other = tempfile::TempDir::new().unwrap();
            let spare: Arc<dyn StorageBackend> =
                Arc::new(LocalBackend::new(other.path()).await.unwrap());
            ObjectDatabase::with_optimizations(spare.clone(), 10, None, true, 0)
                .write(ObjectType::Blob, &data)
                .await
                .unwrap();
            let stored = spare.get(&c.to_hex()).await.unwrap();
            storage.put(&c.to_hex(), &stored).await.unwrap();
        }

        fresh().write(ObjectType::Blob, &data).await.unwrap();
        assert!(fresh().read(&c).await.unwrap() == data);
    }
}

/// The base can still be in this database's cache after gc removed it.
#[tokio::test]
async fn no_difference_is_stored_on_a_base_that_is_gone() {
    let dir = tempfile::TempDir::new().unwrap();
    let storage: Arc<dyn StorageBackend> = Arc::new(LocalBackend::new(dir.path()).await.unwrap());
    let odb = ObjectDatabase::with_optimizations(storage.clone(), 10, None, true, 0);
    let mut data = lines();
    let a = odb.write(ObjectType::Blob, &data).await.unwrap();
    storage.delete(&a.to_hex()).await.unwrap();

    data[1000..1006].copy_from_slice(b"EDITED");
    let stored = odb
        .write_delta_against_base(ObjectType::Blob, &data, "a.txt", a)
        .await
        .unwrap();
    assert_eq!(stored, None);
}

fn lines() -> Vec<u8> {
    (0..20_000u32)
        .flat_map(|i| format!("line {i}\n").into_bytes())
        .collect()
}
