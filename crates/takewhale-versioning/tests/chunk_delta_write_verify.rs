// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! SEC-5: `write_chunk_delta` takes its payload from a remote. A delta that
//! does not rebuild the chunk it is filed under must never become visible.

use std::sync::Arc;
use takewhale_compression::{SmartCompressor, TypeAwareCompressor};
use takewhale_storage::StorageBackend;
use takewhale_storage::mock::MockBackend;
use takewhale_versioning::{DeltaEncoder, ObjectDatabase, Oid};

fn payload(base: &[u8], target: &[u8]) -> Vec<u8> {
    SmartCompressor::new()
        .compress_typed(
            &DeltaEncoder::encode(base, target).to_bytes(),
            takewhale_compression::ObjectType::Unknown,
        )
        .unwrap()
}

async fn setup() -> (ObjectDatabase, Arc<MockBackend>, Vec<u8>, Oid) {
    let storage = Arc::new(MockBackend::new());
    let odb = ObjectDatabase::with_smart_compression(storage.clone(), 100);
    let base = b"base chunk bytes, long enough to delta against. ".repeat(64);
    let base_id = Oid::hash(&base);
    odb.write_full_chunk(&base_id, &base).await.unwrap();
    (odb, storage, base, base_id)
}

async fn nothing_stored(storage: &MockBackend, id: &Oid) -> bool {
    let k = format!("chunk-deltas/{}", id.to_hex());
    !storage.exists(&k).await.unwrap() && !storage.exists(&format!("{k}.meta")).await.unwrap()
}

#[tokio::test]
async fn delta_that_rebuilds_the_wrong_bytes_is_refused_and_not_stored() {
    let (odb, storage, base, base_id) = setup().await;
    let mut target = base.clone();
    target.extend_from_slice(b" tail");
    let id = Oid::hash(&target);
    // A well-formed delta, but to other bytes than `id` names.
    let mut wrong = base.clone();
    wrong.extend_from_slice(b" evil");
    let err = odb
        .write_chunk_delta(&id, &base_id, &payload(&base, &wrong))
        .await
        .expect_err("a bad delta must be refused");
    assert!(err.to_string().contains("rebuilds"), "{err}");
    assert!(nothing_stored(&storage, &id).await, "bad delta went live");
}

#[tokio::test]
async fn delta_that_rebuilds_the_chunk_is_stored() {
    let (odb, _storage, base, base_id) = setup().await;
    let mut target = base.clone();
    target.extend_from_slice(b" tail");
    let id = Oid::hash(&target);
    odb.write_chunk_delta(&id, &base_id, &payload(&base, &target))
        .await
        .unwrap();
    assert_eq!(odb.get_chunk(&id).await.unwrap(), target);
}

#[tokio::test]
async fn delta_against_an_unreadable_base_is_refused_and_not_stored() {
    let (odb, storage, base, _) = setup().await;
    let mut target = base.clone();
    target.extend_from_slice(b" tail");
    let id = Oid::hash(&target);
    let missing = Oid::hash(b"no such base");
    assert!(
        odb.write_chunk_delta(&id, &missing, &payload(&base, &target))
            .await
            .is_err()
    );
    assert!(nothing_stored(&storage, &id).await);
}

/// A delta that declares a result far larger than any chunk must be refused
/// before it is applied (and so before the output buffer is allocated).
#[tokio::test]
async fn delta_declaring_an_oversized_result_is_refused_and_not_stored() {
    let (odb, storage, base, base_id) = setup().await;
    let huge = vec![0u8; 80 * 1024 * 1024];
    let id = Oid::hash(&huge);
    let err = odb
        .write_chunk_delta(&id, &base_id, &payload(&base, &huge))
        .await
        .expect_err("an oversized delta must be refused");
    assert!(err.to_string().contains("larger than a chunk"), "{err}");
    assert!(
        nothing_stored(&storage, &id).await,
        "oversized delta went live"
    );
}

