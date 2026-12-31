// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #257: `fsck --repair` keeps its rules in every combination of one id that
//! is a piece of `b.bin` and, maybe, the whole file `a.txt`.
//! #263: each stored copy is judged and mended on its own, as a piece or as
//! a file (`Role`): no limit is left for a loose file or a file difference.

use futures::StreamExt;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use takewhale_compression::{Compressor, ZlibCompressor};
use takewhale_storage::{LocalBackend, StorageBackend};
use takewhale_versioning::fsck::Role;
use takewhale_versioning::{
    ChunkManifest, ChunkRef, ChunkType, Commit, DeltaEncoder, FileMode, FsckChecker, FsckOptions,
    FsckRepair, IssueSeverity, ObjectDatabase, ObjectType, Oid, PackWriter, Ref, RefDatabase,
    Signature, Tree, TreeEntry,
};
use tempfile::TempDir;

/// The store, with a switch that makes every write fail.
#[derive(Debug)]
struct Store {
    inner: LocalBackend,
    full: AtomicBool,
    refused: AtomicUsize,
}

#[async_trait::async_trait]
impl StorageBackend for Store {
    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
        self.inner.get(key).await
    }
    async fn put(&self, key: &str, data: &[u8]) -> anyhow::Result<()> {
        if self.full.load(Ordering::SeqCst) {
            self.refused.fetch_add(1, Ordering::SeqCst);
            anyhow::bail!("injected I/O error writing {key}");
        }
        self.inner.put(key, data).await
    }
    async fn exists(&self, key: &str) -> anyhow::Result<bool> {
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
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum File {
    None,
    Loose,
    Delta,
    Packed,
    /// #263: a small file stored through a manifest of one piece, its own id.
    Manifest,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Piece {
    Full,
    Difference,
    OverFull,
    Packed,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Damage {
    None,
    PieceFlipped,
    PieceGone,
    PieceBaseFlipped,
    PieceBaseGone,
    FileBaseFlipped,
    FileBaseGone,
    FileFlipped,
    /// #263: the piece and the file both damaged.
    BothFlipped,
    /// #263: the full copy under a healthy difference of the piece.
    FullUnderDifference,
    /// #263: every `.meta` of the id (the file's difference, the piece's).
    MetaFlipped,
}

/// When the working files with the good bytes are there.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Copy_ {
    Never,
    FromStart,
    AfterRun1,
    AfterRun2,
}

/// The repair run in which every write fails; 0: none.
type Write = u8;

/// What repair is known not to do. A case under a limit must show exactly
/// that, so the test fails once it is mended.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Limit {
    /// A file only in a damaged pack: check names the pack, not the file (#262).
    PackedFile,
    /// A piece only in a damaged pack (drafts/issues.md 3, #262).
    PackedPiece,
}

#[derive(Debug, Clone, Copy)]
struct Case(File, Piece, Damage, Copy_, Write);

impl Case {
    fn exists(self) -> bool {
        let Case(file, piece, damage, ..) = self;
        match damage {
            Damage::PieceBaseFlipped | Damage::PieceBaseGone => {
                matches!(piece, Piece::Difference | Piece::OverFull)
            }
            Damage::FileBaseFlipped | Damage::FileBaseGone => file == File::Delta,
            Damage::FileFlipped => file != File::None,
            Damage::BothFlipped => {
                matches!(file, File::Loose | File::Delta | File::Manifest) && piece != Piece::Packed
            }
            Damage::FullUnderDifference => piece == Piece::OverFull,
            Damage::MetaFlipped => {
                file == File::Delta || matches!(piece, Piece::Difference | Piece::OverFull)
            }
            _ => true,
        }
    }

    fn limit(self) -> Option<Limit> {
        use Damage::{FileFlipped, PieceFlipped};
        let Case(file, piece, damage, copy, _) = self;
        let packed_piece = piece == Piece::Packed;
        match (file, damage) {
            // Shown by check alone, with or without a good copy.
            (File::Packed, FileFlipped) if !packed_piece => Some(Limit::PackedFile),
            _ if copy == Copy_::Never => None,
            // Beside a packed file the piece is read from that pack.
            (File::None | File::Loose | File::Delta | File::Manifest, PieceFlipped)
                if packed_piece =>
            {
                Some(Limit::PackedPiece)
            }
            _ => None,
        }
    }
}

fn letters(seed: u64, n: usize) -> Vec<u8> {
    let mut x = seed;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            b"abcdefghijklmnop"[(x >> 60) as usize]
        })
        .collect()
}

