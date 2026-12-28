// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #257: `chunk_intact_or_drop` keeps an intact chunk, and for a damaged one
//! removes only a copy whose own bytes fail. A difference whose base is gone
//! stays until a download replaces it.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use takewhale_compression::Compressor;
use takewhale_storage::{LocalBackend, StorageBackend};
use takewhale_versioning::{DeltaEncoder, ObjectDatabase, Oid};
use tempfile::TempDir;

/// Fails `get` of one key with a plain read error, as a disk or network
/// failure would; every other call goes to the local store.
#[derive(Debug)]
struct Flaky {
    inner: LocalBackend,
    fail: std::sync::Mutex<Option<String>>,
    /// When set, reads of this key work this many more times, then fail.
    fail_later: std::sync::Mutex<Option<(String, u32)>>,
    /// When set, this many more deletes work; the ones after fail.
    deletes: std::sync::Mutex<Option<u32>>,
}

#[async_trait::async_trait]
impl StorageBackend for Flaky {
    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
        if self.fail.lock().unwrap().as_deref() == Some(key) {
            anyhow::bail!("permission denied reading {key}");
        }
        if let Some((later, left)) = &mut *self.fail_later.lock().unwrap()
            && later == key
        {
            match left.checked_sub(1) {
                Some(n) => *left = n,
                None => anyhow::bail!("permission denied reading {key}"),
            }
        }
        self.inner.get(key).await
    }
    async fn put(&self, key: &str, data: &[u8]) -> anyhow::Result<()> {
        self.inner.put(key, data).await
    }
    async fn exists(&self, key: &str) -> anyhow::Result<bool> {
        self.inner.exists(key).await
    }
    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        match &mut *self.deletes.lock().unwrap() {
            Some(0) => anyhow::bail!("permission denied deleting {key}"),
            Some(left) => *left -= 1,
            None => {}
        }
        self.inner.delete(key).await
    }
    async fn list_objects(&self, prefix: &str) -> anyhow::Result<Vec<String>> {
        self.inner.list_objects(prefix).await
    }
    async fn head(&self, key: &str) -> anyhow::Result<Option<u64>> {
        self.inner.head(key).await
    }
}

struct Chain {
    _dir: TempDir,
    storage: Arc<Flaky>,
    db: ObjectDatabase,
    base: Oid,
    mid: Oid,
    leaf: Oid,
}

async fn chain() -> Chain {
    let dir = TempDir::new().unwrap();
    let storage = Arc::new(Flaky {
        inner: LocalBackend::new(dir.path()).await.unwrap(),
        fail: std::sync::Mutex::new(None),
        deletes: std::sync::Mutex::new(None),
        fail_later: std::sync::Mutex::new(None),
    });
    let db = ObjectDatabase::new(storage.clone(), 100);
    let first = b"the full chunk at the end of the chain ".repeat(64);
    let second = [first.as_slice(), b"one".as_slice()].concat();
    let third = [second.as_slice(), b"two".as_slice()].concat();
    db.put_compressed_chunk(&Oid::hash(&first), &first)
        .await
        .unwrap();
    for (base, target) in [(&first, &second), (&second, &third)] {
        let delta = takewhale_compression::ZlibCompressor::default_level()
            .compress(&DeltaEncoder::encode(base, target).to_bytes())
            .unwrap();
        db.write_chunk_delta(&Oid::hash(target), &Oid::hash(base), &delta)
            .await
            .unwrap();
    }
    Chain {
        _dir: dir,
        storage,
        db,
        base: Oid::hash(&first),
        mid: Oid::hash(&second),
        leaf: Oid::hash(&third),
    }
}

async fn damage(c: &Chain, key: &str) {
    let mut bytes = c.storage.get(key).await.unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    c.storage.put(key, &bytes).await.unwrap();
    c.db.clear_cache().await;
}

async fn here(c: &Chain, id: &Oid) -> bool {
    c.db.chunk_exists(id).await.unwrap()
}

#[tokio::test]
async fn an_intact_chain_is_kept() {
    let c = chain().await;
    assert!(c.db.chunk_intact_or_drop(&c.leaf).await.unwrap());
    for id in [c.base, c.mid, c.leaf] {
        assert!(here(&c, &id).await);
    }
}

