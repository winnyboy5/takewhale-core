// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! X11: removing the last grant of a repository keeps it closed.

#![allow(clippy::unwrap_used)]
#![cfg(feature = "auth")]

use takewhale_security::auth::grants::{GrantsStore, Level};

#[tokio::test]
async fn a_repo_whose_last_grant_is_removed_stays_closed() {
    let dir = tempfile::tempdir().unwrap();
    let store = GrantsStore::load_or_new(dir.path()).unwrap();
    store.grant("u1", "revoked", Level::Write).await.unwrap();
    store.grant("u2", "deleted", Level::Write).await.unwrap();

    store.revoke("u1", "revoked").await.unwrap();
    store.remove_user("u2").await.unwrap();

    let reloaded = GrantsStore::load_or_new(dir.path()).unwrap();
    for store in [&store, &reloaded] {
        for repo in ["revoked", "deleted"] {
            assert!(store.repo_has_grants(repo), "{repo} opened again");
            assert!(store.list_for_repo(repo).is_empty(), "{repo}");
        }
        assert!(store.list_all().is_empty());
    }

    // A new grant takes the marker's place.
    store.grant("u3", "revoked", Level::Read).await.unwrap();
    assert_eq!(
        store.list_for_repo("revoked"),
        vec![("u3".to_string(), Level::Read)]
    );
}

#[tokio::test]
async fn removing_a_grant_that_is_not_there_closes_nothing() {
    let store = GrantsStore::new();
    store.revoke("u1", "open").await.unwrap();
    store.remove_user("u1").await.unwrap();
    assert!(!store.repo_has_grants("open"));

    store.grant("u1", "shared", Level::Read).await.unwrap();
    store.grant("u2", "shared", Level::Read).await.unwrap();
    store.revoke("u1", "shared").await.unwrap();
    assert_eq!(store.list_for_repo("shared").len(), 1);
}