struct Repo {
    _dir: TempDir,
    root: PathBuf,
    store: Arc<Store>,
    x: Vec<u8>,
    long: Vec<u8>,
    id: Oid,
    b: Oid,
}

/// A database with nothing cached.
fn odb(store: &Arc<Store>) -> ObjectDatabase {
    ObjectDatabase::with_smart_compression(store.clone(), 10)
}

impl Repo {
    fn refdb(&self) -> RefDatabase {
        RefDatabase::new(self.root.join(".takewhale"))
    }

    async fn pack(&self, name: &str, id: Oid, stored: &[u8]) {
        let mut pack = PackWriter::new();
        pack.add_object(id, ObjectType::Blob, stored);
        let key = format!("packs/{name}.pack");
        self.store.put(&key, &pack.finalize()).await.unwrap();
    }

    async fn new(case: Case) -> Repo {
        let Case(file, piece, ..) = case;
        let dir = TempDir::new().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join(".takewhale")).unwrap();
        let store = Arc::new(Store {
            inner: LocalBackend::new(root.join("store").to_str().unwrap())
                .await
                .unwrap(),
            full: AtomicBool::new(false),
            refused: AtomicUsize::new(0),
        });
        let x = letters(7, 4096);
        let mut long = x.clone();
        long.extend(letters(3, 4096));
        let id = Oid::hash(&x);
        let repo = Repo {
            _dir: dir,
            root,
            store: store.clone(),
            x: x.clone(),
            long: long.clone(),
            id,
            b: Oid::hash(&long),
        };
        let hex = id.to_hex();

        // The whole file first: the piece would make its write be skipped.
        match file {
            File::None | File::Manifest => {}
            File::Loose => {
                odb(&store).write(ObjectType::Blob, &x).await.unwrap();
            }
            File::Delta => {
                let small = odb(&store);
                let base = small.write(ObjectType::Blob, &x[..4050]).await.unwrap();
                small
                    .write_delta_against_base(ObjectType::Blob, &x, "a.txt", base)
                    .await
                    .unwrap()
                    .expect("stored as a difference");
            }
            File::Packed => {
                odb(&store).write(ObjectType::Blob, &x).await.unwrap();
                let stored = store.get(&hex).await.unwrap();
                store.delete(&hex).await.unwrap();
                repo.pack("file", id, &stored).await;
            }
        }
        // `b.bin` by hand: `write_chunked` keeps a file under 1 MiB whole.
        let full = format!("chunks/{hex}");
        let mut chunks = Vec::new();
        for (n, part) in long.chunks(4096).enumerate() {
            let part_id = Oid::hash(part);
            odb(&store).write_full_chunk(&part_id, part).await.unwrap();
            chunks.push(ChunkRef {
                id: part_id,
                offset: 4096 * n as u64,
                size: part.len(),
                chunk_type: ChunkType::Generic,
                codec_hint: Default::default(),
            });
        }
        let manifest = ChunkManifest {
            chunks,
            total_size: long.len() as u64,
            filename: Some("b.bin".into()),
        };
        let key = format!("manifests/{}", repo.b.to_hex());
        store
            .put(&key, &manifest.to_bytes().unwrap())
            .await
            .unwrap();
        if file == File::Manifest {
            let one = ChunkManifest {
                chunks: vec![ChunkRef {
                    id,
                    offset: 0,
                    size: x.len(),
                    chunk_type: ChunkType::Generic,
                    codec_hint: Default::default(),
                }],
                total_size: x.len() as u64,
                filename: Some("a.txt".into()),
            };
            store
                .put(&format!("manifests/{hex}"), &one.to_bytes().unwrap())
                .await
                .unwrap();
        }
        assert!(odb(&store).read(&repo.b).await.unwrap() == long);
        let stored = store.get(&full).await.unwrap();
        match piece {
            Piece::Full => {}
            Piece::Packed => {
                store.delete(&full).await.unwrap();
                repo.pack("piece", id, &stored).await;
            }
            Piece::Difference | Piece::OverFull => {
                store.delete(&full).await.unwrap();
                let base = &x[..4000];
                let writer = odb(&store);
                writer
                    .write_full_chunk(&Oid::hash(base), base)
                    .await
                    .unwrap();
                let delta = ZlibCompressor::default_level()
                    .compress(&DeltaEncoder::encode(base, &x).to_bytes())
                    .unwrap();
                writer
                    .write_chunk_delta(&id, &Oid::hash(base), &delta)
                    .await
                    .unwrap();
                if piece == Piece::OverFull {
                    store.put(&full, &stored).await.unwrap();
                }
            }
        }

