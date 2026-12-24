// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! D8: `touch` renews the age of a file that is locked or read-only.

#![allow(clippy::unwrap_used)]

use std::time::{Duration, SystemTime};
use takewhale_storage::{LocalBackend, StorageBackend};

#[tokio::test]
async fn touch_renews_a_held_and_read_only_file() {
    let dir = tempfile::TempDir::new().unwrap();
    let backend = LocalBackend::new(dir.path()).await.unwrap();
    backend.put("packs/pack-aaaa.pack", b"bytes").await.unwrap();
    let path = find(dir.path(), "pack-aaaa.pack");
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_secs(86_400))
        .unwrap();
    drop(file);
    let mut permissions = std::fs::metadata(&path).unwrap().permissions();
    permissions.set_readonly(true);
    std::fs::set_permissions(&path, permissions.clone()).unwrap();
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0);
    }
    let held = options.open(&path).unwrap();

    assert!(backend.touch("packs/pack-aaaa.pack").await);
    assert!(!backend.touch("packs/pack-none.pack").await);
    drop(held);
    let age = backend
        .modified_at("packs/pack-aaaa.pack")
        .await
        .unwrap()
        .unwrap()
        .elapsed()
        .unwrap_or_default();
    assert!(age < Duration::from_secs(3600));

    #[allow(clippy::permissions_set_readonly_false)]
    permissions.set_readonly(false);
    std::fs::set_permissions(&path, permissions).unwrap();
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
