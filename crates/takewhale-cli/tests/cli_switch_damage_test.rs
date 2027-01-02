// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #275: `branch switch` and `reset --hard` write every healthy file when
//! some stored files are damaged, list the failed ones and exit 1; `-f` on
//! the same commit brings back files deleted by hand.

use assert_cmd::Command;
use std::fs;
use std::path::{Path, PathBuf};
use takewhale_versioning::Oid;
use tempfile::TempDir;

const FILES: usize = 60;
const VICTIM: &str = "d/f17.bin";

#[allow(deprecated)]
fn takewhale(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_NO_KEYRING", "1")
        .current_dir(dir);
    c
}

fn run(dir: &Path, args: &[&str]) {
    takewhale(dir).args(args).assert().success();
}

fn content(i: usize) -> Vec<u8> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64 ^ (i as u64 + 1);
    (0..40_000)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// `main` holds one small file; `v1` adds `FILES` files in `d/`. Ends on `main`.
fn setup() -> TempDir {
    let dir = TempDir::new().unwrap();
    let r = dir.path();
    run(r, &["init", "-q"]);
    fs::write(r.join("readme.txt"), b"hello").unwrap();
    run(r, &["add", "."]);
    run(r, &["commit", "-m", "base"]);
    run(r, &["branch", "create", "v1"]);
    run(r, &["branch", "switch", "v1"]);
    fs::create_dir_all(r.join("d")).unwrap();
    for i in 0..FILES {
        fs::write(r.join(format!("d/f{i}.bin")), content(i)).unwrap();
    }
    run(r, &["add", "."]);
    run(r, &["commit", "-m", "files"]);
    run(r, &["branch", "switch", "main"]);
    assert!(!r.join("d").exists());
    dir
}

fn victim_oid() -> Oid {
    Oid::hash(&content(17))
}

/// The loose file that stores `oid`.
fn loose_path(repo: &Path, oid: &Oid) -> PathBuf {
    fn find(dir: &Path, name: &str) -> Option<PathBuf> {
        for e in fs::read_dir(dir).ok()?.flatten() {
            let p = e.path();
            if p.is_dir() {
                if let Some(f) = find(&p, name) {
                    return Some(f);
                }
            } else if p.file_name().is_some_and(|n| n == name) {
                return Some(p);
            }
        }
        None
    }
    find(&repo.join(".takewhale"), &oid.to_hex()).expect("blob stored loose")
}

async fn damage(repo: &Path, oid: &Oid) {
    let storage = takewhale_cli::repo::create_storage_backend(repo)
        .await
        .unwrap();
    let key = oid.to_hex();
    let mut bytes = storage.get(&key).await.unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    storage.put(&key, &bytes).await.unwrap();
}

fn head(repo: &Path) -> String {
    fs::read_to_string(repo.join(".takewhale/HEAD")).unwrap()
}

fn temp_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in fs::read_dir(&d).unwrap().flatten() {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == ".takewhale") {
                continue;
            }
            if p.is_dir() {
                stack.push(p);
            } else if p.to_string_lossy().ends_with(".mgtmp") {
                out.push(p);
            }
        }
    }
    out
}

/// Every healthy file of `v1` is on disk with its content.
fn healthy_written(repo: &Path) {
    for i in (0..FILES).filter(|&i| i != 17) {
        let p = repo.join(format!("d/f{i}.bin"));
        assert!(
            fs::read(&p).ok() == Some(content(i)),
            "missing or wrong: {}",
            p.display()
        );
    }
}

