// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! LCA (Lowest Common Ancestor) Algorithm Tests
//!
//! Tests for merge base detection covering:
//! - Simple linear history
//! - Divergent branches
//! - Multiple merge bases (criss-cross)
//! - Performance requirements (<50ms)

use std::sync::Arc;
use std::time::Instant;
use takewhale_storage::mock::MockBackend;
use takewhale_versioning::{Commit, LcaFinder, ObjectDatabase, Oid, Signature};

/// Helper to create test commits with specified parents
async fn create_test_commit(odb: &Arc<ObjectDatabase>, message: &str, parents: Vec<Oid>) -> Oid {
    let tree = Oid::hash(b"tree");
    let sig = Signature::now("Test Author".to_string(), "test@example.com".to_string());

    let commit = Commit::with_parents(tree, parents, sig.clone(), sig, message.to_string());

    commit.write(odb).await.unwrap()
}

/// Test simple linear history: A <- B <- C
/// LCA of B and C should be B
#[tokio::test]
async fn test_lca_linear_history() {
    let storage = Arc::new(MockBackend::new());
    let odb = Arc::new(ObjectDatabase::new(storage, 100));
    let lca_finder = LcaFinder::new(odb.clone());

    // Create linear history: A <- B <- C
    let commit_a = create_test_commit(&odb, "A", vec![]).await;
    let commit_b = create_test_commit(&odb, "B", vec![commit_a]).await;
    let commit_c = create_test_commit(&odb, "C", vec![commit_b]).await;

    // LCA of B and C should be B
    let bases = lca_finder
        .find_merge_base(&commit_b, &commit_c)
        .await
        .unwrap();

    assert_eq!(bases.len(), 1);
    assert_eq!(bases[0], commit_b);
}

/// Test divergent branches:
///     C
///    /
///   A
///    \
///     D
/// LCA of C and D should be A
#[tokio::test]
async fn test_lca_divergent_branches() {
    let storage = Arc::new(MockBackend::new());
    let odb = Arc::new(ObjectDatabase::new(storage, 100));
    let lca_finder = LcaFinder::new(odb.clone());

    // Create divergent history
    let commit_a = create_test_commit(&odb, "A", vec![]).await;
    let commit_c = create_test_commit(&odb, "C", vec![commit_a]).await;
    let commit_d = create_test_commit(&odb, "D", vec![commit_a]).await;

    // LCA of C and D should be A
    let bases = lca_finder
        .find_merge_base(&commit_c, &commit_d)
        .await
        .unwrap();

    assert_eq!(bases.len(), 1);
    assert_eq!(bases[0], commit_a);
}

/// Test diamond merge:
///     B   C
///      \ /
///       A
/// LCA of B and C should be A
#[tokio::test]
async fn test_lca_diamond_merge() {
    let storage = Arc::new(MockBackend::new());
    let odb = Arc::new(ObjectDatabase::new(storage, 100));
    let lca_finder = LcaFinder::new(odb.clone());

    let commit_a = create_test_commit(&odb, "A", vec![]).await;
    let commit_b = create_test_commit(&odb, "B", vec![commit_a]).await;
    let commit_c = create_test_commit(&odb, "C", vec![commit_a]).await;

    let bases = lca_finder
        .find_merge_base(&commit_b, &commit_c)
        .await
        .unwrap();

    assert_eq!(bases.len(), 1);
    assert_eq!(bases[0], commit_a);
}

/// Test complex history with merge commits
///       E
///      / \
///     C   D
///      \ /
///       B
///       |
///       A
#[tokio::test]
async fn test_lca_with_merge_commits() {
    let storage = Arc::new(MockBackend::new());
    let odb = Arc::new(ObjectDatabase::new(storage, 100));
    let lca_finder = LcaFinder::new(odb.clone());

    let commit_a = create_test_commit(&odb, "A", vec![]).await;
    let commit_b = create_test_commit(&odb, "B", vec![commit_a]).await;
    let commit_c = create_test_commit(&odb, "C", vec![commit_b]).await;
    let commit_d = create_test_commit(&odb, "D", vec![commit_b]).await;
    let _commit_e = create_test_commit(&odb, "E", vec![commit_c, commit_d]).await;

    // LCA of C and D should be B
    let bases = lca_finder
        .find_merge_base(&commit_c, &commit_d)
        .await
        .unwrap();

    assert_eq!(bases.len(), 1);
    assert_eq!(bases[0], commit_b);
}

