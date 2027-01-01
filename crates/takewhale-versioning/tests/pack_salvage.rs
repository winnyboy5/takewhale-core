// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #262: a damaged pack is salvaged. Its good entries go to a new pack that
//! is read back, its bad ids are restored (working files, then a "remote"),
//! and only then does the old pack move to quarantine. Every version reads
//! by its hash in the end, also after a kill between the new pack and the
//! quarantine. The 14 B0 damages, on the object pack and on the piece pack.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use takewhale_storage::{LocalBackend, StorageBackend};
use takewhale_versioning::fsck::Role;
use takewhale_versioning::{
    ChunkManifest, ChunkRef, ChunkType, Commit, FileMode, FsckChecker, FsckOptions, FsckRepair,
    IssueSeverity, ObjectDatabase, ObjectType, Oid, PackReader, Ref, RefDatabase, RepairOutcome,
    Signature, Tree, TreeEntry, list_quarantine,
};
use tempfile::TempDir;

/// The store, with a kill switch: once `arm` is set, the first pack stored
/// under `packs/` "kills the process": every later call hangs.
#[derive(Debug)]
struct Store {
    inner: LocalBackend,
    arm: AtomicBool,
    killed: AtomicBool,
    /// A ranged read of exactly (key, offset, len) fails as storage would.
    fail_range: Mutex<Option<(String, u64, u64)>>,
}

impl Store {
    async fn gate(&self) {
        if self.killed.load(Ordering::SeqCst) {
            std::future::pending::<()>().await;
        }
    }
    fn stored(&self, key: &str) {
        if self.arm.load(Ordering::SeqCst) && key.starts_with("packs/") && !key.ends_with(".jsonl")
        {
            self.killed.store(true, Ordering::SeqCst);
        }
    }
}

#[async_trait::async_trait]
impl StorageBackend for Store {
    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
        self.gate().await;
        self.inner.get(key).await
    }
    async fn put(&self, key: &str, data: &[u8]) -> anyhow::Result<()> {
        self.gate().await;
        self.inner.put(key, data).await?;
        self.stored(key);
        Ok(())
    }
    async fn put_file(&self, key: &str, src: &Path) -> anyhow::Result<()> {
        self.gate().await;
        self.inner.put_file(key, src).await?;
        self.stored(key);
        Ok(())
    }
    async fn exists(&self, key: &str) -> anyhow::Result<bool> {
        self.gate().await;
        self.inner.exists(key).await
    }
    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        self.gate().await;
        self.inner.delete(key).await
    }
    async fn list_objects(&self, prefix: &str) -> anyhow::Result<Vec<String>> {
        self.gate().await;
        self.inner.list_objects(prefix).await
    }
    async fn head(&self, key: &str) -> anyhow::Result<Option<u64>> {
        self.gate().await;
        self.inner.head(key).await
    }
    async fn get_range(&self, key: &str, offset: u64, len: u64) -> anyhow::Result<Vec<u8>> {
        self.gate().await;
        let fail = self.fail_range.lock().unwrap().clone();
        if fail.is_some_and(|(k, o, l)| k == key && o == offset && l == len) {
            anyhow::bail!("storage read failed: connection reset");
        }
        self.inner.get_range(key, offset, len).await
    }
    fn staging_dir(&self) -> Option<PathBuf> {
        self.inner.staging_dir()
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Pack {
    /// `packs/pack-<id>.pack`: commits, trees, small files, a difference.
    Objects,
    /// `packs/<id>` + `.jsonl`: the pieces of `b.bin`.
    Pieces,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Damage {
    Flip0,
    Flip5,
    Flip20,
    Flip64,
    FlipQuarter,
    FlipMiddle,
    FlipThreeQuarters,
    FlipLast,
    FlipEnd20,
    FlipEnd40,
    FlipIndex,
    TruncateHalf,
    ZeroLength,
    Append18,
    /// The whole entry a packed difference rests on (object pack only).
    DifferenceBase,
    /// C1: one index record's offset, pushed past the index (last record).
    RecordOffsetFar,
    /// C1: one index record's offset, one byte off (first record).
    RecordOffsetNear,
    /// C1: one index record's length cut (its top bit cleared), first record.
    RecordLenShrink,
    /// C1: the same, on the record of the packed difference.
    RecordLenShrinkDifference,
    /// C1: one index record's length grown (bit 20 set), the difference's.
    RecordLenGrowDifference,
}

/// (position in the pack of the record, its offset, its length) of each index record.
fn records(b: &[u8]) -> Vec<(usize, u64, u32)> {
    let n = b.len();
    let off = u64::from_le_bytes(b[n - 40..n - 32].try_into().unwrap()) as usize;
    let count = u32::from_le_bytes(b[off..off + 4].try_into().unwrap()) as usize;
    (0..count)
        .map(|i| {
            let at = off + 4 + 44 * i;
            let o = u64::from_le_bytes(b[at + 32..at + 40].try_into().unwrap());
            let l = u32::from_le_bytes(b[at + 40..at + 44].try_into().unwrap());
            (at, o, l)
        })
        .collect()
}

/// The record of the entry at the lowest offset, the highest, or the first
/// difference (`DELTA` at its offset).
fn record(b: &[u8], which: &str) -> Option<(usize, u64, u32)> {
    let mut all = records(b);
    all.sort_by_key(|r| r.1);
    match which {
        "first" => all.first().copied(),
        "last" => all.last().copied(),
        _ => all
            .into_iter()
            .find(|r| b[r.1 as usize..].starts_with(b"DELTA")),
    }
}

const DAMAGES: [Damage; 14] = [
    Damage::Flip0,
    Damage::Flip5,
    Damage::Flip20,
    Damage::Flip64,
    Damage::FlipQuarter,
    Damage::FlipMiddle,
    Damage::FlipThreeQuarters,
    Damage::FlipLast,
    Damage::FlipEnd20,
    Damage::FlipEnd40,
    Damage::FlipIndex,
    Damage::TruncateHalf,
    Damage::ZeroLength,
    Damage::Append18,
];

fn letters(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            b"abcdefghijklmnop \n"[(x >> 59) as usize % 18]
        })
        .collect()
}

