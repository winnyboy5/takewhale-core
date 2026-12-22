// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #220: `commit --include` stages files itself; for large inputs it now
//! shows byte progress (a bar on a terminal, NDJSON with --machine), like add.

use assert_cmd::Command;
use std::fs;
use tempfile::TempDir;

fn tw(dir: &std::path::Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.current_dir(dir)
        .env("TAKEWHALE_AUTHOR_NAME", "T")
        .env("TAKEWHALE_AUTHOR_EMAIL", "t@example.com");
    c
}

fn noise(n: usize) -> Vec<u8> {
    // Cheap, incompressible-enough bytes without a rand dependency.
    let mut x: u64 = 0x9E37_79B9_7F4A_7C15;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

fn progress_lines(stderr: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stderr)
        .lines()
        .filter(|l| l.contains("\"type\":\"progress\"") && l.contains("\"unit\":\"bytes\""))
        .map(str::to_owned)
        .collect()
}

#[test]
fn commit_include_of_a_large_file_reports_byte_progress() {
    let t = TempDir::new().unwrap();
    tw(t.path()).args(["init", "-q", "."]).assert().success();
    fs::write(t.path().join("big.bin"), noise(9 * 1024 * 1024)).unwrap();
    let out = tw(t.path())
        .args(["--machine", "commit", "--include", "big.bin", "-m", "big"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let lines = progress_lines(&out.stderr);
    assert!(
        !lines.is_empty(),
        "no byte progress: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains(&format!("\"len\":{}", 9 * 1024 * 1024))),
        "{lines:?}"
    );
}

#[test]
fn commit_include_of_a_small_file_stays_quiet() {
    let t = TempDir::new().unwrap();
    tw(t.path()).args(["init", "-q", "."]).assert().success();
    fs::write(t.path().join("small.txt"), "small").unwrap();
    let out = tw(t.path())
        .args([
            "--machine",
            "commit",
            "--include",
            "small.txt",
            "-m",
            "small",
        ])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(
        progress_lines(&out.stderr).is_empty(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn add_says_how_many_bytes_it_staged() {
    let t = TempDir::new().unwrap();
    tw(t.path()).args(["init", "-q", "."]).assert().success();
    fs::write(t.path().join("big.bin"), noise(3 * 1024 * 1024)).unwrap();
    let out = tw(t.path()).args(["add", "big.bin"]).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("Staged 1 file(s) (3.00 MiB)"), "{text}");
}