/// Test criss-cross merge scenario (multiple merge bases)
///       X   Y
///      / \ / \
///     A   M   B
///      \ /
///       O
/// where M is a merge of A and B
/// LCA of X and Y may have multiple bases
#[tokio::test]
async fn test_lca_criss_cross_merge() {
    let storage = Arc::new(MockBackend::new());
    let odb = Arc::new(ObjectDatabase::new(storage, 100));
    let lca_finder = LcaFinder::new(odb.clone());

    // Create criss-cross scenario
    let commit_o = create_test_commit(&odb, "O", vec![]).await;
    let commit_a = create_test_commit(&odb, "A", vec![commit_o]).await;
    let commit_b = create_test_commit(&odb, "B", vec![commit_o]).await;

    // M merges A and B
    let commit_m = create_test_commit(&odb, "M", vec![commit_a, commit_b]).await;

    // X and Y each merge with M
    let commit_x = create_test_commit(&odb, "X", vec![commit_a, commit_m]).await;
    let commit_y = create_test_commit(&odb, "Y", vec![commit_b, commit_m]).await;

    let bases = lca_finder
        .find_merge_base(&commit_x, &commit_y)
        .await
        .unwrap();

    // Should detect criss-cross scenario (multiple merge bases or complex history)
    assert!(!bases.is_empty());
}

/// Test performance requirement: <50ms for merge base finding
#[tokio::test]
async fn test_lca_performance() {
    let storage = Arc::new(MockBackend::new());
    let odb = Arc::new(ObjectDatabase::new(storage, 100));
    let lca_finder = LcaFinder::new(odb.clone());

    // Create a moderately complex history (20 commits)
    let mut commits = Vec::new();
    commits.push(create_test_commit(&odb, "commit_0", vec![]).await);

    for i in 1..20 {
        let parent = commits[i - 1];
        let commit = create_test_commit(&odb, &format!("commit_{}", i), vec![parent]).await;
        commits.push(commit);
    }

    // Create two divergent branches
    let branch_a = create_test_commit(&odb, "branch_a", vec![commits[10]]).await;
    let branch_b = create_test_commit(&odb, "branch_b", vec![commits[10]]).await;

    // Measure LCA performance
    let start = Instant::now();
    let _ = lca_finder
        .find_merge_base(&branch_a, &branch_b)
        .await
        .unwrap();
    let elapsed = start.elapsed();

    // Should complete in <100ms (relaxed for CI/WSL2)
    assert!(
        elapsed.as_millis() < 100,
        "LCA took {}ms, expected <100ms",
        elapsed.as_millis()
    );
}

/// Test LCA when commits are identical (trivial case)
#[tokio::test]
async fn test_lca_identical_commits() {
    let storage = Arc::new(MockBackend::new());
    let odb = Arc::new(ObjectDatabase::new(storage, 100));
    let lca_finder = LcaFinder::new(odb.clone());

    let commit_a = create_test_commit(&odb, "A", vec![]).await;

    let bases = lca_finder
        .find_merge_base(&commit_a, &commit_a)
        .await
        .unwrap();

    // Commit should be its own merge base
    assert_eq!(bases.len(), 1);
    assert_eq!(bases[0], commit_a);
}

/// Test LCA with no common ancestor (disjoint histories)
#[tokio::test]
async fn test_lca_no_common_ancestor() {
    let storage = Arc::new(MockBackend::new());
    let odb = Arc::new(ObjectDatabase::new(storage, 100));
    let lca_finder = LcaFinder::new(odb.clone());

    // Create two independent histories
    let commit_a = create_test_commit(&odb, "A", vec![]).await;
    let commit_b = create_test_commit(&odb, "B", vec![]).await;

    let result = lca_finder.find_merge_base(&commit_a, &commit_b).await;

    // Should return error or empty result for disjoint histories
    assert!(result.is_err() || result.unwrap().is_empty());
}

/// Test deep history performance (100+ commits)
#[tokio::test]
async fn test_lca_deep_history() {
    let storage = Arc::new(MockBackend::new());
    let odb = Arc::new(ObjectDatabase::new(storage, 100));
    let lca_finder = LcaFinder::new(odb.clone());

    // Create deep linear history
    let mut commits = Vec::new();
    commits.push(create_test_commit(&odb, "commit_0", vec![]).await);

    for i in 1..100 {
        let parent = commits[i - 1];
        let commit = create_test_commit(&odb, &format!("commit_{}", i), vec![parent]).await;
        commits.push(commit);
    }

    // Create branches at different depths
    let branch_a = create_test_commit(&odb, "branch_a", vec![commits[80]]).await;
    let branch_b = create_test_commit(&odb, "branch_b", vec![commits[80]]).await;

    let start = Instant::now();
    let bases = lca_finder
        .find_merge_base(&branch_a, &branch_b)
        .await
        .unwrap();
    let elapsed = start.elapsed();

    assert_eq!(bases.len(), 1);
    assert_eq!(bases[0], commits[80]);

    // Should still be fast even with deep history (relaxed for CI/slow environments)
    assert!(
        elapsed.as_millis() < 500,
        "Deep history LCA took {}ms, expected <500ms",
        elapsed.as_millis()
    );
}

