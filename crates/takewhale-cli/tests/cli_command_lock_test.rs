// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! G14 / G22: one command at a time may change a project
//! (`.takewhale/command.lock`). Reading commands never wait.

#![allow(clippy::unwrap_used)]

use std::fs::{self, File, OpenOptions};
use std::path::Path;
use std::process::{Child, Command, Output, Stdio};
use std::time::{Duration, Instant};
use tempfile::TempDir;

fn takewhale(dir: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_takewhale"));
    c.current_dir(dir)
        .stdin(Stdio::null())
        .env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com");
    c
}

fn run(dir: &Path, args: &[&str]) -> Output {
    takewhale(dir).args(args).output().unwrap()
}

fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = run(dir, args);
    assert!(out.status.success(), "{args:?}: {}", text(&out));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn repo() -> TempDir {
    let t = TempDir::new().unwrap();
    ok(t.path(), &["init", "-q"]);
    fs::write(t.path().join("a.txt"), "one").unwrap();
    ok(t.path(), &["add", "a.txt"]);
    ok(t.path(), &["commit", "-m", "first"]);
    t
}

fn lock_file(dir: &Path) -> File {
    OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join(".takewhale").join("command.lock"))
        .unwrap()
}

fn noise(len: usize) -> Vec<u8> {
    let mut x = 0x2545_f491_4f6c_dd1du64;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            x as u8
        })
        .collect()
}

