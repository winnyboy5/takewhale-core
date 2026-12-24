// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! N17: a put that cannot replace a file another program holds open succeeds
//! only if that file already holds these bytes.
#![allow(clippy::unwrap_used)]
#![cfg(windows)]

use std::os::windows::fs::OpenOptionsExt;
use takewhale_storage::{LocalBackend, StorageBackend};

#[tokio::test]
async fn put_over_a_locked_file_succeeds_only_for_equal_bytes() {
    let dir = tempfile::TempDir::new().unwrap();
    let backend = LocalBackend::new(dir.path()).await.unwrap();
    backend
        .put("packs/pack-aaaa.pack", b"old bytes")
        .await
        .unwrap();
    let path = dir.path().join("packs");
    // Read access is shared, delete (and so replace) is not.
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(find(&path, "pack-aaaa.pack"))
        .unwrap();

    assert!(
        backend
            .put("packs/pack-aaaa.pack", b"new bytes")
            .await
            .is_err(),
        "reported stored, but the old bytes are still there"
    );
    assert_eq!(
        backend.get("packs/pack-aaaa.pack").await.unwrap(),
        b"old bytes"
    );
    backend
        .put("packs/pack-aaaa.pack", b"old bytes")
        .await
        .unwrap();
    drop(held);
}

fn find(dir: &std::path::Path, name: &str) -> std::path::PathBuf {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                stack.push(path);
            } else if path.file_name().is_some_and(|n| n == name) {
                return path;
            }
        }
    }
    panic!("{name} not found");
}
