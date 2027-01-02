// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Integration tests for FSCK (File System Check) functionality

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use takewhale_storage::{LocalBackend, StorageBackend};
use takewhale_versioning::fsck::Role;
use takewhale_versioning::{
    Commit, FileMode, FsckChecker, FsckOptions, FsckRepair, IssueCategory, IssueSeverity,
    ObjectDatabase, ObjectType, Oid, Ref, RefDatabase, Signature, Tree, TreeEntry,
};
use tempfile::TempDir;

/// Create a test repository with some objects
async fn setup_test_repo() -> (TempDir, Arc<LocalBackend>, ObjectDatabase) {
    let temp_dir = TempDir::new().unwrap();
    let storage = Arc::new(
        LocalBackend::new(temp_dir.path().to_str().unwrap())
            .await
            .unwrap(),
    );
    let odb = ObjectDatabase::new(storage.clone(), 100);

    (temp_dir, storage, odb)
}

#[tokio::test]
async fn test_fsck_clean_repository() {
    let (_temp_dir, storage, odb) = setup_test_repo().await;

    // Write some valid objects
    let blob1 = odb
        .write(ObjectType::Blob, b"test content 1")
        .await
        .unwrap();
    let _blob2 = odb
        .write(ObjectType::Blob, b"test content 2")
        .await
        .unwrap();
    let _blob3 = odb
        .write(ObjectType::Blob, b"test content 3")
        .await
        .unwrap();

    // Create a commit
    let commit = Commit::new(
        blob1, // Using blob1 as tree for simplicity
        Signature::now("Test".to_string(), "test@example.com".to_string()),
        Signature::now("Test".to_string(), "test@example.com".to_string()),
        "Test commit".to_string(),
    );
    let commit_data = takewhale_versioning::format::serialize(&commit).unwrap();
    let commit_oid = odb.write(ObjectType::Commit, &commit_data).await.unwrap();

    // Create a reference
    let main_ref = Ref::new_direct("refs/heads/main".to_string(), commit_oid);
    let ref_data = takewhale_versioning::format::serialize(&main_ref).unwrap();
    storage.put("refs/heads/main", &ref_data).await.unwrap();

    // Run FSCK
    let checker = FsckChecker::new(storage);
    let report = checker.check(FsckOptions::default()).await.unwrap();

    // Clean repository should have no issues
    assert_eq!(report.total_issues(), 0);
    assert!(!report.has_errors());
    assert!(report.objects_checked > 0);
    assert_eq!(report.refs_checked, 1);
}

#[tokio::test]
async fn test_fsck_detect_corrupted_object() {
    let (_temp_dir, storage, odb) = setup_test_repo().await;

    // Write a valid object
    let valid_oid = odb.write(ObjectType::Blob, b"valid content").await.unwrap();

    // Corrupt the object by writing different content at the same location.
    // ODB reads/writes objects by the bare `oid.to_hex()` key (LocalBackend
    // applies "objects/" + shard-fanout internally when resolving the
    // physical path) — the logical StorageBackend key has neither.
    let corrupted_key = valid_oid.to_hex();
    storage
        .put(&corrupted_key, b"corrupted data")
        .await
        .unwrap();

    // Run FSCK
    let checker = FsckChecker::new(storage);
    let report = checker.check(FsckOptions::default()).await.unwrap();

    // Should detect checksum mismatch
    assert!(report.has_errors());
    assert!(report.corrupted_objects > 0);

    let errors = report.issues_by_severity(IssueSeverity::Error);
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .any(|e| matches!(e.category, IssueCategory::ChecksumMismatch))
    );
}

#[tokio::test]
async fn test_fsck_detect_missing_object() {
    let (_temp_dir, storage, odb) = setup_test_repo().await;

    // Create a tree object
    let tree = odb.write(ObjectType::Blob, b"tree content").await.unwrap();

    // Create a commit referencing the tree
    let commit = Commit::new(
        tree,
        Signature::now("Test".to_string(), "test@example.com".to_string()),
        Signature::now("Test".to_string(), "test@example.com".to_string()),
        "Test commit".to_string(),
    );
    let commit_data = takewhale_versioning::format::serialize(&commit).unwrap();
    let commit_oid = odb.write(ObjectType::Commit, &commit_data).await.unwrap();

    // Create a reference to the commit
    let main_ref = Ref::new_direct("refs/heads/main".to_string(), commit_oid);
    let ref_data = takewhale_versioning::format::serialize(&main_ref).unwrap();
    storage.put("refs/heads/main", &ref_data).await.unwrap();

    // Now delete the tree object that the commit references
    // (bare `oid.to_hex()` key — see test_fsck_detect_corrupted_object).
    let tree_key = tree.to_hex();
    storage.delete(&tree_key).await.unwrap();

    // Run FSCK with connectivity check
    let checker = FsckChecker::new(storage);
    let options = FsckOptions {
        check_connectivity: true,
        ..Default::default()
    };
    let report = checker.check(options).await.unwrap();

    // Should detect missing tree object
    assert!(report.has_errors());
    assert!(report.missing_objects > 0);

    let errors = report.issues_by_severity(IssueSeverity::Error);
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .any(|e| matches!(e.category, IssueCategory::MissingObject))
    );
}

#[tokio::test]
async fn test_fsck_detect_broken_reference() {
    let (_temp_dir, storage, _odb) = setup_test_repo().await;

    // Create a reference pointing to a non-existent commit
    let fake_oid = Oid::hash(b"nonexistent");
    let broken_ref = Ref::new_direct("refs/heads/broken".to_string(), fake_oid);
    let ref_data = takewhale_versioning::format::serialize(&broken_ref).unwrap();
    storage.put("refs/heads/broken", &ref_data).await.unwrap();

    // Run FSCK
    let checker = FsckChecker::new(storage);
    let report = checker.check(FsckOptions::default()).await.unwrap();

    // Should detect broken reference
    assert!(report.has_errors());
    assert!(report.broken_refs > 0);

    let errors = report.issues_by_severity(IssueSeverity::Error);
    assert!(!errors.is_empty());
    assert!(
        errors
            .iter()
            .any(|e| matches!(e.category, IssueCategory::BrokenReference))
    );
}

#[tokio::test]
async fn test_fsck_quick_mode() {
    let (_temp_dir, storage, odb) = setup_test_repo().await;

    // Create some objects
    odb.write(ObjectType::Blob, b"content 1").await.unwrap();
    odb.write(ObjectType::Blob, b"content 2").await.unwrap();

    // Run quick FSCK
    let checker = FsckChecker::new(storage);
    let report = checker.check(FsckOptions::quick()).await.unwrap();

    // Quick mode should check objects and refs, but not connectivity
    assert!(report.objects_checked > 0);
    assert_eq!(report.total_issues(), 0);
}

#[tokio::test]
async fn test_fsck_full_mode() {
    let (_temp_dir, storage, odb) = setup_test_repo().await;

    // Create objects
    let blob1 = odb.write(ObjectType::Blob, b"content 1").await.unwrap();
    let blob2 = odb.write(ObjectType::Blob, b"content 2").await.unwrap();

    // Create a commit
    let commit = Commit::new(
        blob1,
        Signature::now("Test".to_string(), "test@example.com".to_string()),
        Signature::now("Test".to_string(), "test@example.com".to_string()),
        "Test".to_string(),
    );
    let commit_data = takewhale_versioning::format::serialize(&commit).unwrap();
    let commit_oid = odb.write(ObjectType::Commit, &commit_data).await.unwrap();

    // Create reference
    let main_ref = Ref::new_direct("refs/heads/main".to_string(), commit_oid);
    let ref_data = takewhale_versioning::format::serialize(&main_ref).unwrap();
    storage.put("refs/heads/main", &ref_data).await.unwrap();

    // Run full FSCK (includes dangling object detection)
    let checker = FsckChecker::new(storage);
    let report = checker.check(FsckOptions::full()).await.unwrap();

    // blob2 is dangling (not referenced by any commit)
    let info_issues = report.issues_by_severity(IssueSeverity::Info);
    assert!(
        info_issues.iter().any(|e| {
            matches!(e.category, IssueCategory::DanglingObject) && e.oid == Some(blob2)
        })
    );
}

/// A repository laid out like the CLI's: `<root>/.takewhale` holds the object
/// store and the refs, `<root>` is the working tree.
struct Layout {
    _tmp: TempDir,
    root: PathBuf,
    storage: Arc<LocalBackend>,
}

impl Layout {
    async fn new() -> Self {
        let tmp = TempDir::new().unwrap();
        let root = tmp.path().to_path_buf();
        let storage = Arc::new(
            LocalBackend::new(root.join(".takewhale").to_str().unwrap())
                .await
                .unwrap(),
        );
        Layout {
            _tmp: tmp,
            root,
            storage,
        }
    }

    fn refdb(&self) -> RefDatabase {
        RefDatabase::new(self.root.join(".takewhale"))
    }

    fn checker(&self) -> FsckChecker {
        FsckChecker::new_with_refdb(self.storage.clone(), Some(self.refdb()))
            .with_repo_root(&self.root)
    }

    fn repair(&self, checker: &FsckChecker) -> FsckRepair {
        FsckRepair::new(self.storage.clone())
            .with_odb(checker.odb())
            .with_refdb(self.refdb())
            .with_repo_root(&self.root)
    }

    /// Commit one file `photo.bin` (also left in the working tree).
    async fn commit_photo(&self, data: &[u8]) -> Oid {
        let odb = ObjectDatabase::with_smart_compression(self.storage.clone(), 1000);
        let blob = odb
            .write_with_path(ObjectType::Blob, data, "photo.bin")
            .await
            .unwrap();
        let mut tree = Tree::new();
        tree.add_entry(TreeEntry::new(
            "photo.bin".to_string(),
            FileMode::Regular,
            blob,
        ));
        let tree_oid = tree.write(&odb).await.unwrap();
        let sig = Signature::now("T".to_string(), "t@example.com".to_string());
        let commit = Commit::new(tree_oid, sig.clone(), sig, "c".to_string());
        let commit_oid = commit.write(&odb).await.unwrap();
        self.refdb()
            .write(&Ref::new_direct("refs/heads/main".to_string(), commit_oid))
            .await
            .unwrap();
        std::fs::write(self.root.join("photo.bin"), data).unwrap();
        blob
    }