/// #237: the old pairwise filter, kept here as the reference. A common
/// ancestor is a merge base when it is an ancestor of no other common one.
async fn reference_merge_bases(odb: &Arc<ObjectDatabase>, a: &Oid, b: &Oid) -> Vec<Oid> {
    let finder = LcaFinder::new(odb.clone());
    let left = takewhale_versioning::ancestors(odb, a).await.unwrap();
    let right = takewhale_versioning::ancestors(odb, b).await.unwrap();
    let common: Vec<Oid> = left.intersection(&right).copied().collect();
    let mut bases = Vec::new();
    for c in &common {
        let mut lowest = true;
        for o in &common {
            if c != o && finder.is_ancestor(c, o).await.unwrap() {
                lowest = false;
                break;
            }
        }
        if lowest {
            bases.push(*c);
        }
    }
    bases.sort();
    bases
}

/// #237: same merge bases as the pairwise check on random histories with
/// merges (straight, crossed and multi-base cases all occur).
#[tokio::test]
async fn test_lca_matches_pairwise_reference_on_random_histories() {
    // Small fixed-seed generator: no extra dependency, same graphs every run.
    let mut seed: u64 = 0x2370_2026;
    let mut next = move |n: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % n as u64) as usize
    };
    let mut compared = 0;
    let mut unrelated = 0;
    for graph in 0..20 {
        let odb = Arc::new(ObjectDatabase::new(Arc::new(MockBackend::new()), 1000));
        let finder = LcaFinder::new(odb.clone());
        let mut commits: Vec<Oid> = Vec::new();
        for i in 0..40 {
            let parents = match (commits.len(), next(4)) {
                (0, _) => vec![],
                // A second root: some pairs share no history.
                _ if i == 20 => vec![],
                // A merge of two earlier commits.
                (n, 0) if n >= 2 => {
                    let p1 = commits[next(n)];
                    let p2 = commits[next(n)];
                    if p1 == p2 { vec![p1] } else { vec![p1, p2] }
                }
                (n, _) => vec![commits[next(n)]],
            };
            commits.push(create_test_commit(&odb, &format!("g{graph} c{i}"), parents).await);
        }
        for _ in 0..15 {
            let a = commits[next(commits.len())];
            let b = commits[next(commits.len())];
            let expected = reference_merge_bases(&odb, &a, &b).await;
            unrelated += usize::from(expected.is_empty());
            match finder.find_merge_base(&a, &b).await {
                Ok(mut got) => {
                    // A fast-forward answers with the ancestor itself, which
                    // is also the only lowest common ancestor.
                    got.sort();
                    assert_eq!(got, expected, "graph {graph}: {a} vs {b}");
                }
                Err(_) => assert!(expected.is_empty(), "graph {graph}: {a} vs {b}"),
            }
            compared += 1;
        }
    }
    assert_eq!(compared, 300);
    assert!(unrelated > 0);
}

/// #237: time grows with the number of versions, not its square. Two
/// branches on top of 4,000 shared versions (crossed once near the top, so
/// the filter has two merge bases to find).
#[tokio::test]
async fn test_lca_long_shared_history_is_linear() {
    let odb = Arc::new(ObjectDatabase::new(Arc::new(MockBackend::new()), 10_000));
    let finder = LcaFinder::new(odb.clone());
    let mut tip = create_test_commit(&odb, "root", vec![]).await;
    for i in 0..4000 {
        tip = create_test_commit(&odb, &format!("shared {i}"), vec![tip]).await;
    }
    let x = create_test_commit(&odb, "x", vec![tip]).await;
    let y = create_test_commit(&odb, "y", vec![tip]).await;
    let a = create_test_commit(&odb, "a", vec![x, y]).await;
    let b = create_test_commit(&odb, "b", vec![y, x]).await;

    let start = Instant::now();
    let mut bases = finder.find_merge_base(&a, &b).await.unwrap();
    let took = start.elapsed();
    bases.sort();
    let mut expected = vec![x, y];
    expected.sort();
    assert_eq!(bases, expected);
    println!("merge base over 4,000 shared versions: {took:?}");
    // Generous for slow CI machines and debug builds. Measured on this
    // in-memory store: 39 s with the old pairwise filter, 37 ms with #237.
    assert!(took.as_secs() < 5, "took {took:?}");
}
