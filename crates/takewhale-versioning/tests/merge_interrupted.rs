// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! D23: an apply that fails part way must have recorded, before it touched any
//! file, that a merge is under way and which paths it was about to change.

#![allow(clippy::unwrap_used)]

use std::path::Path;
use std::sync::Arc;
use takewhale_storage::mock::MockBackend;
use takewhale_versioning::{
    CheckoutManager, Commit, Conflict, ConflictSide, ConflictType, FileMode, Index, MergeResult,
    MergeStrategy, ObjectDatabase, ObjectType, Oid, Signature, Tree, TreeEntry,
    apply_merge_to_workdir,
};

async fn tree(odb: &Arc<ObjectDatabase>, files: &[(&str, &str)]) -> Tree {
    let mut tree = Tree::new();
    for (name, content) in files {
        let oid = odb
            .write(ObjectType::Blob, content.as_bytes())
            .await
            .unwrap();
        tree.add_entry(TreeEntry::new(name.to_string(), FileMode::Regular, oid));
    }
    tree
}

#[tokio::test]
async fn a_failed_apply_leaves_the_merge_abortable() {
    let odb = Arc::new(ObjectDatabase::new(Arc::new(MockBackend::new()), 100));
    let dir = tempfile::TempDir::new().unwrap();
    let workdir = dir.path();
    std::fs::create_dir_all(workdir.join(".takewhale")).unwrap();
    std::fs::write(workdir.join("gone.txt"), "old").unwrap();
    // A folder, with something in it, where the merge must write a file.
    std::fs::create_dir_all(workdir.join("blocked")).unwrap();
    std::fs::write(workdir.join("blocked/keep"), "x").unwrap();

    let ours = tree(&odb, &[("gone.txt", "old"), ("both.txt", "ours\n")]).await;
    let clean = tree(&odb, &[("blocked", "new")]).await;
    let theirs = tree(&odb, &[("both.txt", "theirs\n")]).await;
    let side = |t: &Tree| ConflictSide {
        oid: t.entries["both.txt"].oid,
        mode: 0o100644,
    };
    let result = MergeResult {
        tree_oid: None,
        conflicts: vec![Conflict {
            path: "both.txt".to_string(),
            conflict_type: ConflictType::ModifyModify,
            base: None,
            ours: Some(side(&ours)),
            theirs: Some(side(&theirs)),
        }],
        success: false,
        fast_forward: None,
        strategy: MergeStrategy::Recursive,
        clean_tree: Some(clean),
    };

    let mut index = Index::new();
    apply_merge_to_workdir(
        &result,
        &ours,
        &odb,
        workdir,
        &mut index,
        Oid::hash(b"theirs"),
        Oid::hash(b"orig"),
        "merge",
    )
    .await
    .expect_err("a file cannot replace a folder that is not empty");

    // MERGE_MODE marks an apply that did not finish.
    for name in ["MERGE_HEAD", "MERGE_MSG", "ORIG_HEAD", "MERGE_MODE"] {
        assert!(workdir.join(".takewhale").join(name).exists(), "no {name}");
    }
    let saved = Index::load(workdir).unwrap();
    assert!(saved.is_deleted(Path::new("gone.txt")));
    assert!(saved.get_entry(Path::new("blocked")).is_some());
    assert!(saved.unresolved_paths().contains(&"both.txt".into()));

    abort(&odb, workdir, &ours, &saved).await;
    for (name, content) in [
        ("gone.txt", "old"),
        ("both.txt", "ours\n"),
        ("blocked/keep", "x"),
    ] {
        assert_eq!(
            std::fs::read_to_string(workdir.join(name)).unwrap(),
            content
        );
    }
}

/// The way back `merge --abort` takes (`worktree_guard::drop_skipped_step`):
/// from ours with the saved index on top, to ours.
async fn abort(odb: &Arc<ObjectDatabase>, workdir: &Path, ours: &Tree, saved: &Index) {
    let mut left = ours.clone();
    for path in saved.deleted_paths() {
        left.remove_entry(&path.to_string_lossy());
    }
    for e in saved.entries() {
        let name = e.path.to_string_lossy().into_owned();
        left.add_entry(TreeEntry::new(name, FileMode::Regular, e.oid));
    }
    // Always rewritten: the bytes on disk are the merge's.
    for path in saved.unresolved_paths() {
        left.remove_entry(&path.to_string_lossy());
    }
    let sig = || Signature::now("t".to_string(), "t@example.com".to_string());
    let mut commits = Vec::new();
    for tree in [&left, ours] {
        let tree = tree.write(odb).await.unwrap();
        let commit = Commit::with_parents(tree, Vec::new(), sig(), sig(), "c".to_string());
        commits.push(commit.write(odb).await.unwrap());
    }
    CheckoutManager::new(odb, workdir)
        .checkout_diff(&commits[0], &commits[1])
        .await
        .unwrap();
}

/// The first change is a deletion that fails: the state must be there already.
#[tokio::test]
async fn the_state_is_written_before_the_first_deletion() {
    let odb = Arc::new(ObjectDatabase::new(Arc::new(MockBackend::new()), 100));
    let dir = tempfile::TempDir::new().unwrap();
    let workdir = dir.path();
    std::fs::create_dir_all(workdir.join(".takewhale")).unwrap();
    std::fs::create_dir_all(workdir.join("gone.txt")).unwrap();
    std::fs::write(workdir.join("gone.txt/keep"), "x").unwrap();
    let result = MergeResult {
        tree_oid: None,
        conflicts: Vec::new(),
        success: true,
        fast_forward: None,
        strategy: MergeStrategy::Recursive,
        clean_tree: Some(Tree::new()),
    };

    apply_merge_to_workdir(
        &result,
        &tree(&odb, &[("gone.txt", "old")]).await,
        &odb,
        workdir,
        &mut Index::new(),
        Oid::hash(b"theirs"),
        Oid::hash(b"orig"),
        "merge",
    )
    .await
    .expect_err("a folder cannot be removed as a file");

    assert!(workdir.join(".takewhale/MERGE_HEAD").exists());
    assert!(
        Index::load(workdir)
            .unwrap()
            .is_deleted(Path::new("gone.txt"))
    );
}

#[tokio::test]
async fn a_finished_apply_saves_the_index_and_drops_the_marker() {
    let odb = Arc::new(ObjectDatabase::new(Arc::new(MockBackend::new()), 100));
    let dir = tempfile::TempDir::new().unwrap();
    let workdir = dir.path();
    std::fs::create_dir_all(workdir.join(".takewhale")).unwrap();
    let result = MergeResult {
        tree_oid: None,
        conflicts: Vec::new(),
        success: true,
        fast_forward: None,
        strategy: MergeStrategy::Recursive,
        clean_tree: Some(tree(&odb, &[("new.txt", "theirs")]).await),
    };

    apply_merge_to_workdir(
        &result,
        &Tree::new(),
        &odb,
        workdir,
        &mut Index::new(),
        Oid::hash(b"theirs"),
        Oid::hash(b"orig"),
        "merge",
    )
    .await
    .unwrap();

    assert!(!workdir.join(".takewhale/MERGE_MODE").exists());
    let saved = Index::load(workdir).unwrap();
    assert_eq!(saved.get_entry(Path::new("new.txt")).unwrap().size, 6);
}