    /// Flip one byte of the stored loose object; returns the damaged bytes.
    async fn damage(&self, oid: Oid) -> Vec<u8> {
        let mut bytes = self.storage.get(&oid.to_hex()).await.unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] ^= 0xFF;
        self.storage.put(&oid.to_hex(), &bytes).await.unwrap();
        bytes
    }
}

/// Every file under `dir` with its size.
fn snapshot(dir: &Path) -> BTreeMap<PathBuf, u64> {
    let mut out = BTreeMap::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return out;
    };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            out.extend(snapshot(&p));
        } else {
            out.insert(p.clone(), std::fs::metadata(&p).unwrap().len());
        }
    }
    out
}

fn photo_bytes() -> Vec<u8> {
    (0..4096u32)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
        .collect()
}

#[tokio::test]
async fn test_fsck_repair_broken_reference() {
    let repo = Layout::new().await;
    // Written through RefDatabase, as the real commands do: a raw
    // `storage.put` lands somewhere else and hid BUG-007.
    let fake_oid = Oid::hash(b"nonexistent");
    repo.refdb()
        .write(&Ref::new_direct("refs/heads/broken".to_string(), fake_oid))
        .await
        .unwrap();

    let checker = repo.checker();
    let report = checker.check(FsckOptions::default()).await.unwrap();
    assert!(report.has_errors());
    assert_eq!(report.repairable_issues().len(), 1);

    repo.repair(&checker).repair(&report, false).await.unwrap();

    assert!(
        !repo.refdb().exists("refs/heads/broken").await.unwrap(),
        "the broken ref must really be gone"
    );
    // Its value is the only pointer to a lost commit: saved, not discarded.
    let saved = repo
        .root
        .join(".takewhale/quarantine/refs/refs/heads/broken");
    assert_eq!(
        std::fs::read_to_string(&saved).unwrap().trim(),
        fake_oid.to_hex(),
        "the removed ref's value must be kept in quarantine"
    );
    let again = repo.checker().check(FsckOptions::default()).await.unwrap();
    assert!(
        !again.has_errors(),
        "re-check must confirm: {:?}",
        again.issues
    );
}

#[tokio::test]
async fn test_fsck_repair_corrupt_blob_without_source_is_quarantined() {
    let repo = Layout::new().await;
    let blob = repo.commit_photo(&photo_bytes()).await;
    let damaged = repo.damage(blob).await;
    std::fs::remove_file(repo.root.join("photo.bin")).unwrap();

    let checker = repo.checker();
    let report = checker.check(FsckOptions::default()).await.unwrap();
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.category == IssueCategory::ChecksumMismatch && i.oid == Some(blob)),
        "fixture: damage unseen: {:?}",
        report.issues
    );

    repo.repair(&checker).repair(&report, false).await.unwrap();

    let kept: Vec<_> = snapshot(&repo.root.join(".takewhale/quarantine"))
        .into_keys()
        .collect();
    assert_eq!(kept.len(), 1, "damaged bytes must be kept, got {kept:?}");
    assert_eq!(std::fs::read(&kept[0]).unwrap(), damaged);
    assert!(
        kept[0].to_string_lossy().contains(&blob.to_hex()),
        "quarantine entry must identify the object: {kept:?}"
    );
    assert!(!repo.storage.exists(&blob.to_hex()).await.unwrap());

    let again = repo.checker().check(FsckOptions::default()).await.unwrap();
    assert!(
        again
            .issues
            .iter()
            .any(|i| i.category == IssueCategory::MissingObject && i.oid == Some(blob)),
        "the object is gone, fsck must stay red: {:?}",
        again.issues
    );
}

#[tokio::test]
async fn test_fsck_repair_dry_run_changes_nothing_on_disk() {
    let repo = Layout::new().await;
    let blob = repo.commit_photo(&photo_bytes()).await;
    repo.damage(blob).await;
    repo.refdb()
        .write(&Ref::new_direct(
            "refs/heads/broken".to_string(),
            Oid::hash(b"nonexistent"),
        ))
        .await
        .unwrap();
    std::fs::remove_file(repo.root.join("photo.bin")).unwrap();

    let checker = repo.checker();
    let report = checker.check(FsckOptions::default()).await.unwrap();
    let before = snapshot(&repo.root);

    let plan = repo.repair(&checker).repair(&report, true).await.unwrap();

    assert_eq!(before, snapshot(&repo.root), "dry run touched the disk");
    assert!(plan.dry_run);

    // The real run does exactly what the plan said.
    let done = repo.repair(&checker).repair(&report, false).await.unwrap();
    assert_eq!(plan.quarantined, done.quarantined);
    assert_eq!(plan.restored, done.restored);
    assert_eq!(plan.refs_removed, done.refs_removed);
    assert_eq!(plan.unrestorable_files, done.unrestorable_files);
    assert_eq!(done.unrestorable_files, vec!["photo.bin".to_string()]);
}

#[tokio::test]
async fn test_fsck_repair_restores_blob_from_working_file() {
    let repo = Layout::new().await;
    let data = photo_bytes();
    let blob = repo.commit_photo(&data).await;
    repo.damage(blob).await;

    let checker = repo.checker();
    let report = checker.check(FsckOptions::default()).await.unwrap();
    repo.repair(&checker).repair(&report, false).await.unwrap();

    let again = repo.checker().check(FsckOptions::default()).await.unwrap();
    assert!(
        !again.has_errors(),
        "restored repo must be clean: {:?}",
        again.issues
    );
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    assert_eq!(odb.read(&blob).await.unwrap(), data);
}

#[tokio::test]
async fn test_fsck_repair_never_removes_head() {
    let repo = Layout::new().await;
    // A repository with history whose HEAD names a branch that is gone.
    repo.commit_photo(&photo_bytes()).await;
    repo.refdb()
        .write(&Ref::new_symbolic(
            "HEAD".to_string(),
            "refs/heads/gone".to_string(),
        ))
        .await
        .unwrap();

    let checker = repo.checker();
    let report = checker.check(FsckOptions::default()).await.unwrap();
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.category == IssueCategory::BrokenReference && !i.repairable),
        "fixture: this HEAD must be reported, not repairable: {:?}",
        report.issues
    );
    // Even a forged repairable report cannot make repair remove HEAD.
    let mut forged = takewhale_versioning::FsckReport::new();
    forged.add_issue(
        takewhale_versioning::FsckIssue::new(
            IssueSeverity::Warning,
            IssueCategory::BrokenReference,
            "forged".to_string(),
        )
        .with_ref("HEAD".to_string())
        .repairable(),
    );
    repo.repair(&checker).repair(&forged, false).await.unwrap();

    assert!(repo.refdb().exists("HEAD").await.unwrap());
}

/// A fresh repository has a HEAD that names a branch with no commit yet.
/// That is healthy, not a broken reference (IMP-011).
#[tokio::test]
async fn test_fsck_unborn_head_in_empty_repository_is_healthy() {
    let repo = Layout::new().await;
    repo.refdb()
        .write(&Ref::new_symbolic(
            "HEAD".to_string(),
            "refs/heads/main".to_string(),
        ))
        .await
        .unwrap();
    for options in [FsckOptions::default(), FsckOptions::quick()] {
        let report = repo.checker().check(options).await.unwrap();
        assert_eq!(report.total_issues(), 0, "got: {:?}", report.issues);
    }
}

#[tokio::test]
async fn test_fsck_connectivity_check() {
    let (_temp_dir, storage, odb) = setup_test_repo().await;

    // Create a chain of commits
    let tree = odb.write(ObjectType::Blob, b"tree content").await.unwrap();

    let commit1 = Commit::new(
        tree,
        Signature::now("Test".to_string(), "test@example.com".to_string()),
        Signature::now("Test".to_string(), "test@example.com".to_string()),
        "First commit".to_string(),
    );
    let commit1_data = takewhale_versioning::format::serialize(&commit1).unwrap();
    let commit1_oid = odb.write(ObjectType::Commit, &commit1_data).await.unwrap();

    let commit2 = Commit::with_parents(
        tree,
        vec![commit1_oid],
        Signature::now("Test".to_string(), "test@example.com".to_string()),
        Signature::now("Test".to_string(), "test@example.com".to_string()),
        "Second commit".to_string(),
    );
    let commit2_data = takewhale_versioning::format::serialize(&commit2).unwrap();
    let commit2_oid = odb.write(ObjectType::Commit, &commit2_data).await.unwrap();

    // Create reference to commit2
    let main_ref = Ref::new_direct("refs/heads/main".to_string(), commit2_oid);
    let ref_data = takewhale_versioning::format::serialize(&main_ref).unwrap();
    storage.put("refs/heads/main", &ref_data).await.unwrap();

    // Run FSCK with connectivity check
    let checker = FsckChecker::new(storage);
    let options = FsckOptions {
        check_connectivity: true,
        ..Default::default()
    };

    let report = checker.check(options).await.unwrap();

    // Should have no errors
    assert!(!report.has_errors());
    assert_eq!(report.total_issues(), 0);
}

#[tokio::test]
async fn test_fsck_max_objects_limit() {
    let (_temp_dir, storage, odb) = setup_test_repo().await;

    // Create multiple objects
    for i in 0..10 {
        let content = format!("content {}", i);
        odb.write(ObjectType::Blob, content.as_bytes())
            .await
            .unwrap();
    }

    // Run FSCK with max objects limit
    let checker = FsckChecker::new(storage);
    let options = FsckOptions {
        max_objects: 5,
        ..Default::default()
    };

    let report = checker.check(options).await.unwrap();

    // Should only check 5 objects
    assert_eq!(report.objects_checked, 5);
}

