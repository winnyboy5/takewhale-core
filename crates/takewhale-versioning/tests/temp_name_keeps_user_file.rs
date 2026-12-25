// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! D28: writing `x` must not use, and destroy, the user's own `x.mgtmp`.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;
use takewhale_storage::mock::MockBackend;
use takewhale_versioning::{ObjectDatabase, ObjectType};

#[tokio::test]
async fn read_to_file_leaves_the_users_mgtmp_file_alone() {
    let odb = ObjectDatabase::new(Arc::new(MockBackend::new()), 10);
    let oid = odb.write(ObjectType::Blob, b"new content").await.unwrap();
    let dir = tempfile::TempDir::new().unwrap();
    std::fs::write(dir.path().join("x.mgtmp"), b"mine").unwrap();

    odb.read_to_file(&oid, &dir.path().join("x")).await.unwrap();

    assert_eq!(std::fs::read(dir.path().join("x")).unwrap(), b"new content");
    assert_eq!(std::fs::read(dir.path().join("x.mgtmp")).unwrap(), b"mine");
}