/// A stored delta whose seal is broken reads as damage, the wording `fsck`
/// restores from, not as something it could not read.
#[tokio::test]
async fn a_damaged_sealed_delta_reads_as_damage() {
    use takewhale_compression::EncryptionKey;
    let key = || EncryptionKey::from_bytes(vec![7; 32]).unwrap();
    let storage = Arc::new(MockBackend::new());
    let open = || {
        ObjectDatabase::with_smart_compression(storage.clone(), 100).with_at_rest_key(Some(key()))
    };
    let base = b"base chunk bytes, long enough to delta against. ".repeat(64);
    let mut target = base.clone();
    target.extend_from_slice(b" tail");
    let (base_id, id) = (Oid::hash(&base), Oid::hash(&target));
    open().write_full_chunk(&base_id, &base).await.unwrap();
    let delta = SmartCompressor::new()
        .with_key(key())
        .compress_typed(
            &DeltaEncoder::encode(&base, &target).to_bytes(),
            takewhale_compression::ObjectType::Unknown,
        )
        .unwrap();
    open()
        .write_chunk_delta(&id, &base_id, &delta)
        .await
        .unwrap();

    let path = format!("chunk-deltas/{}", id.to_hex());
    let mut stored = storage.get(&path).await.unwrap();
    assert!(stored.starts_with(b"MGEN"), "fixture: sealed");
    *stored.last_mut().unwrap() ^= 0xFF;
    storage.put(&path, &stored).await.unwrap();

    let err = open().get_chunk(&id).await.unwrap_err();
    assert!(format!("{err:#}").contains("integrity check"), "{err:#}");
}

/// The same for a whole-object delta and for a delta base inside a pack.
#[tokio::test]
async fn a_damaged_sealed_object_delta_or_packed_base_reads_as_damage() {
    use takewhale_compression::EncryptionKey;
    use takewhale_versioning::{ObjectType, PackWriter};
    let key = || EncryptionKey::from_bytes(vec![7; 32]).unwrap();
    let keyed = |storage: &Arc<MockBackend>| {
        ObjectDatabase::with_smart_compression(storage.clone(), 100).with_at_rest_key(Some(key()))
    };

    let storage = Arc::new(MockBackend::new());
    let mut base = vec![b'a'; 10_000];
    base.extend_from_slice(b"UNIQUE_TAIL_BASE");
    let mut target = vec![b'a'; 10_000];
    target.extend_from_slice(b"UNIQUE_TAIL_TARG");
    let odb = keyed(&storage);
    let base_oid = odb.write(ObjectType::Blob, &base).await.unwrap();
    let oid = odb
        .write_delta_against_base(ObjectType::Blob, &target, "f.bin", base_oid)
        .await
        .unwrap()
        .expect("fixture: delta accepted");
    let path = format!("deltas/{}", oid.to_hex());
    let mut stored = storage.get(&path).await.unwrap();
    assert!(stored.starts_with(b"MGEN"), "fixture: sealed");
    *stored.last_mut().unwrap() ^= 0xFF;
    storage.put(&path, &stored).await.unwrap();
    let err = keyed(&storage).read(&oid).await.unwrap_err();
    assert!(format!("{err:#}").contains("integrity check"), "{err:#}");

    let storage = Arc::new(MockBackend::new());
    let mut sealed = SmartCompressor::new()
        .with_key(key())
        .seal_bytes(base.clone())
        .unwrap();
    *sealed.last_mut().unwrap() ^= 0xFF;
    let mut pack = PackWriter::new();
    pack.add_object(base_oid, ObjectType::Blob, &sealed);
    pack.add_delta_object(
        oid,
        base_oid,
        &DeltaEncoder::encode(&base, &target).to_bytes(),
    );
    storage
        .put("packs/delta.pack", &pack.finalize())
        .await
        .unwrap();
    let err = keyed(&storage).read(&oid).await.unwrap_err();
    assert!(format!("{err:#}").contains("integrity check"), "{err:#}");
}

/// A damaged base is an error, not its ciphertext: that must not be kept in
/// memory and handed out as the base's content.
#[tokio::test]
async fn a_damaged_delta_base_is_not_cached_as_its_content() {
    use takewhale_compression::EncryptionKey;
    use takewhale_versioning::ObjectType;
    let key = EncryptionKey::from_bytes(vec![7; 32]).unwrap();
    let storage = Arc::new(MockBackend::new());
    let mut base = vec![b'a'; 10_000];
    base.extend_from_slice(b"UNIQUE_TAIL_BASE");
    let mut target = vec![b'a'; 10_000];
    target.extend_from_slice(b"UNIQUE_TAIL_TARG");
    let writer = ObjectDatabase::with_smart_compression(storage.clone(), 100)
        .with_at_rest_key(Some(EncryptionKey::from_bytes(vec![7; 32]).unwrap()));
    let base_oid = writer.write(ObjectType::Blob, &base).await.unwrap();
    let oid = writer
        .write_delta_against_base(ObjectType::Blob, &target, "f.bin", base_oid)
        .await
        .unwrap()
        .expect("fixture: delta accepted");
    let mut stored = storage.get(&base_oid.to_hex()).await.unwrap();
    *stored.last_mut().unwrap() ^= 0xFF;
    storage.put(&base_oid.to_hex(), &stored).await.unwrap();

    let odb =
        ObjectDatabase::with_smart_compression(storage.clone(), 100).with_at_rest_key(Some(key));
    let err = odb.read(&oid).await.unwrap_err();
    assert!(format!("{err:#}").contains("integrity check"), "{err:#}");
    assert!(odb.read(&base_oid).await.is_err());
}