struct Repo {
    _dir: TempDir,
    root: PathBuf,
    store: Arc<Store>,
    /// A copy of the store as it was before the damage: the "remote".
    remote: PathBuf,
    /// Every object id the history reaches (commits, trees, files).
    objects: Vec<Oid>,
    /// Every piece of `b.bin`.
    pieces: Vec<Oid>,
    /// (path, content) of every version of every file.
    versions: Vec<(String, Vec<u8>)>,
    /// The base of the packed difference (`v.txt` version 2).
    base: Oid,
}

fn odb(store: &Arc<Store>) -> ObjectDatabase {
    ObjectDatabase::with_smart_compression(store.clone(), 10)
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

impl Repo {
    async fn new() -> Repo {
        let dir = TempDir::new().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join(".takewhale")).unwrap();
        let store = Arc::new(Store {
            inner: LocalBackend::new(root.join("store").to_str().unwrap())
                .await
                .unwrap(),
            arm: AtomicBool::new(false),
            killed: AtomicBool::new(false),
            fail_range: Mutex::new(None),
        });
        let db = odb(&store);
        let mut objects = Vec::new();
        let mut versions = Vec::new();

        // Small files, the same in both versions.
        let mut small = Vec::new();
        for (n, name) in ["a.txt", "b.txt", "c.txt", "d.txt", "e.txt"]
            .iter()
            .enumerate()
        {
            let data = letters(11 + n as u64, 3000 + 700 * n);
            let id = db.write(ObjectType::Blob, &data).await.unwrap();
            objects.push(id);
            versions.push((name.to_string(), data.clone()));
            small.push((name.to_string(), id, data));
        }
        // `v.txt`: version 2 is version 1 and more, so `gc --repack` stores
        // version 1 as a difference on version 2 in the same pack.
        let v1 = letters(5, 24_000);
        let mut v2 = v1.clone();
        v2.extend(letters(9, 300));
        let v1_id = db.write(ObjectType::Blob, &v1).await.unwrap();
        let v2_id = db.write(ObjectType::Blob, &v2).await.unwrap();
        objects.extend([v1_id, v2_id]);
        versions.push(("v.txt".into(), v1.clone()));
        versions.push(("v.txt".into(), v2.clone()));

        // `b.bin` in pieces, by hand.
        let long = letters(3, 6 * 4096);
        let mut chunks = Vec::new();
        let mut pieces = Vec::new();
        for (n, part) in long.chunks(4096).enumerate() {
            let id = Oid::hash(part);
            db.write_full_chunk(&id, part).await.unwrap();
            pieces.push(id);
            chunks.push(ChunkRef {
                id,
                offset: 4096 * n as u64,
                size: part.len(),
                chunk_type: ChunkType::Generic,
                codec_hint: Default::default(),
            });
        }
        let b = Oid::hash(&long);
        let manifest = ChunkManifest {
            chunks,
            total_size: long.len() as u64,
            filename: Some("b.bin".into()),
        };
        store
            .put(
                &format!("manifests/{}", b.to_hex()),
                &manifest.to_bytes().unwrap(),
            )
            .await
            .unwrap();
        objects.push(b);
        versions.push(("b.bin".into(), long.clone()));

        let sig = Signature::now("T".into(), "t@example.com".into());
        let mut parent = None;
        for v in [&v1_id, &v2_id] {
            let mut tree = Tree::new();
            for (name, id, _) in &small {
                tree.add_entry(TreeEntry::new(name.clone(), FileMode::Regular, *id));
            }
            tree.add_entry(TreeEntry::new("v.txt".into(), FileMode::Regular, *v));
            tree.add_entry(TreeEntry::new("b.bin".into(), FileMode::Regular, b));
            let tree = tree.write(&db).await.unwrap();
            let mut commit = Commit::new(tree, sig.clone(), sig.clone(), "c".into());
            if let Some(p) = parent {
                commit.parents = vec![p];
            }
            let commit = commit.write(&db).await.unwrap();
            objects.extend([tree, commit]);
            parent = Some(commit);
        }
        RefDatabase::new(root.join(".takewhale"))
            .write(&Ref::new_direct("refs/heads/main".into(), parent.unwrap()))
            .await
            .unwrap();

        let next_newer: HashMap<Oid, Oid> = [(v1_id, v2_id)].into_iter().collect();
        odb(&store)
            .repack_with_bases(0, true, &next_newer, &HashSet::new())
            .await
            .unwrap();

        // The working folder holds the newest version of each file.
        for (name, _, data) in &small {
            std::fs::write(root.join(name), data).unwrap();
        }
        std::fs::write(root.join("v.txt"), &v2).unwrap();
        std::fs::write(root.join("b.bin"), &long).unwrap();

        let remote = root.join("remote");
        copy_dir(&root.join("store"), &remote);
        let repo = Repo {
            _dir: dir,
            root,
            store,
            remote,
            objects,
            pieces,
            versions,
            base: v2_id,
        };
        // Fixture: one pack of each kind, a difference in the object pack,
        // and nothing loose but the manifest.
        let obj = repo.pack_key(Pack::Objects).await;
        let reader = PackReader::new(repo.store.get(&obj).await.unwrap()).unwrap();
        assert!(
            reader.stats().delta_count >= 1,
            "fixture: no difference packed"
        );
        assert!(!repo.pack_key(Pack::Pieces).await.is_empty());
        assert!(repo.all_read().await.is_empty(), "fixture reads");
        repo
    }

    async fn pack_key(&self, pack: Pack) -> String {
        let keys = self.store.list_objects("packs/").await.unwrap();
        keys.into_iter()
            .find(|k| match pack {
                Pack::Objects => k.ends_with(".pack"),
                Pack::Pieces => !k.ends_with(".pack") && !k.ends_with(".jsonl"),
            })
            .unwrap_or_default()
    }

    async fn damage(&self, key: &str, damage: Damage) {
        let mut b = self.store.get(key).await.unwrap();
        let n = b.len();
        let flip = |b: &mut Vec<u8>, at: usize| b[at] ^= 0xFF;
        match damage {
            Damage::Flip0 => flip(&mut b, 0),
            Damage::Flip5 => flip(&mut b, 5),
            Damage::Flip20 => flip(&mut b, 20),
            Damage::Flip64 => flip(&mut b, 64),
            Damage::FlipQuarter => flip(&mut b, n / 4),
            Damage::FlipMiddle => flip(&mut b, n / 2),
            Damage::FlipThreeQuarters => flip(&mut b, n * 3 / 4),
            Damage::FlipLast => flip(&mut b, n - 1),
            Damage::FlipEnd20 => flip(&mut b, n - 20),
            Damage::FlipEnd40 => flip(&mut b, n - 40),
            Damage::FlipIndex => {
                // Inside the first record's id (a third of the way into a
                // `.jsonl`, which has no index).
                let off = u64::from_le_bytes(b[n - 40..n - 32].try_into().unwrap()) as usize;
                let at = if off + 14 < n { off + 14 } else { n / 3 };
                flip(&mut b, at)
            }
            Damage::TruncateHalf => b.truncate(n / 2),
            Damage::ZeroLength => b.clear(),
            Damage::Append18 => b.extend_from_slice(&[0x5A; 18]),
            Damage::RecordOffsetFar => {
                let (at, _, _) = record(&b, "last").unwrap();
                flip(&mut b, at + 32 + 4)
            }
            Damage::RecordOffsetNear => {
                let (at, _, _) = record(&b, "first").unwrap();
                b[at + 32] ^= 0x01;
            }
            Damage::RecordLenShrink | Damage::RecordLenShrinkDifference => {
                let which = if damage == Damage::RecordLenShrink {
                    "first"
                } else {
                    "delta"
                };
                let (at, _, len) = record(&b, which).unwrap();
                let top = 1u32 << (31 - len.leading_zeros());
                b[at + 40..at + 44].copy_from_slice(&(len ^ top).to_le_bytes());
            }
            Damage::RecordLenGrowDifference => {
                let (at, _, len) = record(&b, "delta").unwrap();
                b[at + 40..at + 44].copy_from_slice(&(len | 1 << 20).to_le_bytes());
            }
            Damage::DifferenceBase => {
                let reader = PackReader::new(b.clone()).unwrap();
                let (off, len) = reader.index().lookup(&self.base).unwrap();
                flip(&mut b, (off + u64::from(len) / 2) as usize)
            }
        }
        self.store.inner.put(key, &b).await.unwrap();
    }

    /// Every stored key with its bytes.
    async fn keys(&self) -> BTreeMap<String, Vec<u8>> {
        let mut out = BTreeMap::new();
        for key in self.store.list_objects("").await.unwrap() {
            out.insert(key.clone(), self.store.get(&key).await.unwrap());
        }
        out
    }

    /// What does not read by its hash: each object, each piece, and each
    /// version of each file by content.
    async fn all_read(&self) -> Vec<String> {
        let db = odb(&self.store);
        let mut bad = Vec::new();
        for id in &self.objects {
            if !matches!(db.read(id).await, Ok(d) if Oid::hash(&d) == *id) {
                bad.push(format!("object {id}"));
            }
        }
        for id in &self.pieces {
            if !matches!(db.get_chunk(id).await, Ok(d) if Oid::hash(&d) == *id) {
                bad.push(format!("piece {id}"));
            }
        }
        for (name, data) in &self.versions {
            if db.read(&Oid::hash(data)).await.ok().as_ref() != Some(data) {
                bad.push(format!("version of {name}"));
            }
        }
        bad
    }

    fn checker(&self) -> FsckChecker {
        FsckChecker::new_with_refdb(
            self.store.clone(),
            Some(RefDatabase::new(self.root.join(".takewhale"))),
        )
        .with_repo_root(&self.root)
    }

    /// One `fsck --repair`: check, repair, then the "remote" sends every
    /// reachable id that does not read (as a pull with no haves does).
    async fn repair(&self) -> RepairOutcome {
        let checker = self.checker();
        let report = checker.check(FsckOptions::default()).await.unwrap();
        let repair = FsckRepair::new(self.store.clone())
            .with_odb(checker.odb())
            .with_refdb(RefDatabase::new(self.root.join(".takewhale")))
            .with_repo_root(&self.root);
        let mut done = repair.repair(&report, false).await.unwrap();
        self.pull_missing().await;
        repair.mark_healed(&mut done).await;
        done
    }

    /// `fsck --repair` with no remote: only what is here.
    async fn repair_local(&self) -> RepairOutcome {
        let checker = self.checker();
        let report = checker.check(FsckOptions::default()).await.unwrap();
        FsckRepair::new(self.store.clone())
            .with_odb(checker.odb())
            .with_refdb(RefDatabase::new(self.root.join(".takewhale")))
            .with_repo_root(&self.root)
            .repair(&report, false)
            .await
            .unwrap()
    }

    async fn pull_missing(&self) {
        let remote: Arc<dyn StorageBackend> = Arc::new(
            LocalBackend::new(self.remote.to_str().unwrap())
                .await
                .unwrap(),
        );
        let remote = ObjectDatabase::with_smart_compression(remote, 10);
        let db = odb(&self.store);
        for id in &self.objects {
            if !matches!(db.read(id).await, Ok(d) if Oid::hash(&d) == *id)
                && let Ok(data) = remote.read(id).await
                && !db.is_chunked(id).await.unwrap_or(false)
            {
                db.store_again(&data).await.unwrap();
            }
        }
        for id in &self.pieces {
            if !matches!(db.get_chunk(id).await, Ok(d) if Oid::hash(&d) == *id) {
                let data = remote.get_chunk(id).await.unwrap();
                db.write_full_chunk(id, &data).await.unwrap();
            }
        }
    }

    async fn errors(&self) -> Vec<String> {
        let report = self.checker().check(FsckOptions::default()).await.unwrap();
        report
            .issues
            .iter()
            .filter(|i| i.severity == IssueSeverity::Error)
            .map(|i| i.message.clone())
            .collect()
    }
}