#[tokio::test]
async fn one_damaged_file_of_many_writes_the_rest_and_moves_head() {
    let dir = setup();
    let r = dir.path();
    damage(r, &victim_oid()).await;

    let out = takewhale(r)
        .args(["branch", "switch", "-f", "v1"])
        .assert()
        .failure()
        .code(1);
    let err = String::from_utf8_lossy(&out.get_output().stderr).into_owned();
    assert!(err.contains(VICTIM), "{err}");
    assert!(err.contains("takewhale fsck --repair"), "{err}");
    healthy_written(r);
    assert!(!r.join(VICTIM).exists());
    assert!(head(r).contains("refs/heads/v1"), "{}", head(r));
    assert_eq!(temp_files(r), Vec::<PathBuf>::new());
    // The reflog records the move, as for a normal switch.
    let log = fs::read_to_string(r.join(".takewhale/logs/HEAD")).unwrap_or_default();
    assert!(log.contains("to v1"), "{log}");

    // Machine mode: its own code, every failed file in details.
    run(r, &["branch", "switch", "-f", "main"]);
    let out = takewhale(r)
        .args(["--machine", "branch", "switch", "-f", "v1"])
        .assert()
        .failure()
        .code(1);
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(text.contains(r#""code":"files_damaged""#), "{text}");
    let v: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    let details = v["error"]["details"].as_str().unwrap_or_default();
    assert!(details.contains(VICTIM), "{text}");
    healthy_written(r);
    assert!(head(r).contains("refs/heads/v1"));
}

#[tokio::test]
async fn switch_force_on_the_same_commit_brings_back_deleted_files() {
    let dir = setup();
    let r = dir.path();
    run(r, &["branch", "switch", "v1"]);
    run(r, &["branch", "create", "v2"]);
    for i in (0..FILES).step_by(2) {
        fs::remove_file(r.join(format!("d/f{i}.bin"))).unwrap();
    }
    run(r, &["branch", "switch", "-f", "v1"]);
    for i in 0..FILES {
        assert!(
            fs::read(r.join(format!("d/f{i}.bin"))).ok() == Some(content(i)),
            "d/f{i}.bin"
        );
    }

    for i in (1..FILES).step_by(3) {
        fs::remove_file(r.join(format!("d/f{i}.bin"))).unwrap();
    }
    run(r, &["branch", "switch", "-f", "v2"]);
    for i in 0..FILES {
        assert!(
            fs::read(r.join(format!("d/f{i}.bin"))).ok() == Some(content(i)),
            "d/f{i}.bin"
        );
    }
    assert!(head(r).contains("refs/heads/v2"));
}

#[tokio::test]
async fn reset_hard_writes_the_rest_and_lists_the_damaged_file() {
    let dir = setup();
    let r = dir.path();
    damage(r, &victim_oid()).await;

    let out = takewhale(r)
        .args(["--machine", "reset", "--hard", "--yes", "v1"])
        .assert()
        .failure()
        .code(1);
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(text.contains(r#""code":"files_damaged""#), "{text}");
    assert!(text.contains(VICTIM), "{text}");
    healthy_written(r);
    assert_eq!(temp_files(r), Vec::<PathBuf>::new());

    // No success line before the error (as for `switch`).
    run(r, &["reset", "--hard", "--yes", "HEAD~1"]);
    let out = takewhale(r)
        .args(["reset", "--hard", "--yes", "v1"])
        .assert()
        .failure()
        .code(1);
    let stdout = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(!stdout.contains("working tree updated"), "{stdout}");
}

#[tokio::test]
async fn a_read_error_that_is_not_damage_still_restores_head() {
    let dir = setup();
    let r = dir.path();
    // A stored file the disk cannot read: a folder where the blob was.
    let blob = loose_path(r, &victim_oid());
    fs::remove_file(&blob).unwrap();
    fs::create_dir(&blob).unwrap();

    let out = takewhale(r)
        .args(["--machine", "branch", "switch", "-f", "v1"])
        .assert()
        .failure()
        .code(1);
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(!text.contains("files_damaged"), "{text}");
    assert!(head(r).contains("refs/heads/main"), "{}", head(r));
    assert_eq!(temp_files(r), Vec::<PathBuf>::new());
}

/// #275: the switch inside `rebase <upstream> <branch>` keeps stopping at the
/// first error: no `files_damaged`, HEAD stays where it was.
#[tokio::test]
async fn rebase_switch_still_stops_at_the_first_damaged_file() {
    let dir = setup();
    let r = dir.path();
    damage(r, &victim_oid()).await;

    let out = takewhale(r)
        .args(["--machine", "rebase", "main", "v1"])
        .assert()
        .failure();
    let o = out.get_output();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    );
    assert!(text.contains("Cannot switch to 'v1'"), "{text}");
    assert!(!text.contains("files_damaged"), "{text}");
    assert!(head(r).contains("refs/heads/main"), "{}", head(r));
}