#[tokio::test]
async fn a_damaged_difference_goes_with_what_rests_on_it() {
    let c = chain().await;
    damage(&c, &format!("chunk-deltas/{}", c.mid.to_hex())).await;
    assert!(!c.db.chunk_intact_or_drop(&c.leaf).await.unwrap());
    assert!(here(&c, &c.leaf).await, "only rests on the damaged one");
    assert!(!here(&c, &c.mid).await, "damaged");
    assert!(here(&c, &c.base).await, "intact, so kept");
    assert!(c.db.get_chunk(&c.base).await.is_ok());
}

#[tokio::test]
async fn a_dropped_difference_can_be_stored_again() {
    let c = chain().await;
    damage(&c, &format!("chunk-deltas/{}", c.leaf.to_hex())).await;
    assert!(!c.db.chunk_intact_or_drop(&c.leaf).await.unwrap());
    assert!(here(&c, &c.mid).await, "only the damaged leaf goes");
    let second = c.db.get_chunk(&c.mid).await.unwrap();
    let third = [second.as_slice(), b"two".as_slice()].concat();
    let delta = takewhale_compression::ZlibCompressor::default_level()
        .compress(&DeltaEncoder::encode(&second, &third).to_bytes())
        .unwrap();
    c.db.write_chunk_delta(&c.leaf, &c.mid, &delta)
        .await
        .unwrap();
    assert!(c.db.chunk_intact_or_drop(&c.leaf).await.unwrap());
    assert_eq!(c.db.get_chunk(&c.leaf).await.unwrap(), third);
}

#[tokio::test]
async fn a_chain_too_deep_to_read_is_left_alone() {
    let c = chain().await;
    let mut prev = c.db.get_chunk(&c.leaf).await.unwrap();
    let mut ids = vec![c.leaf];
    for i in 0..12u8 {
        let next = [prev.as_slice(), &[i]].concat();
        let delta = takewhale_compression::ZlibCompressor::default_level()
            .compress(&DeltaEncoder::encode(&prev, &next).to_bytes())
            .unwrap();
        // Written as on disk from before the depth guard: meta and payload.
        c.storage
            .put(
                &format!("chunk-deltas/{}", Oid::hash(&next).to_hex()),
                &delta,
            )
            .await
            .unwrap();
        c.storage
            .put(
                &format!("chunk-deltas/{}.meta", Oid::hash(&next).to_hex()),
                format!("base:{}", Oid::hash(&prev).to_hex()).as_bytes(),
            )
            .await
            .unwrap();
        ids.push(Oid::hash(&next));
        prev = next;
    }
    let top = *ids.last().unwrap();
    assert!(
        c.db.get_chunk(&top).await.is_err(),
        "fixture: too deep to read"
    );
    assert!(c.db.chunk_intact_or_drop(&top).await.unwrap(), "not damage");
    for id in ids {
        assert!(here(&c, &id).await, "nothing deleted");
    }
}

#[tokio::test]
async fn a_read_error_deletes_nothing() {
    let c = chain().await;
    for key in [
        format!("chunk-deltas/{}", c.mid.to_hex()),
        format!("chunks/{}", c.base.to_hex()),
        format!("chunk-deltas/{}.meta", c.mid.to_hex()),
    ] {
        *c.storage.fail.lock().unwrap() = Some(key.clone());
        let got = c.db.chunk_intact_or_drop(&c.leaf).await;
        *c.storage.fail.lock().unwrap() = None;
        assert!(
            got.is_err(),
            "{key}: storage could not answer, so no verdict"
        );
        for id in [c.base, c.mid, c.leaf] {
            assert!(here(&c, &id).await, "{key}: nothing deleted");
        }
        assert!(c.db.chunk_intact_or_drop(&c.leaf).await.unwrap(), "{key}");
    }
}

