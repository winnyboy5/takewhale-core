// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! D22: a ref file that cannot be read is not a missing ref.

#![allow(clippy::unwrap_used)]

use takewhale_versioning::{Oid, RefDatabase};

#[tokio::test]
async fn update_stops_at_a_ref_it_cannot_read() {
    let dir = tempfile::TempDir::new().unwrap();
    let heads = dir.path().join("refs/heads");
    std::fs::create_dir_all(&heads).unwrap();
    std::fs::write(heads.join("main"), b"garbage").unwrap();
    let refdb = RefDatabase::new(dir.path());

    for force in [false, true] {
        let err = refdb
            .update("refs/heads/main", Oid::hash(b"new"), force)
            .await
            .expect_err("a broken ref must not be written over")
            .to_string();
        assert!(err.contains("main") && err.contains("takewhale branch create main"));
        assert_eq!(std::fs::read(heads.join("main")).unwrap(), b"garbage");
    }
}
