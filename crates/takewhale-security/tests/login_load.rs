// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! X8: password checks do not stall the async threads, and two sign-ups for
//! one name do not both succeed.

#![allow(clippy::unwrap_used)]
#![cfg(feature = "auth")]

use std::sync::Arc;
use std::time::{Duration, Instant};

use takewhale_security::auth::credentials::CredentialsStore;
use takewhale_security::auth::user::Role;

const PASSWORD: &str = "render farm quiet hum";

async fn register(store: &CredentialsStore, id: &str, name: &str) -> bool {
    store
        .create_user_with_role(
            id.to_string(),
            name.to_string(),
            format!("{name}@example.com"),
            PASSWORD,
            Role::Write,
        )
        .await
        .is_ok()
}

/// One thread, as one busy worker: it must stay free while logins run.
#[tokio::test]
async fn other_work_goes_on_while_logins_run() {
    let store = Arc::new(CredentialsStore::new());
    assert!(register(&store, "u1", "ada").await);

    let logins: Vec<_> = (0..16)
        .map(|_| {
            let store = Arc::clone(&store);
            tokio::spawn(async move { store.authenticate("nobody", PASSWORD).await })
        })
        .collect();
    let start = Instant::now();
    tokio::time::sleep(Duration::from_millis(10)).await;
    let waited = start.elapsed();

    for login in logins {
        assert!(login.await.unwrap().is_err());
    }
    assert!(
        waited < Duration::from_millis(500),
        "stalled for {waited:?}"
    );
    assert!(store.authenticate("ada", PASSWORD).await.is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn one_name_is_registered_once() {
    let store = Arc::new(CredentialsStore::new());
    let tasks: Vec<_> = (0..8)
        .map(|i| {
            let store = Arc::clone(&store);
            tokio::spawn(async move { register(&store, &format!("u{i}"), "ada").await })
        })
        .collect();
    let mut won = 0;
    for task in tasks {
        won += usize::from(task.await.unwrap());
    }
    assert_eq!(won, 1);
    assert_eq!(store.count_users().await, 1);
}