/// A crash in the middle of `repack` leaves an object both loose and packed.
/// `read` prefers the loose copy, so damage there hides an intact packed one.
#[tokio::test]
async fn test_fsck_repair_restores_damaged_loose_object_from_pack() {
    let repo = Layout::new().await;
    let data = photo_bytes();
    let blob = repo.commit_photo(&data).await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 100);
    odb.repack(10_000, false).await.unwrap();
    assert!(
        repo.storage.exists(&blob.to_hex()).await.unwrap(),
        "fixture: loose copy must remain next to the pack"
    );
    let damaged = repo.damage(blob).await;
    std::fs::remove_file(repo.root.join("photo.bin")).unwrap();

    let checker = repo.checker();
    let report = checker.check(FsckOptions::default()).await.unwrap();
    assert!(
        report
            .issues
            .iter()
            .any(|i| i.category == IssueCategory::ChecksumMismatch && i.oid == Some(blob)),
        "fixture: damage unseen: {:?}",
        report.issues
    );

    let done = repo.repair(&checker).repair(&report, false).await.unwrap();

    assert_eq!(
        done.restored,
        vec![(Role::Object, blob)],
        "the pack holds a good copy"
    );
    assert!(done.unrestorable_files.is_empty());
    let kept: Vec<_> = snapshot(&repo.root.join(".takewhale/quarantine"))
        .into_keys()
        .collect();
    assert_eq!(kept.len(), 1, "damaged loose bytes are kept, not deleted");
    assert_eq!(std::fs::read(&kept[0]).unwrap(), damaged);
    let again = repo.checker().check(FsckOptions::default()).await.unwrap();
    assert!(!again.has_errors(), "{:?}", again.issues);
}

/// Wraps the real store and injects faults / records reads.
#[derive(Debug)]
struct Probe {
    inner: Arc<LocalBackend>,
    fail_exists: std::sync::Mutex<Option<String>>,
    fail_put: std::sync::Mutex<Option<String>>,
    fail_get: std::sync::Mutex<Option<String>>,
    fail_delete_nth: std::sync::Mutex<Option<usize>>,
    deletes: std::sync::atomic::AtomicUsize,
    gets: std::sync::Mutex<Vec<String>>,
    exists_calls: std::sync::Mutex<std::collections::HashMap<String, usize>>,
}

impl Probe {
    fn new(inner: Arc<LocalBackend>) -> Arc<Self> {
        Arc::new(Probe {
            inner,
            fail_exists: Default::default(),
            fail_put: Default::default(),
            fail_get: Default::default(),
            fail_delete_nth: Default::default(),
            deletes: Default::default(),
            gets: Default::default(),
            exists_calls: Default::default(),
        })
    }
}

#[async_trait::async_trait]
impl StorageBackend for Probe {
    async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
        self.gets.lock().unwrap().push(key.to_string());
        if self.fail_get.lock().unwrap().as_deref() == Some(key) {
            anyhow::bail!("injected I/O error reading {key}");
        }
        self.inner.get(key).await
    }
    async fn put(&self, key: &str, data: &[u8]) -> anyhow::Result<()> {
        if self.fail_put.lock().unwrap().as_deref() == Some(key) {
            anyhow::bail!("injected I/O error writing {key}");
        }
        self.inner.put(key, data).await
    }
    async fn exists(&self, key: &str) -> anyhow::Result<bool> {
        *self
            .exists_calls
            .lock()
            .unwrap()
            .entry(key.to_string())
            .or_default() += 1;
        if self.fail_exists.lock().unwrap().as_deref() == Some(key) {
            anyhow::bail!("injected I/O error probing {key}");
        }
        self.inner.exists(key).await
    }
    async fn delete(&self, key: &str) -> anyhow::Result<()> {
        let n = self
            .deletes
            .fetch_add(1, std::sync::atomic::Ordering::SeqCst)
            + 1;
        if *self.fail_delete_nth.lock().unwrap() == Some(n) {
            anyhow::bail!("injected failure on delete #{n}");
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

impl Layout {
    fn probe_checker(&self, probe: &Arc<Probe>) -> FsckChecker {
        FsckChecker::new_with_refdb(probe.clone(), Some(self.refdb())).with_repo_root(&self.root)
    }

    fn probe_repair(&self, probe: &Arc<Probe>, checker: &FsckChecker) -> FsckRepair {
        FsckRepair::new(probe.clone())
            .with_odb(checker.odb())
            .with_refdb(self.refdb())
            .with_repo_root(&self.root)
    }

    /// Commit `entries` as the tree of one commit on refs/heads/main.
    async fn commit_entries(&self, odb: &ObjectDatabase, entries: &[(&str, Oid)]) -> Oid {
        let mut tree = Tree::new();
        for (name, blob) in entries {
            tree.add_entry(TreeEntry::new(name.to_string(), FileMode::Regular, *blob));
        }
        let tree_oid = tree.write(odb).await.unwrap();
        let sig = Signature::now("T".to_string(), "t@example.com".to_string());
        let commit = Commit::new(tree_oid, sig.clone(), sig, "c".to_string());
        let commit_oid = commit.write(odb).await.unwrap();
        self.refdb()
            .write(&Ref::new_direct("refs/heads/main".to_string(), commit_oid))
            .await
            .unwrap();
        commit_oid
    }
}

/// A read/probe error is not "missing": it must never make a good branch
/// repairable (CRITICAL 1).
#[tokio::test]
async fn test_fsck_probe_error_is_not_a_missing_commit() {
    let repo = Layout::new().await;
    let blob = repo.commit_photo(&photo_bytes()).await;
    let head = repo
        .refdb()
        .read("refs/heads/main")
        .await
        .unwrap()
        .oid
        .unwrap();
    let probe = Probe::new(repo.storage.clone());
    *probe.fail_exists.lock().unwrap() = Some(head.to_hex());

    let checker = repo.probe_checker(&probe);
    // No object pass: it would read (and cache) the commit before the ref
    // check probes it.
    let report = checker
        .check(FsckOptions {
            check_objects: false,
            ..FsckOptions::default()
        })
        .await
        .unwrap();

    assert!(report.has_errors(), "an unreadable commit is an error");
    assert!(
        report.repairable_issues().is_empty(),
        "an I/O error must not be repairable: {:?}",
        report.issues
    );
    repo.probe_repair(&probe, &checker)
        .repair(&report, false)
        .await
        .unwrap();
    assert!(repo.refdb().exists("refs/heads/main").await.unwrap());
    let _ = blob;
}

/// Even from a stale report that lists the ref as broken, repair re-probes
/// the target and leaves a ref whose commit exists (CRITICAL 1b).
#[tokio::test]
async fn test_fsck_repair_reprobes_before_removing_a_ref() {
    let repo = Layout::new().await;
    repo.commit_photo(&photo_bytes()).await;
    let mut report = takewhale_versioning::FsckReport::new();
    report.add_issue(
        takewhale_versioning::FsckIssue::new(
            IssueSeverity::Error,
            IssueCategory::BrokenReference,
            "stale".to_string(),
        )
        .with_ref("refs/heads/main".to_string())
        .repairable(),
    );
    let checker = repo.checker();
    let done = repo.repair(&checker).repair(&report, false).await.unwrap();
    assert!(repo.refdb().exists("refs/heads/main").await.unwrap());
    assert!(done.refs_removed.is_empty());
}

/// Lazy clones write tracking refs for branches whose objects were never
/// downloaded. Repair never touches `refs/remotes/` (CRITICAL 2).
#[tokio::test]
async fn test_fsck_repair_never_removes_remote_tracking_refs() {
    let repo = Layout::new().await;
    repo.refdb()
        .write(&Ref::new_direct(
            "refs/remotes/origin/feature".to_string(),
            Oid::hash(b"lazy, not downloaded"),
        ))
        .await
        .unwrap();

    let checker = repo.checker();
    let report = checker.check(FsckOptions::default()).await.unwrap();
    let issue = report
        .issues
        .iter()
        .find(|i| i.ref_name.as_deref() == Some("refs/remotes/origin/feature"))
        .expect("still reported");
    assert!(!issue.repairable, "{issue:?}");
    assert!(issue.message.contains("fetch"), "hint: {}", issue.message);

    let done = repo.repair(&checker).repair(&report, false).await.unwrap();
    assert!(
        repo.refdb()
            .exists("refs/remotes/origin/feature")
            .await
            .unwrap()
    );
    assert!(done.refs_removed.is_empty());

    // Even a hand-built report cannot make repair remove it.
    let mut forced = takewhale_versioning::FsckReport::new();
    forced.add_issue(
        takewhale_versioning::FsckIssue::new(
            IssueSeverity::Error,
            IssueCategory::BrokenReference,
            "forced".to_string(),
        )
        .with_ref("refs/remotes/origin/feature".to_string())
        .repairable(),
    );
    let done = repo.repair(&checker).repair(&forced, false).await.unwrap();
    assert!(
        repo.refdb()
            .exists("refs/remotes/origin/feature")
            .await
            .unwrap()
    );
    assert!(done.refs_removed.is_empty());
}

/// A delta-stored blob is found by a cheap probe; the walk must not
/// reconstruct it (IMPORTANT 5).
#[tokio::test]
async fn test_fsck_walk_does_not_read_delta_stored_blobs() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::new(repo.storage.clone(), 100);
    let mut base = vec![b'a'; 10_000];
    base.extend_from_slice(b"UNIQUE_TAIL_BASE");
    let base_oid = odb.write(ObjectType::Blob, &base).await.unwrap();
    let mut target = vec![b'a'; 10_000];
    target.extend_from_slice(b"UNIQUE_TAIL_TARG");
    let delta_oid = odb
        .write_delta_against_base(ObjectType::Blob, &target, "f.bin", base_oid)
        .await
        .unwrap()
        .expect("fixture: delta accepted");
    repo.commit_entries(&odb, &[("f.bin", delta_oid)]).await;
    let probe = Probe::new(repo.storage.clone());

    let report = repo
        .probe_checker(&probe)
        .check(FsckOptions {
            check_objects: false,
            check_refs: false,
            check_dangling: false,
            check_chunk_deltas: false,
            check_connectivity: true,
            ..FsckOptions::default()
        })
        .await
        .unwrap();

    assert!(!report.has_errors(), "{:?}", report.issues);
    let gets = probe.gets.lock().unwrap();
    assert!(
        !gets
            .iter()
            .any(|k| k.contains(&delta_oid.to_hex()) || k.contains(&base_oid.to_hex())),
        "the walk reconstructed a delta chain: {gets:?}"
    );
}

/// A saved ref is dropped only when the live ref of that name has the SAME
/// value and that commit reads. A different value, or no ref, keeps it.
#[tokio::test]
async fn test_fsck_sweep_drops_saved_ref_only_for_the_same_readable_value() {
    let repo = Layout::new().await;
    repo.commit_photo(&photo_bytes()).await;
    let head = repo
        .refdb()
        .read("refs/heads/main")
        .await
        .unwrap()
        .oid
        .unwrap();
    let saved = repo
        .root
        .join(".takewhale/quarantine/refs/refs/heads/feature");
    std::fs::create_dir_all(saved.parent().unwrap()).unwrap();
    std::fs::write(&saved, format!("{}\n", head.to_hex())).unwrap();
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let refdb = repo.refdb();
    let sweep = || async {
        takewhale_versioning::sweep_quarantine(&odb, Some(&refdb), &repo.root, true)
            .await
            .unwrap()
    };

    // No live ref of that name.
    assert_eq!(sweep().await.removed, 0);
    assert!(saved.exists());

    // A live ref of that name at ANOTHER value: the saved one is the only
    // record of `head`, keep it.
    refdb
        .write(&Ref::new_direct(
            "refs/heads/feature".to_string(),
            Oid::hash(b"somewhere else"),
        ))
        .await
        .unwrap();
    assert_eq!(sweep().await.removed, 0);
    assert!(
        saved.exists(),
        "a different value must not delete the record"
    );

    // Same value, and that commit reads: the saved copy is redundant.
    refdb
        .write(&Ref::new_direct("refs/heads/feature".to_string(), head))
        .await
        .unwrap();
    assert_eq!(sweep().await.removed, 1);
    assert!(!saved.exists());

    // Same value but the commit does not read: keep.
    let ghost = Oid::hash(b"ghost commit");
    std::fs::write(&saved, format!("{}\n", ghost.to_hex())).unwrap();
    refdb
        .write(&Ref::new_direct("refs/heads/feature".to_string(), ghost))
        .await
        .unwrap();
    assert_eq!(sweep().await.removed, 0);
    assert!(saved.exists());
}

/// The report is older than the repair: an object that reads fine now must
/// not be quarantined (IMPORTANT 3).
#[tokio::test]
async fn test_fsck_repair_skips_an_object_that_is_healthy_now() {
    let repo = Layout::new().await;
    let blob = repo.commit_photo(&photo_bytes()).await;
    let mut report = takewhale_versioning::FsckReport::new();
    report.add_issue(
        takewhale_versioning::FsckIssue::new(
            IssueSeverity::Error,
            IssueCategory::ChecksumMismatch,
            "stale".to_string(),
        )
        .with_oid(blob)
        .repairable(),
    );
    let before = snapshot(&repo.root);

    let checker = repo.checker();
    let done = repo.repair(&checker).repair(&report, false).await.unwrap();

    assert!(done.restored.is_empty() && done.quarantined.is_empty());
    assert!(done.unrestorable_files.is_empty());
    assert_eq!(before, snapshot(&repo.root), "a healthy object was touched");
}

/// The second of two pieces cannot be moved: the outcome says so; the object
/// is neither "restored" nor "quarantined", and no byte is lost (IMPORTANT 4).
#[tokio::test]
async fn test_fsck_repair_reports_a_partly_failed_quarantine() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let data = photo_bytes();
    let chunk = Oid::hash(&data);
    odb.write_full_chunk(&chunk, &data).await.unwrap();
    let payload_key = format!("chunk-deltas/{}", chunk.to_hex());
    // Well-formed but wrong content: an integrity failure, not a decode error.
    odb.write_full_chunk(&chunk, b"not the real chunk")
        .await
        .unwrap();
    repo.storage
        .put(&payload_key, b"stray delta payload")
        .await
        .unwrap();

    let mut report = takewhale_versioning::FsckReport::new();
    report.add_issue(
        takewhale_versioning::FsckIssue::new(
            IssueSeverity::Error,
            IssueCategory::ChecksumMismatch,
            "damaged".to_string(),
        )
        .with_oid(chunk)
        .repairable(),
    );
    let probe = Probe::new(repo.storage.clone());
    *probe.fail_delete_nth.lock().unwrap() = Some(2);
    let checker = repo.probe_checker(&probe);

    let done = repo
        .probe_repair(&probe, &checker)
        .repair(&report, false)
        .await
        .unwrap();

    assert_eq!(done.errors.len(), 1, "{:?}", done.errors);
    assert!(done.errors[0].contains(&chunk.to_hex()));
    assert!(done.restored.is_empty() && done.quarantined.is_empty());
    // Nothing was lost: piece 1 is in quarantine, piece 2 is still in the store
    // and also copied to quarantine before the failed delete.
    let full_key = format!("chunks/{}", chunk.to_hex());
    assert!(repo.storage.exists(&full_key).await.unwrap());
    let kept = snapshot(&repo.root.join(".takewhale/quarantine"));
    assert_eq!(kept.len(), 2, "{kept:?}");

    // The failure gone, the next run finishes the job.
    *probe.fail_delete_nth.lock().unwrap() = None;
    let done = repo
        .probe_repair(&probe, &checker)
        .repair(&report, false)
        .await
        .unwrap();
    assert!(done.errors.is_empty(), "{:?}", done.errors);
    assert!(!repo.storage.exists(&full_key).await.unwrap());
}