#[tokio::test]
async fn a_damaged_full_piece_takes_only_itself_and_the_asked_difference() {
    let c = chain().await;
    damage(&c, &format!("chunks/{}", c.base.to_hex())).await;
    assert!(!c.db.chunk_intact_or_drop(&c.leaf).await.unwrap());
    assert!(!here(&c, &c.base).await, "damaged");
    assert!(here(&c, &c.leaf).await, "kept until replaced");
    assert!(here(&c, &c.mid).await, "healthy difference");
}

#[tokio::test]
async fn an_absent_chunk_is_not_intact_and_nothing_goes() {
    let c = chain().await;
    assert!(
        !c.db
            .chunk_intact_or_drop(&Oid::hash(b"absent"))
            .await
            .unwrap()
    );
    assert!(here(&c, &c.leaf).await);
}

/// Store a complete copy of `id` beside its difference.
async fn full_copy(c: &Chain, id: &Oid) -> Vec<u8> {
    let data = c.db.get_chunk(id).await.unwrap();
    c.db.write_full_chunk(id, &data).await.unwrap();
    data
}

#[tokio::test]
async fn a_damaged_difference_leaves_a_good_full_copy() {
    for damaged_is_leaf in [true, false] {
        let c = chain().await;
        let id = if damaged_is_leaf { c.leaf } else { c.mid };
        let data = full_copy(&c, &id).await;
        damage(&c, &format!("chunk-deltas/{}", id.to_hex())).await;
        assert!(c.db.chunk_intact_or_drop(&c.leaf).await.unwrap());
        assert_eq!(c.db.get_chunk(&id).await.unwrap(), data);
        assert!(
            c.db.get_chunk(&c.leaf).await.is_ok(),
            "what rests on it stays"
        );
    }
}

#[tokio::test]
async fn a_damaged_full_copy_goes_with_its_difference() {
    let c = chain().await;
    full_copy(&c, &c.leaf).await;
    damage(&c, &format!("chunk-deltas/{}", c.leaf.to_hex())).await;
    damage(&c, &format!("chunks/{}", c.leaf.to_hex())).await;
    assert!(!c.db.chunk_intact_or_drop(&c.leaf).await.unwrap());
    assert!(!here(&c, &c.leaf).await);
    assert!(here(&c, &c.mid).await);
}

#[tokio::test]
async fn a_full_copy_that_cannot_be_read_is_kept() {
    let c = chain().await;
    full_copy(&c, &c.leaf).await;
    damage(&c, &format!("chunk-deltas/{}", c.leaf.to_hex())).await;
    let full = format!("chunks/{}", c.leaf.to_hex());
    *c.storage.fail.lock().unwrap() = Some(full.clone());
    assert!(c.db.chunk_intact_or_drop(&c.leaf).await.is_err());
    *c.storage.fail.lock().unwrap() = None;
    assert!(c.storage.exists(&full).await.unwrap());
}

/// A delete that fails part way must not leave a `.meta` with no difference.
#[tokio::test]
async fn a_failed_delete_leaves_no_lone_meta() {
    let c = chain().await;
    damage(&c, &format!("chunk-deltas/{}", c.leaf.to_hex())).await;
    *c.storage.deletes.lock().unwrap() = Some(1);
    assert!(c.db.chunk_intact_or_drop(&c.leaf).await.is_err());
    let hex = c.leaf.to_hex();
    let has = |key: String| async move { c.storage.exists(&key).await.unwrap() };
    assert!(!has(format!("chunk-deltas/{hex}.meta")).await);
}

#[tokio::test]
async fn a_keyed_store_without_its_key_deletes_nothing() {
    use takewhale_compression::{EncryptionKey, SmartCompressor};
    let c = chain().await;
    let id = Oid::hash(b"sealed");
    let key = format!("chunks/{}", id.to_hex());
    let sealed = SmartCompressor::new()
        .with_key(EncryptionKey::from_bytes(vec![7; 32]).unwrap())
        .seal_bytes(b"sealed".to_vec())
        .unwrap();
    c.storage.put(&key, &sealed).await.unwrap();
    let db = ObjectDatabase::with_smart_compression(c.storage.clone(), 10);
    let err = db.chunk_intact_or_drop(&id).await.unwrap_err();
    assert!(format!("{err:#}").contains("no encryption key"), "{err:#}");
    assert!(c.storage.exists(&key).await.unwrap());
}

