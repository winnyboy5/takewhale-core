// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

#![allow(missing_docs)] // internal test helper crate — not part of public API

//! # Takewhale Test Utilities
//!
//! Shared test utilities for Takewhale crates providing:
//! - CLI command helpers for testing takewhale commands
//! - Repository setup and management for integration tests
//! - Cross-platform path utilities
//! - Test fixtures and data management
//! - Custom assertions for common test patterns

pub mod assertions;
pub mod cli;
pub mod fixtures;
pub mod platform;
pub mod repo;

// Re-export commonly used items at crate root
pub use assertions::*;
pub use cli::{TakewhaleCommand, takewhale};
pub use fixtures::TestFixtures;
pub use platform::TestPaths;
pub use repo::TestRepo;

/// In-memory [`StorageBackend`](takewhale_storage::StorageBackend) for unit
/// tests that need a storage backend without touching disk or network.
/// Re-exported from `takewhale-storage` rather than reimplemented here.
pub use takewhale_storage::mock::MockBackend as MockStorage;

/// Test-only safe wrappers around edition-2024's now-`unsafe` env mutators.
/// The `unsafe` is contained here so `forbid(unsafe_code)` crates can set env
/// in tests. Callers MUST still serialize env access (process-global); this
/// only relocates the unsafe, it does not make concurrent env mutation sound.
#[allow(unsafe_code)]
pub fn set_var<K: AsRef<std::ffi::OsStr>, V: AsRef<std::ffi::OsStr>>(key: K, val: V) {
    unsafe { std::env::set_var(key, val) }
}
#[allow(unsafe_code)]
pub fn remove_var<K: AsRef<std::ffi::OsStr>>(key: K) {
    unsafe { std::env::remove_var(key) }
}

/// The system allocator, counting live and peak bytes. A test binary installs
/// it with `#[global_allocator]` and reads [`PeakAlloc::peak_over`]; keep one
/// test in that binary, because the counts are process wide.
pub struct PeakAlloc {
    current: std::sync::atomic::AtomicUsize,
    peak: std::sync::atomic::AtomicUsize,
}

impl PeakAlloc {
    #[allow(clippy::new_without_default)]
    pub const fn new() -> Self {
        Self {
            current: std::sync::atomic::AtomicUsize::new(0),
            peak: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    /// Start a measurement; returns the live bytes now.
    pub fn reset(&self) -> usize {
        let now = self.current.load(std::sync::atomic::Ordering::Relaxed);
        self.peak.store(now, std::sync::atomic::Ordering::Relaxed);
        now
    }

    /// Highest use above `start` since [`Self::reset`].
    pub fn peak_over(&self, start: usize) -> usize {
        self.peak
            .load(std::sync::atomic::Ordering::Relaxed)
            .saturating_sub(start)
    }

    fn grow(&self, bytes: usize) {
        let order = std::sync::atomic::Ordering::Relaxed;
        let now = self.current.fetch_add(bytes, order) + bytes;
        self.peak.fetch_max(now, order);
    }

    fn shrink(&self, bytes: usize) {
        self.current
            .fetch_sub(bytes, std::sync::atomic::Ordering::Relaxed);
    }
}

// SAFETY: every call goes to the system allocator with the caller's arguments.
#[allow(unsafe_code)]
unsafe impl std::alloc::GlobalAlloc for PeakAlloc {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        let ptr = unsafe { std::alloc::System.alloc(layout) };
        if !ptr.is_null() {
            self.grow(layout.size());
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        unsafe { std::alloc::System.dealloc(ptr, layout) };
        self.shrink(layout.size());
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: std::alloc::Layout, new: usize) -> *mut u8 {
        let moved = unsafe { std::alloc::System.realloc(ptr, layout, new) };
        if !moved.is_null() {
            if new >= layout.size() {
                self.grow(new - layout.size());
            } else {
                self.shrink(layout.size() - new);
            }
        }
        moved
    }
}