/// A file reachable only through an annotated tag is still named.
#[tokio::test]
async fn test_paths_referencing_follows_annotated_tags() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 100);
    let blob = odb.write(ObjectType::Blob, &photo_bytes()).await.unwrap();
    let commit = repo
        .commit_entries(&odb, &[("only-in-tag.bin", blob)])
        .await;
    repo.refdb().delete("refs/heads/main").await.unwrap();
    let tagger = Signature::now("T".to_string(), "t@example.com".to_string());
    let tag = takewhale_versioning::Tag::new(
        commit,
        ObjectType::Commit,
        "v1".to_string(),
        tagger,
        "release".to_string(),
    );
    let tag_oid = tag.write(&odb).await.unwrap();
    repo.refdb()
        .write(&Ref::new_direct("refs/tags/v1".to_string(), tag_oid))
        .await
        .unwrap();

    let checker = repo.checker();
    let found = repo
        .repair(&checker)
        .paths_referencing(&[blob])
        .await
        .unwrap();

    let files = found.get(&blob).expect("named through the tag");
    assert_eq!(files[0].path, "only-in-tag.bin");
}

/// `paths_referencing` must not decode a commit as a Tag (postcard accepts a
/// prefix): a file reachable through a lightweight tag is still found (F3).
#[tokio::test]
async fn test_paths_referencing_through_a_lightweight_tag() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 100);
    let blob = odb.write(ObjectType::Blob, &photo_bytes()).await.unwrap();
    let commit = repo.commit_entries(&odb, &[("tagged.bin", blob)]).await;
    repo.refdb().delete("refs/heads/main").await.unwrap();
    repo.refdb()
        .write(&Ref::new_direct("refs/tags/lw".to_string(), commit))
        .await
        .unwrap();
    let checker = repo.checker();
    let found = repo
        .repair(&checker)
        .paths_referencing(&[blob])
        .await
        .unwrap();
    assert_eq!(found.get(&blob).expect("found")[0].path, "tagged.bin");
}

/// A transient read error is not damage: the object stays where it is and
/// repair says it could not re-check it (F5).
#[tokio::test]
async fn test_fsck_repair_leaves_an_object_it_cannot_re_read() {
    let repo = Layout::new().await;
    let blob = repo.commit_photo(&photo_bytes()).await;
    let mut report = takewhale_versioning::FsckReport::new();
    report.add_issue(
        takewhale_versioning::FsckIssue::new(
            IssueSeverity::Error,
            IssueCategory::ChecksumMismatch,
            "listed as damaged".to_string(),
        )
        .with_oid(blob)
        .repairable(),
    );
    let probe = Probe::new(repo.storage.clone());
    *probe.fail_get.lock().unwrap() = Some(blob.to_hex());
    let checker = repo.probe_checker(&probe);

    let done = repo
        .probe_repair(&probe, &checker)
        .repair(&report, false)
        .await
        .unwrap();

    assert!(done.quarantined.is_empty() && done.restored.is_empty());
    assert!(repo.storage.exists(&blob.to_hex()).await.unwrap());
    assert!(
        snapshot(&repo.root.join(".takewhale/quarantine")).is_empty(),
        "a good object must not be moved because a read failed"
    );
    assert!(
        done.errors.iter().any(|e| e.contains("re-check")),
        "{:?}",
        done.errors
    );
}

/// The saved copy restore reads is the one THIS run wrote (`~n` on repeat),
/// never an older one (F6).
#[tokio::test]
async fn test_fsck_repair_reports_the_saved_ref_path_it_wrote() {
    let repo = Layout::new().await;
    let first = Oid::hash(b"first lost commit");
    let second = Oid::hash(b"second lost commit");
    let checker = repo.checker();
    let mut paths = Vec::new();
    for oid in [first, second] {
        repo.refdb()
            .write(&Ref::new_direct("refs/heads/x".to_string(), oid))
            .await
            .unwrap();
        let report = checker.check(FsckOptions::default()).await.unwrap();
        let done = repo.repair(&checker).repair(&report, false).await.unwrap();
        let (name, path) = done
            .saved_refs
            .first()
            .expect("saved path reported")
            .clone();
        assert_eq!(name, "refs/heads/x");
        paths.push(path);
    }
    assert_ne!(paths[0], paths[1]);
    assert_eq!(
        std::fs::read_to_string(&paths[0]).unwrap().trim(),
        first.to_hex()
    );
    assert_eq!(
        std::fs::read_to_string(&paths[1]).unwrap().trim(),
        second.to_hex()
    );
}

/// HEAD is "unborn" (healthy) only in a repository with no refs AND an empty
/// object store (F7).
#[tokio::test]
async fn test_fsck_head_is_reported_when_history_exists_but_every_ref_is_gone() {
    let repo = Layout::new().await;
    repo.commit_photo(&photo_bytes()).await;
    repo.refdb().delete("refs/heads/main").await.unwrap();
    repo.refdb()
        .write(&Ref::new_symbolic(
            "HEAD".to_string(),
            "refs/heads/main".to_string(),
        ))
        .await
        .unwrap();
    let report = repo.checker().check(FsckOptions::default()).await.unwrap();
    let head = report
        .issues
        .iter()
        .find(|i| i.ref_name.as_deref() == Some("HEAD"))
        .expect("history exists, so a HEAD without a branch is reported");
    assert!(!head.repairable);
    assert_eq!(head.severity, IssueSeverity::Error, "{head:?}");
    assert!(head.message.contains("saved versions"), "{}", head.message);
}