/// Wait until `child` holds the project lock; false if it ends first.
fn holds_the_lock(dir: &Path, child: &mut Child) -> bool {
    let probe = lock_file(dir);
    let start = Instant::now();
    while start.elapsed() < Duration::from_secs(30) {
        match probe.try_lock() {
            Ok(()) => probe.unlock().unwrap(),
            Err(_) => return true,
        }
        if child.try_wait().unwrap().is_some() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    false
}

#[test]
fn a_changing_command_is_refused_while_another_holds_the_project() {
    let t = repo();
    fs::write(t.path().join("b.txt"), "two").unwrap();
    let held = lock_file(t.path());
    held.lock().unwrap();

    let out = run(t.path(), &["--machine", "add", "b.txt"]);
    assert!(!out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("project_busy"), "{}", text(&out));
    let status = ok(t.path(), &["status", "--porcelain"]);
    assert!(!status.lines().any(|l| l.starts_with('A')), "{status}");

    drop(held);
    ok(t.path(), &["add", "b.txt"]);
}

#[test]
fn fsck_repair_takes_the_lock_and_a_plain_check_does_not() {
    let t = repo();
    let held = lock_file(t.path());
    held.lock().unwrap();

    ok(t.path(), &["fsck"]);
    let out = run(t.path(), &["--machine", "fsck", "--repair"]);
    assert!(text(&out).contains("project_busy"), "{}", text(&out));
}

#[test]
fn reading_commands_do_not_wait() {
    let t = repo();
    let held = lock_file(t.path());
    held.lock().unwrap();

    let start = Instant::now();
    for args in [
        &["status"][..],
        &["log"],
        &["diff"],
        &["branch", "list"],
        &["add", "--dry-run", "a.txt"],
    ] {
        ok(t.path(), args);
    }
    assert!(start.elapsed() < Duration::from_secs(9));
}

#[test]
fn two_adds_at_once_both_stay_included() {
    let t = repo();
    fs::write(t.path().join("big.bin"), noise(32 * 1024 * 1024)).unwrap();
    fs::write(t.path().join("small.txt"), "small").unwrap();

    let mut big = takewhale(t.path())
        .args(["add", "-q", "big.bin"])
        .spawn()
        .unwrap();
    // Only once the first one holds the project.
    assert!(
        holds_the_lock(t.path(), &mut big),
        "`add` never held the lock"
    );
    ok(t.path(), &["add", "small.txt"]);
    assert!(big.wait().unwrap().success());

    let status = ok(t.path(), &["status", "--porcelain"]);
    for name in ["big.bin", "small.txt"] {
        assert!(
            status
                .lines()
                .any(|l| l.starts_with('A') && l.ends_with(name)),
            "{name}: {status}"
        );
    }
}

#[test]
fn a_killed_command_leaves_no_lock() {
    let t = repo();
    fs::write(t.path().join("big.bin"), noise(64 * 1024 * 1024)).unwrap();
    let mut child = takewhale(t.path())
        .args(["add", "-q", "big.bin"])
        .spawn()
        .unwrap();

    let seen_held = holds_the_lock(t.path(), &mut child);
    let _ = child.kill();
    child.wait().unwrap();
    assert!(seen_held, "`add` never held the project lock");

    ok(t.path(), &["add", "a.txt"]);
}

#[test]
fn commands_that_call_others_do_not_lock_themselves_out() {
    let t = repo();
    fs::write(t.path().join("a.txt"), "two").unwrap();
    fs::write(t.path().join("b.txt"), "new").unwrap();
    let start = Instant::now();
    ok(
        t.path(),
        &["commit", "-a", "--include", "b.txt", "-m", "both"],
    );
    assert!(start.elapsed() < Duration::from_secs(9));
}

/// The editor is a child that may start `takewhale` itself, and a person may
/// keep it open for minutes: `commit` takes the lock only after it.
#[test]
fn the_commit_editor_runs_without_the_lock() {
    let t = repo();
    fs::write(t.path().join("a.txt"), "two").unwrap();
    fs::write(t.path().join("from-editor.txt"), "hook").unwrap();
    ok(t.path(), &["add", "a.txt"]);

    let script = t.path().join(".takewhale").join("editor.sh");
    let bin = env!("CARGO_BIN_EXE_takewhale").replace('\\', "/");
    fs::write(
        &script,
        format!("'{bin}' add from-editor.txt || exit 1\necho edited > \"$1\"\n"),
    )
    .unwrap();
    let out = takewhale(t.path())
        .args(["commit", "-e"])
        .env(
            "VISUAL",
            format!("sh '{}'", script.display().to_string().replace('\\', "/")),
        )
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", text(&out));
    // Added while the editor was open, so it is part of this version.
    let status = ok(t.path(), &["status", "--porcelain"]);
    assert!(!status.contains("from-editor.txt"), "{status}");
}

#[test]
fn commit_takes_the_lock_too() {
    let t = repo();
    fs::write(t.path().join("a.txt"), "two").unwrap();
    ok(t.path(), &["add", "a.txt"]);
    let held = lock_file(t.path());
    held.lock().unwrap();

    let out = run(t.path(), &["--machine", "commit", "-m", "second"]);
    assert!(text(&out).contains("project_busy"), "{}", text(&out));
    drop(held);
    assert_eq!(ok(t.path(), &["log", "--oneline"]).lines().count(), 1);
}

/// `commit` checked for a stopped operation before its editor; one that
/// started meanwhile must still stop it. The editor script starts it.
fn commit_refuses_a_state_that_appeared(state: &str, content: &str) {
    let t = repo();
    fs::write(t.path().join("a.txt"), "two").unwrap();
    ok(t.path(), &["add", "a.txt"]);
    let takewhale_dir = t.path().join(".takewhale");
    let script = takewhale_dir.join("editor.sh");
    let marker = takewhale_dir
        .join(state)
        .display()
        .to_string()
        .replace('\\', "/");
    fs::write(
        &script,
        format!("printf '%s' '{content}' > '{marker}'\necho edited > \"$1\"\n"),
    )
    .unwrap();
    let out = takewhale(t.path())
        .args(["commit", "-e"])
        .env(
            "VISUAL",
            format!("sh '{}'", script.display().to_string().replace('\\', "/")),
        )
        .output()
        .unwrap();
    assert!(takewhale_dir.join(state).exists(), "{}", text(&out));
    assert!(!out.status.success(), "{}", text(&out));
    fs::remove_file(takewhale_dir.join(state)).unwrap();
    assert_eq!(ok(t.path(), &["log", "--oneline"]).lines().count(), 1);
}

#[test]
fn commit_refuses_a_merge_that_stopped_while_it_waited() {
    commit_refuses_a_state_that_appeared("MERGE_HEAD", &"ab".repeat(32));
}

#[test]
fn commit_refuses_a_bisect_that_started_while_it_waited() {
    commit_refuses_a_state_that_appeared("BISECT_STATE", "{}");
}
