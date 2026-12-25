// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! The content check of `verify <commit>` streams: a large file is never held
//! whole (peak heap, measured with a counting allocator). One test only: the
//! allocator is process wide.

#![allow(unsafe_code, clippy::unwrap_used)]

use assert_cmd::Command;
use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use takewhale_versioning::{ObjectDatabase, RefDatabase};

struct Counting;
static CUR: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, l: Layout) -> *mut u8 {
        let p = unsafe { System.alloc(l) };
        if !p.is_null() {
            let now = CUR.fetch_add(l.size(), Relaxed) + l.size();
            PEAK.fetch_max(now, Relaxed);
        }
        p
    }
    unsafe fn dealloc(&self, p: *mut u8, l: Layout) {
        unsafe { System.dealloc(p, l) };
        CUR.fetch_sub(l.size(), Relaxed);
    }
}

#[global_allocator]
static A: Counting = Counting;

const SIZE: usize = 128 * 1024 * 1024;

#[tokio::test(flavor = "multi_thread")]
async fn content_check_does_not_hold_the_file() {
    let repo = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::cargo_bin("takewhale")
            .unwrap()
            .current_dir(repo.path())
            .env("TAKEWHALE_AUTHOR_NAME", "Test User")
            .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
            .args(args)
            .assert()
            .success();
    };
    run(&["init", "-q"]);
    {
        let mut x: u64 = 0x2545_F491_4F6C_DD1D;
        let data: Vec<u8> = (0..SIZE)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 7;
                x ^= x << 17;
                (x >> 24) as u8
            })
            .collect();
        std::fs::write(repo.path().join("big.bin"), data).unwrap();
    }
    run(&["add", "big.bin"]);
    run(&["commit", "-m", "big"]);

    let head = RefDatabase::new(repo.path().join(".takewhale"))
        .resolve("HEAD")
        .await
        .unwrap();
    let storage = takewhale_cli::repo::create_storage_backend(repo.path())
        .await
        .unwrap();
    let odb = ObjectDatabase::with_smart_compression(storage, 16);

    let before = CUR.load(Relaxed);
    PEAK.store(before, Relaxed);
    let problems = takewhale_cli::content_check::check_contents(&odb, &[head]).await;
    let peak = PEAK.load(Relaxed) - before;

    assert!(problems.is_empty(), "{problems:?}");
    eprintln!("PEAK_EXTRA {} MiB", peak >> 20);
    // Reading the file whole would cost at least SIZE.
    assert!(peak < SIZE * 3 / 4, "peak {} MiB", peak >> 20);
}