/// Reading a packed-only object takes the plain not-found path: no extra
/// existence probe on the loose key (one HEAD per read on a cloud store).
#[tokio::test]
async fn test_odb_read_of_a_packed_object_makes_no_extra_loose_probe() {
    let repo = Layout::new().await;
    let blob = repo.commit_photo(&photo_bytes()).await;
    let writer = ObjectDatabase::with_smart_compression(repo.storage.clone(), 100);
    writer.repack(10_000, true).await.unwrap();
    assert!(!repo.storage.exists(&blob.to_hex()).await.unwrap());

    let probe = Probe::new(repo.storage.clone());
    let odb = ObjectDatabase::with_smart_compression(probe.clone(), 100);
    assert_eq!(odb.read(&blob).await.unwrap(), photo_bytes());
    let probes = *probe
        .exists_calls
        .lock()
        .unwrap()
        .get(&blob.to_hex())
        .unwrap_or(&0);
    assert_eq!(probes, 0, "extra exists() on the loose key");
}

/// A loose file that cannot be read but has a good pack copy still reads
/// (the damaged loose file is for fsck to report).
#[tokio::test]
async fn test_odb_read_falls_back_to_the_pack_when_the_loose_file_is_unreadable() {
    let repo = Layout::new().await;
    let blob = repo.commit_photo(&photo_bytes()).await;
    let writer = ObjectDatabase::with_smart_compression(repo.storage.clone(), 100);
    writer.repack(10_000, false).await.unwrap();
    assert!(repo.storage.exists(&blob.to_hex()).await.unwrap());

    let probe = Probe::new(repo.storage.clone());
    *probe.fail_get.lock().unwrap() = Some(blob.to_hex());
    let odb = ObjectDatabase::with_smart_compression(probe.clone(), 100);
    assert_eq!(odb.read(&blob).await.unwrap(), photo_bytes());
}

/// A fresh repository with staged work but no commit yet is healthy.
#[tokio::test]
async fn test_fsck_unborn_head_with_only_loose_blobs_is_healthy() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 100);
    odb.write(ObjectType::Blob, &photo_bytes()).await.unwrap();
    repo.refdb()
        .write(&Ref::new_symbolic(
            "HEAD".to_string(),
            "refs/heads/main".to_string(),
        ))
        .await
        .unwrap();
    let report = repo.checker().check(FsckOptions::default()).await.unwrap();
    assert!(
        !report
            .issues
            .iter()
            .any(|i| i.category == IssueCategory::BrokenReference),
        "{:?}",
        report.issues
    );
}

/// No branch exists and the only saved data cannot be read: it might be the
/// commit, so the HEAD check must not call the repository clean. (The object
/// pass is off so only the HEAD logic can raise this.)
#[tokio::test]
async fn test_fsck_unborn_head_with_unreadable_data_is_an_error() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 100);
    let blob = odb.write(ObjectType::Blob, &photo_bytes()).await.unwrap();
    repo.storage.put(&blob.to_hex(), b"corrupt").await.unwrap();
    repo.refdb()
        .write(&Ref::new_symbolic(
            "HEAD".to_string(),
            "refs/heads/main".to_string(),
        ))
        .await
        .unwrap();

    let report = repo
        .checker()
        .check(FsckOptions {
            check_objects: false,
            ..FsckOptions::default()
        })
        .await
        .unwrap();

    let head = report
        .issues
        .iter()
        .find(|i| i.ref_name.as_deref() == Some("HEAD"))
        .expect("unreadable data must not read as a clean fresh repository");
    assert_eq!(head.severity, IssueSeverity::Error);
    assert!(!head.repairable);
    assert!(
        head.message.contains("could not be read"),
        "{}",
        head.message
    );
}

/// #10: `max_objects` bounds the blob-delta reads too, in key order. The cheap
/// "payload without .meta" check stays unlimited.
#[tokio::test]
async fn test_fsck_max_objects_bounds_blob_deltas() {
    let (_temp_dir, storage, _odb) = setup_test_repo().await;
    let mut oids: Vec<Oid> = (0..8u8).map(|i| Oid::hash(&[i])).collect();
    oids.sort_by_key(|o| o.to_hex());
    for oid in &oids {
        let key = format!("deltas/{}", oid.to_hex());
        storage.put(&key, b"junk").await.unwrap();
        storage.put(&format!("{key}.meta"), b"junk").await.unwrap();
    }
    let orphan = Oid::hash(b"no meta");
    storage
        .put(&format!("deltas/{}", orphan.to_hex()), b"junk")
        .await
        .unwrap();

    let report = FsckChecker::new(storage)
        .check(FsckOptions {
            max_objects: 3,
            check_connectivity: false,
            check_refs: false,
            check_dangling: false,
            ..FsckOptions::default()
        })
        .await
        .unwrap();

    assert_eq!(report.objects_checked, 3);
    let failed: Vec<Oid> = report
        .issues
        .iter()
        .filter(|i| i.category == IssueCategory::ChecksumMismatch)
        .filter_map(|i| i.oid)
        .collect();
    assert_eq!(failed, oids[..3]);
    assert!(
        report.issues.iter().any(|i| i.oid == Some(orphan)),
        "payload without .meta must still be reported"
    );
}

/// #10: a limited run always reads the same objects, bare and delta alike, and
/// says that it did not read them all.
#[tokio::test]
async fn test_fsck_max_objects_reads_the_same_objects_each_time() {
    let (_temp_dir, storage, _odb) = setup_test_repo().await;
    let mut oids: Vec<Oid> = (0..24u8).map(|i| Oid::hash(&[i])).collect();
    let bare: Vec<Oid> = oids.iter().copied().step_by(2).collect();
    for oid in &oids {
        if bare.contains(oid) {
            storage.put(&oid.to_hex(), b"junk").await.unwrap();
        } else {
            let key = format!("deltas/{}", oid.to_hex());
            storage.put(&key, b"junk").await.unwrap();
            storage.put(&format!("{key}.meta"), b"junk").await.unwrap();
        }
    }
    oids.sort();
    // The bare ones among the first three, then deltas in order fill the budget.
    let mut expected: Vec<Oid> = oids[..3]
        .iter()
        .copied()
        .filter(|o| bare.contains(o))
        .collect();
    let left = 3 - expected.len();
    expected.extend(oids.iter().filter(|o| !bare.contains(o)).take(left));
    expected.sort();

    let report = FsckChecker::new(storage)
        .check(FsckOptions {
            max_objects: 3,
            check_connectivity: false,
            check_refs: false,
            check_dangling: false,
            ..FsckOptions::default()
        })
        .await
        .unwrap();

    let mut failed: Vec<Oid> = report
        .issues
        .iter()
        .filter(|i| i.severity == IssueSeverity::Error)
        .filter_map(|i| i.oid)
        .collect();
    failed.sort();
    failed.dedup();
    assert_eq!(failed, expected);
}

/// #257: a difference on a damaged base, listed before its base. Only the base
/// leaves the store, and the difference reads again once the base is back.
#[tokio::test]
async fn test_fsck_repair_keeps_a_healthy_difference_on_a_damaged_base() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let base = photo_bytes();
    let above = [base.as_slice(), b"unpushed".as_slice()].concat();
    let (base_id, id) = (Oid::hash(&base), Oid::hash(&above));
    odb.write_full_chunk(&base_id, &base).await.unwrap();
    let delta = takewhale_compression::Compressor::compress(
        &takewhale_compression::ZlibCompressor::default_level(),
        &takewhale_versioning::DeltaEncoder::encode(&base, &above).to_bytes(),
    )
    .unwrap();
    odb.write_chunk_delta(&id, &base_id, &delta).await.unwrap();
    let payload_key = format!("chunk-deltas/{}", id.to_hex());
    let stored = repo.storage.get(&payload_key).await.unwrap();
    odb.write_full_chunk(&base_id, b"not the base")
        .await
        .unwrap();

    let mut report = takewhale_versioning::FsckReport::new();
    for oid in [id, base_id] {
        report.add_issue(
            takewhale_versioning::FsckIssue::new(
                IssueSeverity::Error,
                IssueCategory::ChecksumMismatch,
                "damaged".to_string(),
            )
            .with_oid(oid)
            .repairable(),
        );
    }
    let probe = Probe::new(repo.storage.clone());
    let checker = repo.probe_checker(&probe);
    let done = repo
        .probe_repair(&probe, &checker)
        .repair(&report, false)
        .await
        .unwrap();

    assert!(done.errors.is_empty(), "{:?}", done.errors);
    assert_eq!(
        done.quarantined,
        [(Role::Piece, base_id)],
        "only the base's bytes are bad"
    );
    assert!(
        done.lost_oids().contains(&id),
        "a source is still looked for"
    );
    assert_eq!(repo.storage.get(&payload_key).await.unwrap(), stored);
    odb.write_full_chunk(&base_id, &base).await.unwrap();
    odb.clear_cache().await;
    assert_eq!(odb.get_chunk(&id).await.unwrap(), above);
}

/// #257: a piece fetched for a kept difference is written first. A write that
/// fails leaves the difference where it was.
#[tokio::test]
async fn test_fsck_accept_piece_keeps_the_difference_when_the_write_fails() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let bytes = photo_bytes();
    let id = Oid::hash(&bytes);
    let full_key = format!("chunks/{}", id.to_hex());
    odb.write_full_chunk(&id, &bytes).await.unwrap();
    let wire = repo.storage.get(&full_key).await.unwrap();
    repo.storage.delete(&full_key).await.unwrap();
    let meta_key = format!("chunk-deltas/{}.meta", id.to_hex());
    let payload_key = format!("chunk-deltas/{}", id.to_hex());
    let nothing = format!("base:{}", Oid::hash(b"nothing").to_hex());
    repo.storage
        .put(&meta_key, nothing.as_bytes())
        .await
        .unwrap();
    repo.storage.put(&payload_key, b"difference").await.unwrap();

    let probe = Probe::new(repo.storage.clone());
    let checker = repo.probe_checker(&probe);
    let repair = repo.probe_repair(&probe, &checker);
    *probe.fail_put.lock().unwrap() = Some(full_key.clone());
    assert!(repair.accept_piece(&id, &wire).await.is_err());
    assert!(repo.storage.exists(&meta_key).await.unwrap());
    assert!(repo.storage.exists(&payload_key).await.unwrap());

    *probe.fail_put.lock().unwrap() = None;
    assert!(repair.accept_piece(&id, &wire).await.unwrap());
    assert!(!repo.storage.exists(&meta_key).await.unwrap());
    let kept = repo.root.join(".takewhale/quarantine/chunk-delta");
    assert!(kept.join(id.to_hex()).exists());
}