/// Store one more difference on top of `c.leaf`.
async fn extend(c: &Chain) -> Oid {
    let below = c.db.get_chunk(&c.leaf).await.unwrap();
    let above = [below.as_slice(), b"three"].concat();
    let delta = takewhale_compression::ZlibCompressor::default_level()
        .compress(&DeltaEncoder::encode(&below, &above).to_bytes())
        .unwrap();
    c.db.write_chunk_delta(&Oid::hash(&above), &c.leaf, &delta)
        .await
        .unwrap();
    Oid::hash(&above)
}

#[tokio::test]
async fn a_bad_difference_above_a_repaired_one_goes_too() {
    let c = chain().await;
    let mid = c.db.get_chunk(&c.mid).await.unwrap();
    let top = extend(&c).await;
    // Full copy under mid's difference; mid's and top's differences bad.
    c.storage
        .put(&format!("chunks/{}", c.mid.to_hex()), &mid)
        .await
        .unwrap();
    damage(&c, &format!("chunk-deltas/{}", c.mid.to_hex())).await;
    damage(&c, &format!("chunk-deltas/{}", top.to_hex())).await;
    assert!(!c.db.chunk_intact_or_drop(&top).await.unwrap());
    assert!(!here(&c, &top).await, "its bad difference is gone");
    assert!(
        c.db.get_chunk(&c.leaf).await.is_ok(),
        "rests on the good copy"
    );
}

#[tokio::test]
async fn a_read_error_after_the_drop_is_returned() {
    let c = chain().await;
    let leaf = c.db.get_chunk(&c.leaf).await.unwrap();
    let key = format!("chunks/{}", c.leaf.to_hex());
    c.storage.put(&key, &leaf).await.unwrap();
    damage(&c, &format!("chunk-deltas/{}", c.leaf.to_hex())).await;
    // The full copy reads once (its own check), then not at all.
    *c.storage.fail_later.lock().unwrap() = Some((key.clone(), 1));
    let got = c.db.chunk_intact_or_drop(&c.leaf).await;
    assert!(got.is_err(), "{got:?}");
}

/// A sealed piece whose envelope version this build does not know may come
/// from a newer build: neither the drop nor `fsck --repair` touches it.
#[tokio::test]
async fn a_piece_from_a_newer_envelope_stays() {
    use takewhale_versioning::{FsckIssue, FsckRepair, FsckReport, IssueCategory, IssueSeverity};

    let dir = TempDir::new().unwrap();
    let storage: Arc<dyn StorageBackend> = Arc::new(
        LocalBackend::new(dir.path().join(".takewhale"))
            .await
            .unwrap(),
    );
    let key = takewhale_compression::EncryptionKey::from_bytes(vec![7; 32]).unwrap();
    let data = b"a piece sealed by a newer build ".repeat(64);
    let id = Oid::hash(&data);
    let mut sealed = takewhale_compression::SmartCompressor::new()
        .with_key(key.clone())
        .seal_bytes(data)
        .unwrap();
    sealed[4] = 0xEE;
    let stored = format!("chunks/{}", id.to_hex());
    storage.put(&stored, &sealed).await.unwrap();
    let db = Arc::new(
        ObjectDatabase::with_smart_compression(storage.clone(), 10).with_at_rest_key(Some(key)),
    );

    let err = db.chunk_intact_or_drop(&id).await.unwrap_err();
    assert!(format!("{err:#}").contains("Unsupported"), "{err:#}");

    let mut report = FsckReport::new();
    report.add_issue(
        FsckIssue::new(
            IssueSeverity::Error,
            IssueCategory::ChecksumMismatch,
            "flagged".to_string(),
        )
        .with_oid(id)
        .repairable(),
    );
    let done = FsckRepair::new(storage.clone())
        .with_odb(db)
        .with_repo_root(dir.path())
        .repair(&report, false)
        .await
        .unwrap();
    assert!(done.quarantined.is_empty() && done.restored.is_empty());
    assert_eq!(storage.get(&stored).await.unwrap(), sealed);
}