        let trees = odb(&store);
        let mut tree = Tree::new();
        if file != File::None {
            tree.add_entry(TreeEntry::new("a.txt".into(), FileMode::Regular, id));
        }
        tree.add_entry(TreeEntry::new("b.bin".into(), FileMode::Regular, repo.b));
        let tree = tree.write(&trees).await.unwrap();
        let sig = Signature::now("T".into(), "t@example.com".into());
        let commit = Commit::new(tree, sig.clone(), sig, "c".into());
        let commit = commit.write(&trees).await.unwrap();
        repo.refdb()
            .write(&Ref::new_direct("refs/heads/main".into(), commit))
            .await
            .unwrap();
        repo
    }

    async fn flip(&self, key: &str) {
        let mut bytes = self.store.get(key).await.unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        self.store.put(key, &bytes).await.unwrap();
    }

    async fn damage(&self, case: Case) {
        let Case(file, piece, damage, ..) = case;
        let hex = self.id.to_hex();
        let piece_base = format!("chunks/{}", Oid::hash(&self.x[..4000]).to_hex());
        let file_base = Oid::hash(&self.x[..4050]).to_hex();
        let primary = match piece {
            Piece::Full => format!("chunks/{hex}"),
            Piece::Difference | Piece::OverFull => format!("chunk-deltas/{hex}"),
            Piece::Packed => "packs/piece.pack".into(),
        };
        match damage {
            Damage::None => {}
            Damage::PieceFlipped => self.flip(&primary).await,
            Damage::PieceGone => {
                for key in [
                    primary,
                    format!("chunk-deltas/{hex}.meta"),
                    format!("chunks/{hex}"),
                ] {
                    if self.store.exists(&key).await.unwrap() {
                        self.store.delete(&key).await.unwrap();
                    }
                }
            }
            Damage::PieceBaseFlipped => self.flip(&piece_base).await,
            Damage::PieceBaseGone => self.store.delete(&piece_base).await.unwrap(),
            Damage::FileBaseFlipped => self.flip(&file_base).await,
            Damage::FileBaseGone => self.store.delete(&file_base).await.unwrap(),
            Damage::FileFlipped => self.flip_file(file, &hex).await,
            Damage::BothFlipped => {
                self.flip(&primary).await;
                self.flip_file(file, &hex).await;
            }
            Damage::FullUnderDifference => self.flip(&format!("chunks/{hex}")).await,
            Damage::MetaFlipped => {
                for key in [
                    format!("deltas/{hex}.meta"),
                    format!("chunk-deltas/{hex}.meta"),
                ] {
                    if self.store.exists(&key).await.unwrap() {
                        self.flip(&key).await;
                    }
                }
            }
        }
    }

    async fn flip_file(&self, file: File, hex: &str) {
        match file {
            File::None => unreachable!(),
            File::Loose => self.flip(hex).await,
            File::Delta => self.flip(&format!("deltas/{hex}")).await,
            File::Packed => self.flip("packs/file.pack").await,
            File::Manifest => self.flip(&format!("manifests/{hex}")).await,
        }
    }

    /// Every stored key with its bytes.
    async fn keys(&self) -> BTreeMap<String, Vec<u8>> {
        let mut out = BTreeMap::new();
        for key in self.store.list_objects("").await.unwrap() {
            let bytes = self.store.get(&key).await.unwrap();
            out.insert(key, bytes);
        }
        out
    }

    /// The object `id` reads, as a piece or as a file.
    async fn reads(&self, id: &Oid, piece: bool) -> bool {
        let fresh = odb(&self.store);
        let data = if piece {
            fresh.get_chunk(id).await
        } else {
            fresh.read(id).await
        };
        matches!(data, Ok(d) if Oid::hash(&d) == *id)
    }

    /// The files of the commit that read, byte for byte.
    async fn files(&self, file: File) -> Vec<&'static str> {
        let mut out = Vec::new();
        if file != File::None && odb(&self.store).read(&self.id).await.ok() == Some(self.x.clone())
        {
            out.push("a.txt");
        }
        if odb(&self.store).read(&self.b).await.ok() == Some(self.long.clone()) {
            out.push("b.bin");
        }
        out
    }

    fn checker(&self) -> FsckChecker {
        FsckChecker::new_with_refdb(self.store.clone(), Some(self.refdb()))
            .with_repo_root(&self.root)
    }
}