/// #264: a piece rebuilt from a server's difference is checked against its
/// id: over a wrong base nothing is stored and nothing moves; over its base
/// it is stored in full and the kept difference moves to quarantine.
#[tokio::test]
async fn test_fsck_rebuilt_piece_is_checked_before_anything_moves() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let base = photo_bytes();
    let mut above = base.clone();
    above[base.len() / 2] ^= 0x5a;
    let id = Oid::hash(&above);
    // The difference as a server stores and sends it.
    let payload = takewhale_compression::Compressor::compress(
        &takewhale_compression::ZlibCompressor::default_level(),
        &takewhale_versioning::DeltaEncoder::encode(&base, &above).to_bytes(),
    )
    .unwrap();
    // Here: only a kept difference of `id`, over a base that is not here.
    let meta_key = format!("chunk-deltas/{}.meta", id.to_hex());
    let payload_key = format!("chunk-deltas/{}", id.to_hex());
    let nothing = format!("base:{}", Oid::hash(b"nothing").to_hex());
    repo.storage
        .put(&meta_key, nothing.as_bytes())
        .await
        .unwrap();
    repo.storage.put(&payload_key, b"difference").await.unwrap();
    let keys = || async {
        let mut all = repo.storage.list_objects("chunks/").await.unwrap();
        all.extend(repo.storage.list_objects("chunk-deltas/").await.unwrap());
        all.sort();
        all
    };
    let before = keys().await;

    let mut wrong = base.clone();
    wrong[0] ^= 1;
    let e = odb
        .rebuild_chunk(&id, wrong.clone(), payload.clone())
        .await
        .unwrap_err();
    assert!(takewhale_versioning::is_damaged_data(&e), "{e:#}");
    let probe = Probe::new(repo.storage.clone());
    let checker = repo.probe_checker(&probe);
    let repair = repo.probe_repair(&probe, &checker);
    assert!(!repair.accept_rebuilt_piece(&id, wrong).await.unwrap());
    assert_eq!(keys().await, before, "nothing stored, nothing moved");

    let rebuilt = odb.rebuild_chunk(&id, base, payload).await.unwrap();
    assert!(rebuilt == above);
    assert!(repair.accept_rebuilt_piece(&id, rebuilt).await.unwrap());
    assert!(!repo.storage.exists(&meta_key).await.unwrap());
    odb.clear_cache().await;
    assert!(odb.get_chunk(&id).await.unwrap() == above);
    let kept = repo.root.join(".takewhale/quarantine/chunk-delta");
    assert!(kept.join(id.to_hex()).exists());

    // A full piece as a server sends it decodes to its bytes, checked.
    let wire = repo.storage.get(&format!("chunks/{}", id.to_hex())).await;
    let wire = wire.unwrap();
    assert!(odb.decode_wire_chunk(&id, wire.clone()).await.unwrap() == above);
    let other = Oid::hash(b"other");
    let e = odb.decode_wire_chunk(&other, wire).await.unwrap_err();
    assert!(takewhale_versioning::is_damaged_data(&e), "{e:#}");
}

/// Store `above` as a difference on the full chunk `base`.
async fn difference_on(odb: &ObjectDatabase, base: &[u8], above: &[u8]) {
    odb.write_full_chunk(&Oid::hash(base), base).await.unwrap();
    let delta = takewhale_compression::Compressor::compress(
        &takewhale_compression::ZlibCompressor::default_level(),
        &takewhale_versioning::DeltaEncoder::encode(base, above).to_bytes(),
    )
    .unwrap();
    odb.write_chunk_delta(&Oid::hash(above), &Oid::hash(base), &delta)
        .await
        .unwrap();
}

fn damaged_report(oids: &[Oid]) -> takewhale_versioning::FsckReport {
    let mut report = takewhale_versioning::FsckReport::new();
    for oid in oids {
        report.add_issue(
            takewhale_versioning::FsckIssue::new(
                IssueSeverity::Error,
                IssueCategory::ChecksumMismatch,
                "damaged".to_string(),
            )
            .with_oid(*oid)
            .repairable(),
        );
    }
    report
}

/// #257: a difference on a damaged base is repaired from a good copy that is
/// already here: the file in the working folder, or a packed full copy.
#[tokio::test]
async fn test_fsck_repair_uses_the_working_file_for_a_difference_on_a_damaged_base() {
    good_copy_of_a_difference_on_a_damaged_base(false).await;
}

#[tokio::test]
async fn test_fsck_repair_uses_a_packed_copy_for_a_difference_on_a_damaged_base() {
    good_copy_of_a_difference_on_a_damaged_base(true).await;
}

async fn good_copy_of_a_difference_on_a_damaged_base(packed: bool) {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_optimizations(
        repo.storage.clone(),
        100,
        Some(takewhale_versioning::ChunkStrategy::Fixed { size: 1 << 20 }),
        false,
        0,
    );
    // Two pieces; the first is the one stored as a difference.
    let data: Vec<u8> = (0..2u32 << 20)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8 ^ (i >> 20) as u8)
        .collect();
    let above = data[..1 << 20].to_vec();
    let base = above[..4000].to_vec();
    let (base_id, id) = (Oid::hash(&base), Oid::hash(&above));
    let blob = odb
        .write_chunked(ObjectType::Blob, &data, "photo.bin")
        .await
        .unwrap();
    repo.commit_entries(&odb, &[("photo.bin", blob)]).await;
    let key = format!("chunks/{}", id.to_hex());
    let stored = repo.storage.get(&key).await.unwrap();
    repo.storage
        .delete(&format!("chunks/{}", id.to_hex()))
        .await
        .unwrap();
    difference_on(&odb, &base, &above).await;
    odb.write_full_chunk(&base_id, b"not the base")
        .await
        .unwrap();
    if packed {
        let mut pack = takewhale_versioning::PackWriter::new();
        pack.add_object(id, ObjectType::Blob, &stored);
        repo.storage
            .put("packs/test.pack", &pack.finalize())
            .await
            .unwrap();
    } else {
        std::fs::write(repo.root.join("photo.bin"), &data).unwrap();
    }

    let done = repo
        .repair(&repo.checker())
        .repair(&damaged_report(&[id]), false)
        .await
        .unwrap();

    assert!(done.errors.is_empty(), "{:?}", done.errors);
    assert_eq!(done.restored, [(Role::Piece, id)], "packed: {packed}");
    // The damaged base itself is still looked for.
    assert!(!done.lost_oids().contains(&id), "packed: {packed}");
    let fresh = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    assert_eq!(fresh.get_chunk(&id).await.unwrap(), above);
}

/// #257: a piece kept in place reads again once a later issue repairs what it
/// rests on; it is then not lost.
#[tokio::test]
async fn test_fsck_repair_does_not_report_a_healed_piece_as_lost() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let base = photo_bytes();
    let above = [base.as_slice(), b"unpushed".as_slice()].concat();
    let (base_id, id) = (Oid::hash(&base), Oid::hash(&above));
    difference_on(&odb, &base, &above).await;
    // The base has a good full copy under a difference that names nothing.
    let hex = base_id.to_hex();
    let nothing = format!("base:{}", Oid::hash(b"nothing").to_hex());
    repo.storage
        .put(&format!("chunk-deltas/{hex}.meta"), nothing.as_bytes())
        .await
        .unwrap();
    repo.storage
        .put(&format!("chunk-deltas/{hex}"), b"junk")
        .await
        .unwrap();

    let done = repo
        .repair(&repo.checker())
        .repair(&damaged_report(&[id, base_id]), false)
        .await
        .unwrap();

    assert!(done.errors.is_empty(), "{:?}", done.errors);
    assert!(done.kept.is_empty(), "{:?}", done.kept);
    assert!(done.lost_oids().is_empty(), "{:?}", done.lost_oids());
    assert!(
        done.restored.contains(&(Role::Piece, id)),
        "{:?}",
        done.restored
    );
}

/// One chunked file whose first piece is a difference on a base of its own.
/// Returns the piece, the base and the file's bytes.
async fn piece_on_a_base(repo: &Layout, odb: &ObjectDatabase) -> (Oid, Oid, Vec<u8>) {
    let data: Vec<u8> = (0..2u32 << 20)
        .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8 ^ (i >> 20) as u8)
        .collect();
    let above = data[..1 << 20].to_vec();
    let base = above[..4000].to_vec();
    let (base_id, id) = (Oid::hash(&base), Oid::hash(&above));
    let blob = odb
        .write_chunked(ObjectType::Blob, &data, "photo.bin")
        .await
        .unwrap();
    repo.commit_entries(odb, &[("photo.bin", blob)]).await;
    repo.storage
        .delete(&format!("chunks/{}", id.to_hex()))
        .await
        .unwrap();
    difference_on(odb, &base, &above).await;
    (id, base_id, data)
}

fn chunked_odb(repo: &Layout) -> ObjectDatabase {
    ObjectDatabase::with_optimizations(
        repo.storage.clone(),
        100,
        Some(takewhale_versioning::ChunkStrategy::Fixed { size: 1 << 20 }),
        false,
        0,
    )
}