/// A damaged base takes nothing healthy with it: the difference in between may
/// be the only copy of unpushed work, and reads again once the base is back.
#[tokio::test]
async fn a_healthy_difference_on_a_damaged_base_is_kept() {
    let c = chain().await;
    let base_key = format!("chunks/{}", c.base.to_hex());
    let good = c.storage.get(&base_key).await.unwrap();
    let mid = c.db.get_chunk(&c.mid).await.unwrap();
    damage(&c, &base_key).await;

    assert!(!c.db.chunk_intact_or_drop(&c.leaf).await.unwrap());
    assert!(here(&c, &c.leaf).await, "kept until replaced");

    c.storage.put(&base_key, &good).await.unwrap();
    c.db.clear_cache().await;
    assert_eq!(c.db.get_chunk(&c.mid).await.unwrap(), mid);
}

/// A difference whose base is gone, over a good full copy: the copy serves.
#[tokio::test]
async fn a_good_full_copy_serves_when_the_base_is_gone() {
    for ask_leaf in [false, true] {
        let c = chain().await;
        let mid = c.db.get_chunk(&c.mid).await.unwrap();
        c.storage
            .put(&format!("chunks/{}", c.mid.to_hex()), &mid)
            .await
            .unwrap();
        c.storage
            .delete(&format!("chunks/{}", c.base.to_hex()))
            .await
            .unwrap();
        c.db.clear_cache().await;
        let asked = if ask_leaf { c.leaf } else { c.mid };
        assert!(
            c.db.chunk_intact_or_drop(&asked).await.unwrap(),
            "{ask_leaf}"
        );
        assert_eq!(c.db.get_chunk(&c.mid).await.unwrap(), mid);
        assert!(c.db.get_chunk(&asked).await.is_ok());
    }
}

/// Put a pack holding `content` under `id`, right or wrong.
async fn pack(c: &Chain, id: Oid, content: &[u8]) {
    let mut pack = takewhale_versioning::PackWriter::new();
    pack.add_object(id, takewhale_versioning::ObjectType::Blob, content);
    c.storage
        .put("packs/test.pack", &pack.finalize())
        .await
        .unwrap();
}

/// The asked difference stays when its base is gone: the download may fail,
/// and the base may come back.
#[tokio::test]
async fn a_difference_without_its_base_stays_until_replaced() {
    let c = chain().await;
    let mid = c.db.get_chunk(&c.mid).await.unwrap();
    let base_key = format!("chunks/{}", c.base.to_hex());
    let base = c.storage.get(&base_key).await.unwrap();
    c.storage.delete(&base_key).await.unwrap();
    c.db.clear_cache().await;

    assert!(!c.db.chunk_intact_or_drop(&c.mid).await.unwrap());
    c.storage.put(&base_key, &base).await.unwrap();
    assert_eq!(c.db.get_chunk(&c.mid).await.unwrap(), mid);

    // Or the piece is fetched whole instead.
    c.storage.delete(&base_key).await.unwrap();
    c.db.clear_cache().await;
    assert!(!c.db.chunk_intact_or_drop(&c.mid).await.unwrap());
    c.db.put_compressed_chunk(&c.mid, &mid).await.unwrap();
    assert!(c.db.chunk_intact_or_drop(&c.mid).await.unwrap());
    assert_eq!(c.db.get_chunk(&c.mid).await.unwrap(), mid);
}

/// A base that is only in a pack, and damaged there, must not hide a new full
/// copy behind the old difference.
#[tokio::test]
async fn a_full_copy_replaces_a_difference_on_a_damaged_packed_base() {
    let c = chain().await;
    let mid = c.db.get_chunk(&c.mid).await.unwrap();
    pack(&c, c.base, b"not the base").await;
    c.storage
        .delete(&format!("chunks/{}", c.base.to_hex()))
        .await
        .unwrap();
    c.db.clear_cache().await;

    c.db.put_compressed_chunk(&c.mid, &mid).await.unwrap();
    c.db.clear_cache().await;
    assert_eq!(c.db.get_chunk(&c.mid).await.unwrap(), mid);
}