/// Cases in which the store refused at least one write.
static REFUSED_CASES: AtomicUsize = AtomicUsize::new(0);

/// The rules `case` breaks.
async fn run(case: Case) -> Vec<String> {
    let Case(file, _, _, copy, write) = case;
    let repo = Repo::new(case).await;
    let pristine = repo.keys().await;
    let both = if file == File::None { 1 } else { 2 };
    assert_eq!(repo.files(file).await.len(), both, "fixture: {case:?}");
    repo.damage(case).await;
    let good_copy = || {
        if file != File::None {
            std::fs::write(repo.root.join("a.txt"), &repo.x).unwrap();
        }
        std::fs::write(repo.root.join("b.bin"), &repo.long).unwrap();
    };
    if copy == Copy_::FromStart {
        good_copy();
    }

    let mut broken = Vec::new();
    for n in 1..=3u8 {
        if (n == 2 && copy == Copy_::AfterRun1) || (n == 3 && copy == Copy_::AfterRun2) {
            good_copy();
        }
        let before = repo.keys().await;
        let read_before = repo.files(file).await;

        repo.store.full.store(write == n, Ordering::SeqCst);
        let checker = repo.checker();
        let report = checker.check(FsckOptions::default()).await.unwrap();
        let repair = FsckRepair::new(repo.store.clone())
            .with_odb(checker.odb())
            .with_refdb(repo.refdb())
            .with_repo_root(&repo.root);
        let done = repair.repair(&report, false).await;
        repo.store.full.store(false, Ordering::SeqCst);
        let done = match done {
            Ok(d) => d,
            Err(e) => {
                broken.push(format!("run {n}: repair failed: {e:#}"));
                break;
            }
        };

        if n == 1
            && case.0 == File::Packed
            && case.2 == Damage::PieceFlipped
            && matches!(case.1, Piece::Full | Piece::Difference)
            && !repo.reads(&repo.id, true).await
        {
            broken.push("run 1: the pack did not mend the piece".into());
        }
        // 1. What was healthy stays, or its object reads back.
        let after = repo.keys().await;
        for (key, bytes) in &before {
            if pristine.get(key) != Some(bytes) || after.get(key) == Some(bytes) {
                continue;
            }
            // A difference and its `.meta` are one copy.
            let payload = key.strip_suffix(".meta");
            if payload.is_some_and(|p| pristine.get(p) != before.get(p)) {
                continue;
            }
            let meta = format!("{key}.meta");
            if payload.is_none() && pristine.get(&meta) != before.get(&meta) {
                continue;
            }
            let name = key.rsplit('/').next().unwrap_or(key);
            let name = name.trim_end_matches(".meta");
            let reads = match Oid::from_hex(name) {
                Ok(id) => repo.reads(&id, key.starts_with("chunk")).await,
                Err(_) => false,
            };
            if !reads {
                broken.push(format!("run {n}: rule 1: healthy key gone: {key}"));
            }
        }
        // 2. What read still reads.
        let read_after = repo.files(file).await;
        for name in &read_before {
            if !read_after.contains(name) {
                broken.push(format!("run {n}: rule 2: {name} no longer reads"));
            }
        }
        // 3. What is called restored reads as what it was broken as: a
        // piece as a piece, a file as a file.
        for (role, id) in &done.restored {
            if !repo.reads(id, *role == Role::Piece).await {
                broken.push(format!(
                    "run {n}: rule 3: restored but unreadable: {role:?} {id}"
                ));
            }
        }
        let a_read = read_after.contains(&"a.txt");
        // Under this limit only the file is damaged, so no restore of it is
        // true while it does not read.
        if case.limit() == Some(Limit::PackedFile)
            && !a_read
            && done.restored.contains(&(Role::Object, repo.id))
        {
            broken.push(format!("run {n}: known limit: falsely restored"));
        }
        // 4. What does not read is reported.
        let again = repo.checker().check(FsckOptions::default()).await.unwrap();
        let named = |id: &Oid| {
            again
                .issues
                .iter()
                .filter(|i| i.severity == IssueSeverity::Error)
                .any(|i| i.oid == Some(*id) || i.message.contains(&id.to_hex()))
        };
        if case.limit() == Some(Limit::PackedFile) {
            let pack = again
                .issues
                .iter()
                .any(|i| i.message.contains("Pack file corrupt"));
            if a_read || named(&repo.id) || !pack {
                broken.push(format!("run {n}: known limit PackedFile no longer holds"));
            }
        } else if file != File::None && !a_read && !named(&repo.id) {
            broken.push(format!(
                "run {n}: rule 4: a.txt does not read, not reported"
            ));
        }
        if !read_after.contains(&"b.bin") && !named(&repo.id) && !named(&repo.b) {
            broken.push(format!(
                "run {n}: rule 4: b.bin does not read, not reported"
            ));
        }
    }
    // A failed write is one that repair tried: in the first run that has a
    // source, a damaged piece is written, unless one of these holds.
    let Case(_, piece, damage, ..) = case;
    // A packed file is a source from the first run on, so it has mended the
    // piece before run 2 can fail (checked after run 1).
    let source_and_failure = matches!((copy, write), (Copy_::FromStart, 1))
        || (matches!((copy, write), (Copy_::AfterRun1, 2)) && file != File::Packed);
    let piece_damaged = matches!(
        damage,
        Damage::PieceFlipped
            | Damage::PieceGone
            | Damage::PieceBaseFlipped
            | Damage::PieceBaseGone
            | Damage::BothFlipped
    ) || (damage == Damage::MetaFlipped
        && matches!(piece, Piece::Difference | Piece::OverFull));
    // A whole good copy is stored beside the damaged difference.
    let good_beside = piece == Piece::OverFull && damage != Damage::PieceGone;
    // The damaged-pack limit: the piece is only in that pack.
    let bad_pack = piece == Piece::Packed && damage == Damage::PieceFlipped;
    // The pack of the whole file holds the same bytes, and they are read for
    // the piece. Not so for a flipped piece of its own.
    let in_file_pack = file == File::Packed
        && !(matches!(piece, Piece::Full | Piece::Difference) && damage == Damage::PieceFlipped);
    if source_and_failure
        && piece_damaged
        && !(good_beside || bad_pack || in_file_pack)
        && repo.store.refused.load(Ordering::SeqCst) == 0
    {
        broken.push(format!("run {write}: no write was refused"));
    }
    // 5. With a good copy, everything reads in the end, but for the limits.
    if copy != Copy_::Never {
        let limit = case.limit();
        let read = repo.files(file).await;
        // a.txt reads through the piece when it is stored through a manifest.
        let a_lost = limit == Some(Limit::PackedFile)
            || (limit == Some(Limit::PackedPiece) && file == File::Manifest);
        if file != File::None && read.contains(&"a.txt") == a_lost {
            broken.push(format!("end: rule 5: a.txt, limit {limit:?}"));
        }
        if read.contains(&"b.bin") == (limit == Some(Limit::PackedPiece)) {
            broken.push(format!("end: rule 5: b.bin, limit {limit:?}"));
        }
    }
    // 6. With a good copy and no limit, every stored copy is judged on its
    // own: in the end the check finds nothing wrong, also not a bad copy that
    // reads never use (a full piece under a healthy difference).
    // A damaged pack stays reported until packs are mended (#262), even when
    // everything reads from the other pack.
    let pack_flipped = (file == File::Packed && damage == Damage::FileFlipped)
        || (piece == Piece::Packed && damage == Damage::PieceFlipped);
    if copy != Copy_::Never && case.limit().is_none() && !pack_flipped {
        let last = repo.checker().check(FsckOptions::default()).await.unwrap();
        for i in last
            .issues
            .iter()
            .filter(|i| i.severity == IssueSeverity::Error)
        {
            broken.push(format!("end: rule 6: still reported: {}", i.message));
        }
    }
    if repo.store.refused.load(Ordering::SeqCst) > 0 {
        REFUSED_CASES.fetch_add(1, Ordering::SeqCst);
    }
    broken
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
async fn fsck_repair_keeps_its_rules_in_every_combination() {
    use Damage::*;
    let mut cases = Vec::new();
    for file in [
        File::None,
        File::Loose,
        File::Delta,
        File::Packed,
        File::Manifest,
    ] {
        for piece in [
            Piece::Full,
            Piece::Difference,
            Piece::OverFull,
            Piece::Packed,
        ] {
            for damage in [
                None,
                PieceFlipped,
                PieceGone,
                PieceBaseFlipped,
                PieceBaseGone,
                FileBaseFlipped,
                FileBaseGone,
                FileFlipped,
                BothFlipped,
                FullUnderDifference,
                MetaFlipped,
            ] {
                for copy in [
                    Copy_::Never,
                    Copy_::FromStart,
                    Copy_::AfterRun1,
                    Copy_::AfterRun2,
                ] {
                    for write in 0..=2 {
                        let case = Case(file, piece, damage, copy, write);
                        if case.exists() {
                            cases.push(case);
                        }
                    }
                }
            }
        }
    }
    let ran = cases.len();
    let under = |limit| cases.iter().filter(|c| c.limit() == Some(limit)).count();
    let limits = [under(Limit::PackedFile), under(Limit::PackedPiece)];
    // Not spawned: a repair's future is not `Send`.
    let failed: BTreeMap<String, Vec<String>> = futures::stream::iter(cases)
        .map(|case| async move { (format!("{case:?}"), run(case).await) })
        .buffer_unordered(16)
        .filter(|(_, broken)| futures::future::ready(!broken.is_empty()))
        .collect()
        .await;
    let list: String = failed
        .iter()
        .map(|(case, broken)| format!("{case}: {}\n", broken.join("; ")))
        .collect();
    assert!(
        failed.is_empty(),
        "{} of {ran} break a rule:\n{list}",
        failed.len()
    );
    assert_eq!(ran, 1560, "combinations");
    assert_eq!(limits, [36, 36], "cases under each known limit");
    // Pinned, so that the condition on "no write was refused" cannot shrink
    // unseen. In the other cases no write fails, there is no source, or
    // nothing has to be written.
    assert_eq!(REFUSED_CASES.load(Ordering::SeqCst), 133, "refused writes");
}