/// #257: the good piece is written before the difference moves, so a failed
/// write leaves the store as it was.
#[tokio::test]
async fn test_fsck_repair_keeps_the_difference_when_the_good_piece_cannot_be_written() {
    let repo = Layout::new().await;
    let odb = chunked_odb(&repo);
    let (id, base_id, data) = piece_on_a_base(&repo, &odb).await;
    odb.write_full_chunk(&base_id, b"not the base")
        .await
        .unwrap();
    std::fs::write(repo.root.join("photo.bin"), &data).unwrap();
    let hex = id.to_hex();
    // A damaged full copy lies under the difference.
    let full = format!("chunks/{hex}");
    repo.storage.put(&full, b"damaged").await.unwrap();

    let probe = Probe::new(repo.storage.clone());
    let checker = repo.probe_checker(&probe);
    let repair = repo.probe_repair(&probe, &checker);
    *probe.fail_put.lock().unwrap() = Some(full.clone());
    let done = repair.repair(&damaged_report(&[id]), false).await.unwrap();

    assert_eq!(done.kept, [(Role::Piece, id)], "{:?}", done.errors);
    assert_eq!(repo.storage.get(&full).await.unwrap(), b"damaged");
    for key in [
        format!("chunk-deltas/{hex}"),
        format!("chunk-deltas/{hex}.meta"),
    ] {
        assert!(repo.storage.exists(&key).await.unwrap(), "{key}");
    }

    // The write works: the piece reads, and what it overwrote is kept.
    *probe.fail_put.lock().unwrap() = None;
    let done = repair.repair(&damaged_report(&[id]), false).await.unwrap();
    assert_eq!(done.restored, [(Role::Piece, id)], "{:?}", done.errors);
    let kept = repo.root.join(".takewhale/quarantine/chunk").join(&hex);
    assert_eq!(std::fs::read(kept).unwrap(), b"damaged");
    let fresh = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    assert_eq!(fresh.get_chunk(&id).await.unwrap(), &data[..1 << 20]);
}

/// #257: a base damaged only in a pack cannot be re-checked. A good copy still
/// repairs the piece; without one it stays and the server is asked.
#[tokio::test]
async fn test_fsck_repair_looks_for_a_good_copy_when_a_packed_base_is_damaged() {
    let repo = Layout::new().await;
    let odb = chunked_odb(&repo);
    let (id, base_id, data) = piece_on_a_base(&repo, &odb).await;
    let mut pack = takewhale_versioning::PackWriter::new();
    pack.add_object(base_id, ObjectType::Blob, b"not the base");
    repo.storage
        .put("packs/test.pack", &pack.finalize())
        .await
        .unwrap();
    repo.storage
        .delete(&format!("chunks/{}", base_id.to_hex()))
        .await
        .unwrap();
    let meta = format!("chunk-deltas/{}.meta", id.to_hex());

    let done = repo
        .repair(&repo.checker())
        .repair(&damaged_report(&[id]), false)
        .await
        .unwrap();
    assert_eq!(done.kept, [(Role::Piece, id)], "{:?}", done.errors);
    assert!(repo.storage.exists(&meta).await.unwrap());

    std::fs::write(repo.root.join("photo.bin"), &data).unwrap();
    let done = repo
        .repair(&repo.checker())
        .repair(&damaged_report(&[id]), false)
        .await
        .unwrap();
    assert_eq!(done.restored, [(Role::Piece, id)], "{:?}", done.errors);
    let fresh = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    assert_eq!(fresh.get_chunk(&id).await.unwrap(), &data[..1 << 20]);
}

/// #257: the same for a whole file stored as a difference: its own bytes are
/// fine, so it stays until a good copy is written.
#[tokio::test]
async fn test_fsck_repair_keeps_a_healthy_file_difference_on_a_damaged_base() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let base = "a line of text that repeats and packs well\n"
        .repeat(400)
        .into_bytes();
    let above = [base.as_slice(), b"unpushed".as_slice()].concat();
    let base_id = odb.write(ObjectType::Blob, &base).await.unwrap();
    let id = odb
        .write_delta_against_base(ObjectType::Blob, &above, "a.txt", base_id)
        .await
        .unwrap()
        .expect("stored as a difference");
    repo.commit_entries(&odb, &[("a.txt", id)]).await;
    let keys = [
        format!("deltas/{}", id.to_hex()),
        format!("deltas/{}.meta", id.to_hex()),
    ];
    repo.storage
        .put(&base_id.to_hex(), b"not the base")
        .await
        .unwrap();

    let done = repo
        .repair(&repo.checker())
        .repair(&damaged_report(&[id]), false)
        .await
        .unwrap();
    assert_eq!(done.kept, [(Role::Object, id)], "{:?}", done.errors);
    for key in &keys {
        assert!(repo.storage.exists(key).await.unwrap(), "{key}");
    }
}

/// A text stored as `deltas/<id>` in one file and as the first piece of
/// another, so both live under one id. Returns the id and both files' bytes.
async fn shared_id(repo: &Layout, odb: &ObjectDatabase) -> (Oid, Vec<u8>, Vec<u8>) {
    // Text that compresses some, so a difference beats the whole file.
    let mut x = 7u64;
    let text: Vec<u8> = (0..1 << 20)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            b"abcdefghijklmnop"[(x >> 60) as usize]
        })
        .collect();
    let base = text[..text.len() - 100].to_vec();
    let small = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let base_id = small.write(ObjectType::Blob, &base).await.unwrap();
    let id = small
        .write_delta_against_base(ObjectType::Blob, &text, "a.txt", base_id)
        .await
        .unwrap()
        .expect("stored as a difference");
    x = 3;
    let mut long = text.clone();
    long.extend((0..1 << 20).map(|_| {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        (x >> 24) as u8
    }));
    let other = odb
        .write_chunked(ObjectType::Blob, &long, "b.bin")
        .await
        .unwrap();
    repo.commit_entries(odb, &[("a.txt", id), ("b.bin", other)])
        .await;
    assert!(
        repo.storage
            .exists(&format!("chunks/{}", id.to_hex()))
            .await
            .unwrap()
    );
    (id, text, long)
}

/// #257: a damaged piece is repaired without touching a whole file's
/// difference of the same id, with a good copy at once or only later.
#[tokio::test]
async fn test_fsck_repair_leaves_a_file_difference_of_the_same_id_alone() {
    for copy_at_once in [true, false] {
        let repo = Layout::new().await;
        let odb = chunked_odb(&repo);
        let (id, text, long) = shared_id(&repo, &odb).await;
        let delta = repo.storage.get(&format!("deltas/{}", id.to_hex())).await;
        let delta = delta.unwrap();
        repo.storage
            .put(&format!("chunks/{}", id.to_hex()), b"damaged")
            .await
            .unwrap();
        std::fs::write(repo.root.join("a.txt"), &text).unwrap();
        let untouched = async || {
            let now = repo.storage.get(&format!("deltas/{}", id.to_hex())).await;
            assert_eq!(now.unwrap(), delta, "{copy_at_once}");
            let quarantine = repo.root.join(".takewhale/quarantine");
            assert!(!quarantine.join("blob-delta").exists(), "{copy_at_once}");
        };
        if copy_at_once {
            std::fs::write(repo.root.join("b.bin"), &long).unwrap();
        }

        let done = repo
            .repair(&repo.checker())
            .repair(&damaged_report(&[id]), false)
            .await
            .unwrap();
        untouched().await;
        if !copy_at_once {
            assert!(done.restored.is_empty(), "{:?}", done.restored);
            std::fs::write(repo.root.join("b.bin"), &long).unwrap();
            let checker = repo.checker();
            let report = checker.check(FsckOptions::default()).await.unwrap();
            let done = repo.repair(&checker).repair(&report, false).await.unwrap();
            assert_eq!(done.restored, [(Role::Piece, id)], "{:?}", report.issues);
            untouched().await;
        }
        let fresh = chunked_odb(&repo);
        assert_eq!(fresh.get_chunk(&id).await.unwrap(), text);
        assert_eq!(fresh.read(&id).await.unwrap(), text);
    }
}

/// #257: a healthy piece says nothing about a quarantined file difference of
/// the same id: the sweep keeps it.
#[tokio::test]
async fn test_fsck_sweep_keeps_a_file_difference_when_only_the_piece_reads() {
    let repo = Layout::new().await;
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let bytes = photo_bytes();
    let id = Oid::hash(&bytes);
    odb.write_full_chunk(&id, &bytes).await.unwrap();
    let kept = repo.root.join(".takewhale/quarantine/blob-delta");
    std::fs::create_dir_all(&kept).unwrap();
    std::fs::write(kept.join(id.to_hex()), b"difference").unwrap();

    takewhale_versioning::sweep_quarantine(&odb, Some(&repo.refdb()), &repo.root, true)
        .await
        .unwrap();
    assert!(kept.join(id.to_hex()).exists());
}

/// #257: a bad loose copy lies over a good packed one, under a difference on
/// a damaged base. The bad copy moves aside and the packed one is read.
#[tokio::test]
async fn test_fsck_repair_moves_a_bad_loose_copy_off_a_good_packed_one() {
    let repo = Layout::new().await;
    let odb = chunked_odb(&repo);
    let (id, base_id, data) = piece_on_a_base(&repo, &odb).await;
    let hex = id.to_hex();
    let above = data[..1 << 20].to_vec();
    odb.write_full_chunk(&id, &above).await.unwrap();
    let full = format!("chunks/{hex}");
    let stored = repo.storage.get(&full).await.unwrap();
    let mut pack = takewhale_versioning::PackWriter::new();
    pack.add_object(id, ObjectType::Blob, &stored);
    repo.storage
        .put("packs/test.pack", &pack.finalize())
        .await
        .unwrap();
    repo.storage.put(&full, b"damaged").await.unwrap();
    odb.write_full_chunk(&base_id, b"not the base")
        .await
        .unwrap();

    let done = repo
        .repair(&repo.checker())
        .repair(&damaged_report(&[id]), false)
        .await
        .unwrap();

    assert_eq!(done.restored, [(Role::Piece, id)], "{:?}", done.errors);
    let kept = repo.root.join(".takewhale/quarantine/chunk").join(&hex);
    assert_eq!(std::fs::read(kept).unwrap(), b"damaged");
    let fresh = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    assert_eq!(fresh.get_chunk(&id).await.unwrap(), above);
}