/// The good full copy under a difference may be in a pack.
#[tokio::test]
async fn a_packed_full_copy_serves_when_the_base_is_gone() {
    let c = chain().await;
    let mid = c.db.get_chunk(&c.mid).await.unwrap();
    pack(&c, c.mid, &mid).await;
    c.storage
        .delete(&format!("chunks/{}", c.base.to_hex()))
        .await
        .unwrap();
    c.db.clear_cache().await;

    assert!(c.db.chunk_intact_or_drop(&c.mid).await.unwrap());
    assert_eq!(c.db.get_chunk(&c.mid).await.unwrap(), mid);
}

/// Adding a file that shares a piece must write the piece it holds, although a
/// damaged full copy lies under a difference whose base is gone. All three
/// writers.
#[tokio::test]
async fn a_shared_piece_replaces_a_damaged_copy_under_a_broken_difference() {
    use takewhale_versioning::{ChunkStrategy, ObjectType};
    // Noise, so the content cut finds boundaries. Over two fixed pieces: up to
    // two, the parallel writer hands on to the plain one.
    let mut x = 1u64;
    let data: Vec<u8> = (0..16u32 << 20)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect();
    for writer in ["write_chunked", "parallel", "from_file"] {
        let c = chain().await;
        let db = ObjectDatabase::with_optimizations(
            c.storage.clone(),
            100,
            Some(ChunkStrategy::Fixed { size: 1 << 20 }),
            false,
            0,
        );
        let file = c._dir.path().join("big.bin");
        let add = async |data: &[u8]| {
            std::fs::write(&file, data).unwrap();
            match writer {
                "write_chunked" => db.write_chunked(ObjectType::Blob, data, "big.bin").await,
                "parallel" => {
                    db.write_chunked_parallel(ObjectType::Blob, data, "big.bin")
                        .await
                }
                _ => {
                    db.write_chunked_from_file(&file, "big.bin", None, None)
                        .await
                }
            }
        };
        let oid = add(&data).await.unwrap();
        let manifest = db.get_chunk_manifest(&oid).await.unwrap().unwrap();
        // The file writer cuts by content, so its first piece has its own size.
        let piece = &data[..manifest.chunks[0].size];
        assert!(manifest.chunks.len() > 2, "{writer}");
        let hex = Oid::hash(piece).to_hex();
        let nothing = format!("base:{}", Oid::hash(b"nothing").to_hex());
        for (key, bytes) in [
            (format!("chunks/{hex}"), b"damaged".as_slice()),
            (format!("chunk-deltas/{hex}"), b"difference".as_slice()),
            (format!("chunk-deltas/{hex}.meta"), nothing.as_bytes()),
        ] {
            c.storage.put(&key, bytes).await.unwrap();
        }
        db.clear_cache().await;

        // Another file with the same first piece.
        let mut other = data.clone();
        *other.last_mut().unwrap() ^= 1;
        add(&other).await.unwrap();
        db.clear_cache().await;
        let got = db.get_chunk(&Oid::hash(piece)).await;
        assert!(got.is_ok_and(|g| g == piece), "{writer}");
    }
}

/// A downloaded difference takes the place of one whose base is gone.
#[tokio::test]
async fn a_new_difference_replaces_one_without_its_base() {
    let c = chain().await;
    let leaf = c.db.get_chunk(&c.leaf).await.unwrap();
    c.storage
        .delete(&format!("chunks/{}", c.base.to_hex()))
        .await
        .unwrap();
    c.db.clear_cache().await;
    assert!(!c.db.chunk_intact_or_drop(&c.leaf).await.unwrap());

    // A later run, as a download is.
    let db = ObjectDatabase::new(c.storage.clone(), 100);
    let other = b"a base the server holds".repeat(64);
    db.put_compressed_chunk(&Oid::hash(&other), &other)
        .await
        .unwrap();
    let delta = takewhale_compression::ZlibCompressor::default_level()
        .compress(&DeltaEncoder::encode(&other, &leaf).to_bytes())
        .unwrap();
    db.write_chunk_delta(&c.leaf, &Oid::hash(&other), &delta)
        .await
        .unwrap();
    db.clear_cache().await;
    assert_eq!(db.get_chunk(&c.leaf).await.unwrap(), leaf);
}
