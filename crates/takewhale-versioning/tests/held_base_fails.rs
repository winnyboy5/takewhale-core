// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Reading a chunk difference over an awkward base: a source that says it
//! holds it and cannot deliver it, and a loose copy that cannot be read.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use takewhale_compression::{Compressor, SmartCompressor, TypeAwareCompressor};
use takewhale_storage::{LocalBackend, StorageBackend};
use takewhale_versioning::{
    ChunkSource, DeltaEncoder, ObjectDatabase, ObjectType, Oid, PackKind, StreamingPackWriter,
};
use tempfile::TempDir;

/// Holds `id`; delivers `answer`, or an error when there is none.
struct Failing {
    id: Oid,
    answer: Option<Vec<u8>>,
}

#[async_trait::async_trait]
impl ChunkSource for Failing {
    async fn fetch_full_chunk(&self, id: &Oid) -> anyhow::Result<Option<Vec<u8>>> {
        if *id != self.id {
            return Ok(None);
        }
        match &self.answer {
            Some(bytes) => Ok(Some(bytes.clone())),
            None => anyhow::bail!("cannot read"),
        }
    }

    async fn holds(&self, id: &Oid) -> bool {
        *id == self.id
    }
}

async fn difference(db: &ObjectDatabase, base: &[u8], target: &[u8]) {
    let delta = takewhale_compression::ZlibCompressor::default_level()
        .compress(&DeltaEncoder::encode(base, target).to_bytes())
        .unwrap();
    db.write_chunk_delta(&Oid::hash(target), &Oid::hash(base), &delta)
        .await
        .unwrap();
}

#[tokio::test]
async fn a_source_that_fails_leaves_the_local_chain() {
    let dir = TempDir::new().unwrap();
    let storage = LocalBackend::new(dir.path()).await.unwrap();
    let db = ObjectDatabase::new(Arc::new(storage), 100);
    let first = b"the full chunk at the end of the chain ".repeat(64);
    let second = [first.as_slice(), b"one".as_slice()].concat();
    let third = [second.as_slice(), b"two".as_slice()].concat();
    db.put_compressed_chunk(&Oid::hash(&first), &first)
        .await
        .unwrap();
    difference(&db, &first, &second).await;
    difference(&db, &second, &third).await;

    for answer in [None, Some(b"wrong bytes".to_vec())] {
        let source = Failing {
            id: Oid::hash(&second),
            answer,
        };
        let got = db
            .get_chunk_with_source(&Oid::hash(&third), Some(&source))
            .await
            .unwrap();
        assert_eq!(got, third);
    }
}

#[tokio::test]
async fn an_unreadable_loose_base_is_read_from_its_pack_under_the_difference() {
    let dir = TempDir::new().unwrap();
    let storage = Arc::new(LocalBackend::new(dir.path()).await.unwrap());
    let db = ObjectDatabase::with_smart_compression(storage.clone(), 100);
    let base = b"a base with a bad loose copy and a good packed one ".repeat(64);
    let target = [base.as_slice(), b"changed".as_slice()].concat();
    let id = Oid::hash(&base);

    let work = TempDir::new().unwrap();
    let mut pack = StreamingPackWriter::new_open_ended(PackKind::CloudObject, work.path())
        .await
        .unwrap();
    let packed = SmartCompressor::new()
        .compress_typed(&base, takewhale_compression::ObjectType::Unknown)
        .unwrap();
    pack.write_object(id, ObjectType::Blob, &packed)
        .await
        .unwrap();
    let pack = pack.finalize_cloud().await.unwrap();
    let name: String = pack.pack_oid.iter().map(|b| format!("{b:02x}")).collect();
    let bytes = std::fs::read(&pack.temp_path).unwrap();
    storage.put(&format!("packs/{name}"), &bytes).await.unwrap();

    db.put_compressed_chunk(&id, &base).await.unwrap();
    difference(&db, &base, &target).await;
    // A folder in the loose copy's place: it is there, and reading it fails.
    let loose = file_holding(dir.path(), &id.to_hex()).expect("the loose base");
    std::fs::remove_file(&loose).unwrap();
    std::fs::create_dir(&loose).unwrap();

    let got = db.get_chunk(&Oid::hash(&target)).await.unwrap();
    assert_eq!(got, target);
}

#[tokio::test]
async fn a_damaged_difference_that_still_applies_is_an_error() {
    let dir = TempDir::new().unwrap();
    let storage = Arc::new(LocalBackend::new(dir.path()).await.unwrap());
    let db = ObjectDatabase::new(storage.clone(), 100);
    let base = b"a base under a difference that is damaged ".repeat(64);
    let target = [base.as_slice(), b"as written".as_slice()].concat();
    let other = [base.as_slice(), b"something else".as_slice()].concat();
    db.put_compressed_chunk(&Oid::hash(&base), &base)
        .await
        .unwrap();
    difference(&db, &base, &target).await;
    let damaged = takewhale_compression::ZlibCompressor::default_level()
        .compress(&DeltaEncoder::encode(&base, &other).to_bytes())
        .unwrap();
    let key = format!("chunk-deltas/{}", Oid::hash(&target).to_hex());
    storage.delete(&key).await.unwrap();
    storage.put(&key, &damaged).await.unwrap();

    let err = db.get_chunk(&Oid::hash(&target)).await.unwrap_err();
    assert!(err.to_string().contains("integrity check"), "{err}");
}

/// The file whose name ends the object id `hex`.
fn file_holding(dir: &std::path::Path, hex: &str) -> Option<std::path::PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        if path.is_dir() {
            file_holding(&path, hex)
        } else {
            let name = path.file_name()?.to_str()?;
            (name.len() >= 60 && hex.ends_with(name)).then_some(path)
        }
    })
}