/// #257: a second run finds the piece already in quarantine. With no copy, or
/// when the write fails, the file difference of the same id still stays.
#[tokio::test]
async fn test_fsck_second_repair_leaves_a_file_difference_of_the_same_id_alone() {
    // `fails_in`: the repair run whose write fails, 0 for none. `loose`: the
    // file is a plain loose object, not a difference.
    for (loose, fails_in) in [
        (false, 0),
        (false, 2),
        (false, 1),
        (true, 0),
        (true, 1),
        (true, 2),
    ] {
        let repo = Layout::new().await;
        let odb = chunked_odb(&repo);
        let (id, text, long) = shared_id(&repo, &odb).await;
        let delta_key = format!("deltas/{}", id.to_hex());
        let meta = format!("{delta_key}.meta");
        let key = if loose {
            repo.storage.delete(&meta).await.unwrap();
            repo.storage.delete(&delta_key).await.unwrap();
            // Written with the piece aside, or the write is skipped.
            let full = format!("chunks/{}", id.to_hex());
            let piece = repo.storage.get(&full).await.unwrap();
            repo.storage.delete(&full).await.unwrap();
            chunked_odb(&repo)
                .write(ObjectType::Blob, &text)
                .await
                .unwrap();
            repo.storage.put(&full, &piece).await.unwrap();
            id.to_hex()
        } else {
            delta_key
        };
        let stored = repo.storage.get(&key).await.unwrap();
        let case = format!("loose {loose}, fails in {fails_in}");
        let full = format!("chunks/{}", id.to_hex());
        repo.storage.put(&full, b"damaged").await.unwrap();
        std::fs::write(repo.root.join("a.txt"), &text).unwrap();
        let repair_all = async |probe: &Arc<Probe>| {
            let checker = repo.probe_checker(probe);
            let report = checker.check(FsckOptions::default()).await.unwrap();
            let repair = repo.probe_repair(probe, &checker);
            repair.repair(&report, false).await.unwrap()
        };
        let untouched = async || {
            let now = repo.storage.get(&key).await.expect(&case);
            assert_eq!(now, stored, "{case}");
            let file = chunked_odb(&repo).read(&id).await.expect(&case);
            assert_eq!(file, text, "{case}");
        };
        let probe = Probe::new(repo.storage.clone());

        for run in 1..=2 {
            if run == fails_in {
                std::fs::write(repo.root.join("b.bin"), &long).unwrap();
                *probe.fail_put.lock().unwrap() = Some(full.clone());
            }
            let done = repair_all(&probe).await;
            assert!(done.restored.is_empty(), "{case}: {:?}", done.restored);
            untouched().await;
        }

        *probe.fail_put.lock().unwrap() = None;
        std::fs::write(repo.root.join("b.bin"), &long).unwrap();
        let done = repair_all(&probe).await;
        assert_eq!(done.restored, [(Role::Piece, id)], "{:?}", done.errors);
        untouched().await;
        assert_eq!(chunked_odb(&repo).get_chunk(&id).await.unwrap(), text);
    }
}

/// #257: a fetched piece is stored where it is missing, also when a file's
/// difference has the same id.
#[tokio::test]
async fn test_fsck_accepts_a_piece_missing_beside_a_file_difference() {
    for (packed, loose) in [(false, false), (true, false), (false, true)] {
        let repo = Layout::new().await;
        let odb = chunked_odb(&repo);
        let (id, text, _) = shared_id(&repo, &odb).await;
        let full = format!("chunks/{}", id.to_hex());
        let wire = repo.storage.get(&full).await.unwrap();
        repo.storage.delete(&full).await.unwrap();
        if packed {
            let mut pack = takewhale_versioning::PackWriter::new();
            pack.add_object(id, ObjectType::Blob, &wire);
            repo.storage
                .put("packs/test.pack", &pack.finalize())
                .await
                .unwrap();
        }

        if loose {
            chunked_odb(&repo)
                .write(ObjectType::Blob, &text)
                .await
                .unwrap();
            for key in ["deltas/{}.meta", "deltas/{}"] {
                let key = key.replace("{}", &id.to_hex());
                repo.storage.delete(&key).await.unwrap();
            }
        }

        let repair = repo.repair(&repo.checker());
        assert!(repair.accept_piece(&id, &wire).await.unwrap(), "{packed}");
        assert_eq!(chunked_odb(&repo).get_chunk(&id).await.unwrap(), text);
        let file = if loose {
            id.to_hex()
        } else {
            format!("deltas/{}", id.to_hex())
        };
        assert!(
            repo.storage.exists(&file).await.unwrap(),
            "{packed} {loose}"
        );
    }
}

/// #257: a file difference whose base file does not read stays, though a piece
/// with the base's id reads.
#[tokio::test]
async fn test_fsck_repair_judges_a_file_base_as_a_file_not_as_a_piece() {
    let repo = Layout::new().await;
    let odb = chunked_odb(&repo);
    let (id, mut text, _) = shared_id(&repo, &odb).await;
    text.truncate(text.len() - 50);
    let above = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10)
        .write_delta_against_base(ObjectType::Blob, &text, "c.txt", id)
        .await
        .unwrap()
        .expect("stored as a difference");
    let key = format!("deltas/{}", above.to_hex());
    let delta = repo.storage.get(&key).await.unwrap();
    let under = format!("deltas/{}", id.to_hex());
    let mut bytes = repo.storage.get(&under).await.unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    repo.storage.put(&under, &bytes).await.unwrap();

    repo.repair(&repo.checker())
        .repair(&damaged_report(&[above]), false)
        .await
        .unwrap();
    assert_eq!(repo.storage.get(&key).await.unwrap(), delta);
}

/// #257: for a kept file difference no piece of its id is asked for.
#[tokio::test]
async fn test_fsck_asks_for_no_piece_of_a_kept_file_difference() {
    let repo = Layout::new().await;
    let odb = chunked_odb(&repo);
    let (id, mut text, _) = shared_id(&repo, &odb).await;
    text.truncate(text.len() - 50);
    let above = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10)
        .write_delta_against_base(ObjectType::Blob, &text, "c.txt", id)
        .await
        .unwrap()
        .expect("stored as a difference");
    let under = format!("deltas/{}", id.to_hex());
    let mut bytes = repo.storage.get(&under).await.unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xFF;
    repo.storage.put(&under, &bytes).await.unwrap();

    let repair = repo.repair(&repo.checker());
    let done = repair
        .repair(&damaged_report(&[above]), false)
        .await
        .unwrap();
    assert_eq!(done.kept, [(Role::Object, above)], "{:?}", done.errors);
    let wanted = repair.wanted_pieces(&(Role::Object, above)).await;
    assert!(!wanted.contains(&above), "{wanted:?}");
}

/// #263: a full copy under a difference that does not decode for a reason
/// that says nothing about its bytes (sealed, in a repository opened without
/// its key) is not called damaged, and repair leaves it where it is.
#[tokio::test]
async fn test_fsck_leaves_a_full_copy_under_a_difference_it_cannot_decode() {
    let repo = Layout::new().await;
    let odb = chunked_odb(&repo);
    let (id, _, _) = piece_on_a_base(&repo, &odb).await;
    let full = format!("chunks/{}", id.to_hex());
    let mut sealed = b"MGEN".to_vec();
    sealed.extend([7u8; 64]);
    repo.storage.put(&full, &sealed).await.unwrap();

    let report = repo.checker().check(FsckOptions::full()).await.unwrap();
    let about: Vec<_> = report.issues.iter().filter(|i| i.oid == Some(id)).collect();
    assert!(
        about.iter().all(|i| i.severity != IssueSeverity::Error),
        "{about:?}"
    );
    assert!(
        about
            .iter()
            .any(|i| i.message.contains("could not be checked")),
        "{about:?}"
    );

    let done = repo
        .repair(&repo.checker())
        .repair(&damaged_report(&[id]), false)
        .await
        .unwrap();
    assert!(done.restored.is_empty(), "{:?}", done.restored);
    assert!(done.quarantined.is_empty(), "{:?}", done.quarantined);
    assert!(
        done.errors
            .iter()
            .any(|e| e.contains("could not be checked")),
        "{:?}",
        done.errors
    );
    assert_eq!(repo.storage.get(&full).await.unwrap(), sealed);
}

/// #263: once a good copy serves, a file difference in doubt that cannot be
/// moved to quarantine is reported, and the repair goes on.
#[tokio::test]
async fn test_fsck_repair_reports_a_difference_in_doubt_it_cannot_move() {
    let repo = Layout::new().await;
    let base = "a line of text that repeats and packs well\n"
        .repeat(400)
        .into_bytes();
    let above = [base.as_slice(), b"unpushed".as_slice()].concat();
    // A good loose copy, kept aside while the difference is written.
    let scratch = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let id = scratch.write(ObjectType::Blob, &above).await.unwrap();
    let loose = repo.storage.get(&id.to_hex()).await.unwrap();
    repo.storage.delete(&id.to_hex()).await.unwrap();
    let odb = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    let base_id = odb.write(ObjectType::Blob, &base).await.unwrap();
    let delta_id = odb
        .write_delta_against_base(ObjectType::Blob, &above, "a.txt", base_id)
        .await
        .unwrap()
        .expect("stored as a difference");
    assert_eq!(delta_id, id);
    repo.commit_entries(&odb, &[("a.txt", id)]).await;
    repo.storage.put(&id.to_hex(), &loose).await.unwrap();
    // A damaged base leaves the difference in doubt.
    repo.storage
        .put(&base_id.to_hex(), b"not the base")
        .await
        .unwrap();

    // Delete #1 moves the `.meta`; #2, the payload, fails.
    let probe = Probe::new(repo.storage.clone());
    *probe.fail_delete_nth.lock().unwrap() = Some(2);
    let checker = repo.probe_checker(&probe);
    let done = repo
        .probe_repair(&probe, &checker)
        .repair(&damaged_report(&[id]), false)
        .await
        .unwrap();

    assert_eq!(done.errors.len(), 1, "{:?}", done.errors);
    assert!(
        done.errors[0].contains("could not be moved to quarantine (blob-delta)"),
        "{:?}",
        done.errors
    );
    let hex = id.to_hex();
    assert!(
        !repo
            .storage
            .exists(&format!("deltas/{hex}.meta"))
            .await
            .unwrap()
    );
    // The payload stays; without its `.meta` reads never use it.
    assert!(repo.storage.exists(&format!("deltas/{hex}")).await.unwrap());
    assert_eq!(done.restored, [(Role::Object, id)], "{:?}", done.kept);
    let fresh = ObjectDatabase::with_smart_compression(repo.storage.clone(), 10);
    assert_eq!(fresh.read(&id).await.unwrap(), above);
}