/// A sealed packed object read without a key is not damaged: the reader must
/// say that the key is missing.
#[tokio::test]
async fn a_sealed_packed_object_without_a_key_is_not_called_damaged() {
    use takewhale_compression::EncryptionKey;
    use takewhale_versioning::{ObjectType, PackWriter};
    let content = b"packed and sealed".to_vec();
    let sealed = SmartCompressor::new()
        .with_key(EncryptionKey::from_bytes(vec![7; 32]).unwrap())
        .seal_bytes(content.clone())
        .unwrap();
    let oid = Oid::hash(&content);
    let mut pack = PackWriter::new();
    pack.add_object(oid, ObjectType::Blob, &sealed);
    let storage = Arc::new(MockBackend::new());
    storage
        .put("packs/sealed.pack", &pack.finalize())
        .await
        .unwrap();

    let err = ObjectDatabase::with_smart_compression(storage, 100)
        .read(&oid)
        .await
        .unwrap_err();
    assert!(format!("{err:#}").contains("no encryption key"), "{err:#}");
}

/// A plain base that reads but has other content is refused, and not kept in
/// memory under the base's id.
#[tokio::test]
async fn a_delta_base_with_wrong_content_is_refused() {
    use takewhale_versioning::ObjectType;
    let storage = Arc::new(MockBackend::new());
    let mut base = vec![b'a'; 10_000];
    base.extend_from_slice(b"UNIQUE_TAIL_BASE");
    let mut target = vec![b'a'; 10_000];
    target.extend_from_slice(b"UNIQUE_TAIL_TARG");
    let writer = ObjectDatabase::with_smart_compression(storage.clone(), 100);
    let base_oid = writer.write(ObjectType::Blob, &base).await.unwrap();
    let oid = writer
        .write_delta_against_base(ObjectType::Blob, &target, "f.bin", base_oid)
        .await
        .unwrap()
        .expect("fixture: delta accepted");
    let other = SmartCompressor::new()
        .compress_typed(&target, takewhale_compression::ObjectType::Unknown)
        .unwrap();
    storage.put(&base_oid.to_hex(), &other).await.unwrap();

    let odb = ObjectDatabase::with_smart_compression(storage.clone(), 100);
    let err = odb.read(&oid).await.unwrap_err();
    assert!(format!("{err:#}").contains("integrity check"), "{err:#}");
    assert!(odb.read(&base_oid).await.is_err());
}

/// A delta in the middle of a chain that rebuilds other bytes is refused, and
/// those bytes are not kept in memory under its id.
#[tokio::test]
async fn a_wrong_intermediate_delta_result_is_not_cached() {
    let storage = Arc::new(MockBackend::new());
    let [base, mid, top] =
        [&b"base bytes "[..], b"middle bytes ", b"top bytes "].map(|c| c.repeat(64));
    let [base_id, mid_id, top_id] = [&base, &mid, &top].map(|c| Oid::hash(c));
    let loose = SmartCompressor::new()
        .compress_typed(&base, takewhale_compression::ObjectType::Unknown)
        .unwrap();
    storage.put(&base_id.to_hex(), &loose).await.unwrap();
    // The middle delta rebuilds `top` instead of `mid`.
    for (id, delta, from, depth) in [
        (mid_id, payload(&base, &top), base_id, 1),
        (top_id, payload(&mid, &top), mid_id, 2),
    ] {
        let key = format!("deltas/{}", id.to_hex());
        storage.put(&key, &delta).await.unwrap();
        let meta = format!("base:{}:depth:{depth}", from.to_hex());
        storage
            .put(&format!("{key}.meta"), meta.as_bytes())
            .await
            .unwrap();
    }

    let odb = ObjectDatabase::with_smart_compression(storage.clone(), 100);
    assert!(odb.read(&top_id).await.is_err());
    assert!(odb.read(&mid_id).await.is_err());
}