/// The rules `damage` to `pack` breaks.
async fn run(pack: Pack, damage: Damage, kill: bool) -> Vec<String> {
    let repo = Repo::new().await;
    let key = repo.pack_key(pack).await;
    let pristine = repo.keys().await;
    repo.damage(&key, damage).await;
    let damaged = repo.store.get(&key).await.unwrap();
    let mut broken = Vec::new();

    if repo.errors().await.is_empty() {
        broken.push("the damage is not reported".into());
    }
    if kill {
        // Killed right after the new pack is stored, before the quarantine.
        repo.store.arm.store(true, Ordering::SeqCst);
        let killed = async {
            while !repo.store.killed.load(Ordering::SeqCst) {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        };
        let cut = tokio::time::timeout(std::time::Duration::from_secs(60), async {
            let checker = repo.checker();
            let report = checker.check(FsckOptions::default()).await.unwrap();
            FsckRepair::new(repo.store.clone())
                .with_odb(checker.odb())
                .with_refdb(RefDatabase::new(repo.root.join(".takewhale")))
                .with_repo_root(&repo.root)
                .repair(&report, false)
                .await
        });
        let cut = tokio::select! {
            r = cut => r.is_ok(),
            _ = killed => false,
        };
        if cut || !repo.store.killed.load(Ordering::SeqCst) {
            broken.push("kill: repair did not store a new pack".into());
        }
        repo.store.arm.store(false, Ordering::SeqCst);
        repo.store.killed.store(false, Ordering::SeqCst);
        if !repo.store.exists(&key).await.unwrap() {
            broken.push("kill: the old pack left before the quarantine".into());
        }
    }

    for n in 1..=3 {
        let before = repo.keys().await;
        let done = repo.repair().await;
        // Rule 1: a key that was healthy and is gone: its id reads.
        let after = repo.keys().await;
        for (k, bytes) in &before {
            if pristine.get(k) != Some(bytes) || after.contains_key(k) {
                continue;
            }
            // A pack's `.jsonl` goes with its pack.
            if k.strip_suffix(".jsonl")
                .is_some_and(|p| !after.contains_key(p))
            {
                continue;
            }
            let name = k.rsplit('/').next().unwrap_or(k);
            let reads = match Oid::from_hex(name) {
                Ok(id) => {
                    let db = odb(&repo.store);
                    matches!(db.read(&id).await, Ok(d) if Oid::hash(&d) == id)
                        || matches!(db.get_chunk(&id).await, Ok(d) if Oid::hash(&d) == id)
                }
                Err(_) => false,
            };
            if !reads {
                broken.push(format!("run {n}: rule 1: healthy key gone: {k}"));
            }
        }
        // What is called restored reads.
        for (role, id) in &done.restored {
            let db = odb(&repo.store);
            let reads = match role {
                Role::Piece => matches!(db.get_chunk(id).await, Ok(d) if Oid::hash(&d) == *id),
                Role::Object => matches!(db.read(id).await, Ok(d) if Oid::hash(&d) == *id),
            };
            if !reads {
                broken.push(format!("run {n}: restored but unreadable: {role:?} {id}"));
            }
        }
        if repo.errors().await.is_empty() {
            break;
        }
    }
    for e in repo.errors().await {
        broken.push(format!("end: still reported: {e}"));
    }
    for e in repo.all_read().await {
        broken.push(format!("end: does not read: {e}"));
    }
    // Gone, or (the same entries give the same key) the healthy pack again.
    if repo.store.exists(&key).await.unwrap() && repo.store.get(&key).await.unwrap() == damaged {
        broken.push(format!("end: the damaged pack {key} is still in the store"));
    }
    let held = list_quarantine(&repo.root).await.unwrap();
    if !held
        .iter()
        .any(|e| e.kind == "pack" && std::fs::read(&e.path).unwrap() == damaged)
    {
        broken.push("end: the damaged pack is not in quarantine".into());
    }
    broken
}

async fn all(pack: Pack) {
    let mut failed = Vec::new();
    for damage in DAMAGES {
        let broken = run(pack, damage, false).await;
        if !broken.is_empty() {
            failed.push(format!("{damage:?}: {}", broken.join("; ")));
        }
    }
    assert!(failed.is_empty(), "{pack:?} pack:\n{}", failed.join("\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_damage_to_the_object_pack_is_mended() {
    all(Pack::Objects).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_damage_to_the_piece_pack_is_mended() {
    all(Pack::Pieces).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_difference_whose_base_is_damaged_is_rebuilt_whole() {
    let broken = run(Pack::Objects, Damage::DifferenceBase, false).await;
    assert!(broken.is_empty(), "{}", broken.join("\n"));
    let repo = Repo::new().await;
    let key = repo.pack_key(Pack::Objects).await;
    repo.damage(&key, Damage::DifferenceBase).await;
    repo.repair().await;
    assert!(repo.all_read().await.is_empty());
    // Version 1 lost its base in the old pack: it is rebuilt and stored
    // loose (I2), so the new pack holds no difference.
    let new = repo.pack_key(Pack::Objects).await;
    assert_ne!(new, key);
    let reader = PackReader::new(repo.store.get(&new).await.unwrap()).unwrap();
    assert_eq!(reader.stats().delta_count, 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_kill_between_the_new_pack_and_the_quarantine_loses_nothing() {
    let mut failed = Vec::new();
    for pack in [Pack::Objects, Pack::Pieces] {
        for damage in [Damage::FlipMiddle, Damage::FlipEnd20, Damage::FlipEnd40] {
            let broken = run(pack, damage, true).await;
            if !broken.is_empty() {
                failed.push(format!("{pack:?} {damage:?}: {}", broken.join("; ")));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_damaged_jsonl_is_found_and_rebuilt() {
    let mut failed = Vec::new();
    for damage in DAMAGES {
        let repo = Repo::new().await;
        let key = format!("{}.jsonl", repo.pack_key(Pack::Pieces).await);
        let good = repo.store.get(&key).await.unwrap();
        repo.damage(&key, damage).await;
        if repo.store.get(&key).await.unwrap() == good {
            continue;
        }
        if repo.errors().await.is_empty() {
            failed.push(format!("{damage:?}: not reported"));
            continue;
        }
        repo.repair().await;
        let errors = repo.errors().await;
        if !errors.is_empty() || repo.store.get(&key).await.unwrap() != good {
            failed.push(format!("{damage:?}: not rebuilt: {errors:?}"));
        }
        let held = list_quarantine(&repo.root).await.unwrap();
        if !held
            .iter()
            .any(|e| e.kind == "pack" && e.path.to_string_lossy().ends_with(".jsonl"))
        {
            failed.push(format!("{damage:?}: the old .jsonl was not kept"));
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// C1: one damaged index record (no entry byte damaged). No entry is judged
/// bad, and repair with no remote mends the pack from what it holds: no
/// healthy entry is dropped unseen (gone with the pack to quarantine).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_damaged_index_record_loses_and_condemns_no_healthy_entry() {
    let mut failed = Vec::new();
    for pack in [Pack::Objects, Pack::Pieces] {
        for damage in [
            Damage::RecordOffsetFar,
            Damage::RecordOffsetNear,
            Damage::RecordLenShrink,
            Damage::RecordLenShrinkDifference,
            Damage::RecordLenGrowDifference,
        ] {
            let repo = Repo::new().await;
            let key = repo.pack_key(pack).await;
            let bytes = repo.store.get(&key).await.unwrap();
            if record(&bytes, "delta").is_none()
                && matches!(
                    damage,
                    Damage::RecordLenShrinkDifference | Damage::RecordLenGrowDifference
                )
            {
                continue;
            }
            repo.damage(&key, damage).await;
            let damaged = repo.store.get(&key).await.unwrap();
            let mut broken = Vec::new();
            if repo.errors().await.is_empty() {
                broken.push("not reported".to_string());
            }
            // Rule 2: no entry is judged bad (no entry byte is damaged).
            let salvage = odb(&repo.store).salvage_pack(&key).await.unwrap();
            let bad = salvage.bad();
            if !bad.is_empty() {
                broken.push(format!("healthy entries judged bad: {bad:?}"));
            }
            let done = repo.repair_local().await;
            if !done.lost.is_empty() || !done.errors.is_empty() {
                broken.push(format!("lost {:?}, errors {:?}", done.lost, done.errors));
            }
            for e in repo.all_read().await {
                broken.push(format!("does not read: {e}"));
            }
            for e in repo.errors().await {
                broken.push(format!("still reported: {e}"));
            }
            if repo.store.exists(&key).await.unwrap()
                && repo.store.get(&key).await.unwrap() == damaged
            {
                broken.push("the damaged pack is still in the store".into());
            }
            if !broken.is_empty() {
                failed.push(format!("{pack:?} {damage:?}: {}", broken.join("; ")));
            }
        }
    }
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

/// I1: a storage error while a difference is judged says nothing about its
/// bytes: it is kept, and the pack stays where it is. Once reads work, the
/// next repair mends the pack.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_error_while_judging_a_difference_keeps_it_and_its_pack() {
    let repo = Repo::new().await;
    let key = repo.pack_key(Pack::Objects).await;
    let (_, off, len) = record(&repo.store.get(&key).await.unwrap(), "delta").unwrap();
    repo.damage(&key, Damage::FlipEnd20).await;
    let damaged = repo.store.get(&key).await.unwrap();
    *repo.store.fail_range.lock().unwrap() = Some((key.clone(), off, u64::from(len)));
    let done = repo.repair_local().await;
    assert!(
        done.restored.is_empty() && done.lost.is_empty() && done.quarantined.is_empty(),
        "nothing is condemned on a failed read: {done:?}"
    );
    assert_eq!(
        repo.store.get(&key).await.unwrap(),
        damaged,
        "the pack is not moved"
    );
    *repo.store.fail_range.lock().unwrap() = None;
    repo.repair_local().await;
    assert!(repo.all_read().await.is_empty());
    assert!(repo.errors().await.is_empty());
}

/// Loop 2: a pack whose header reads but whose index is not usable is
/// skipped by reads; the "not found" error of an object it holds names the
/// pack and points at `fsck --repair` (and keeps the "not found" text that
/// checkout matches).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_from_a_pack_with_a_damaged_index_names_the_pack_and_repair() {
    let repo = Repo::new().await;
    let key = repo.pack_key(Pack::Objects).await;
    repo.damage(&key, Damage::RecordOffsetFar).await;
    let err = odb(&repo.store).read(&repo.objects[0]).await.unwrap_err();
    let text = format!("{err:#}");
    assert!(text.contains("not found: no loose object"), "{text}");
    assert!(text.contains(&key), "names the damaged pack: {text}");
    assert!(text.contains("takewhale fsck --repair"), "{text}");
}
