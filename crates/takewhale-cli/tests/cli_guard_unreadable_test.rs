// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! A tracked file that cannot be read may hold edits: a command that would
//! write over it must refuse or ask, not treat it as unchanged.

#![allow(clippy::unwrap_used)]
#![cfg(any(unix, windows))]

use assert_cmd::Command;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn takewhale(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.current_dir(dir)
        .env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_NO_KEYRING", "1")
        .env_remove("TAKEWHALE_ENCRYPTION_KEYFILE");
    c
}

/// Run and require success; returns stdout.
fn ok(dir: &Path, args: &[&str]) -> String {
    let out = takewhale(dir).args(args).assert().success();
    String::from_utf8_lossy(&out.get_output().stdout).into_owned()
}

/// Run and require failure; returns stdout and stderr.
fn fails(dir: &Path, args: &[&str]) -> String {
    let out = takewhale(dir).args(args).assert().failure();
    let out = out.get_output();
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn commit_file(dir: &Path, name: &str, content: &[u8]) {
    fs::write(dir.join(name), content).unwrap();
    ok(dir, &["add", name]);
    ok(dir, &["commit", "-m", "change"]);
}

/// Keeps `path` unreadable until dropped. It can still be replaced or deleted.
#[cfg(windows)]
fn unreadable(path: &Path) -> Option<impl Sized + use<>> {
    use std::os::windows::fs::OpenOptionsExt;
    const FILE_SHARE_DELETE: u32 = 4;
    Some(
        fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_DELETE)
            .open(path)
            .unwrap(),
    )
}

/// `None` for root, which reads a mode-000 file anyway: nothing to prove then.
#[cfg(unix)]
fn unreadable(path: &Path) -> Option<impl Sized + use<>> {
    use std::os::unix::fs::PermissionsExt;
    struct Restore(std::path::PathBuf);
    impl Drop for Restore {
        fn drop(&mut self) {
            // Gone or replaced when the code under test got it wrong.
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o644));
        }
    }
    fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    let restore = Restore(path.to_path_buf());
    fs::File::open(path).is_err().then_some(restore)
}

/// `a.txt` differs between the current branch and `feature`.
fn two_branches() -> TempDir {
    let repo = TempDir::new().unwrap();
    ok(repo.path(), &["init", "-q"]);
    commit_file(repo.path(), "a.txt", b"one\n");
    ok(repo.path(), &["branch", "create", "feature"]);
    commit_file(repo.path(), "a.txt", b"two\n");
    repo
}

const EDIT: &[u8] = b"my unsaved edit\n";

#[test]
fn switch_refuses_over_an_unreadable_edited_file() {
    let repo = two_branches();
    let file = repo.path().join("a.txt");
    fs::write(&file, EDIT).unwrap();
    let head = fs::read(repo.path().join(".takewhale/HEAD")).unwrap();
    let Some(held) = unreadable(&file) else {
        return;
    };

    let out = fails(repo.path(), &["branch", "switch", "feature"]);
    drop(held);

    assert!(out.contains("could not be read"), "{out}");
    assert_eq!(
        fs::read(repo.path().join(".takewhale/HEAD")).unwrap(),
        head,
        "the branch changed"
    );
    assert_eq!(fs::read(&file).unwrap(), EDIT, "the edit was lost");
}

#[test]
fn reset_hard_asks_before_writing_over_an_unreadable_edited_file() {
    let repo = two_branches();
    let file = repo.path().join("a.txt");
    fs::write(&file, EDIT).unwrap();
    let log = ok(repo.path(), &["log"]);
    let Some(held) = unreadable(&file) else {
        return;
    };

    let out = fails(repo.path(), &["reset", "--hard", "HEAD~1"]);
    drop(held);

    assert!(out.contains("a.txt"), "{out}");
    assert!(out.contains("could not be read"), "{out}");
    assert_eq!(ok(repo.path(), &["log"]), log, "HEAD moved");
    assert_eq!(fs::read(&file).unwrap(), EDIT, "the edit was lost");
}

/// Control: the stat cache still answers for a locked, unchanged file.
/// Windows only, as a mode change on Unix makes the cached entry stale.
#[cfg(windows)]
#[test]
fn an_unchanged_locked_file_the_cache_knows_does_not_block_a_switch() {
    let repo = TempDir::new().unwrap();
    ok(repo.path(), &["init", "-q"]);
    commit_file(repo.path(), "a.txt", b"one\n");
    commit_file(repo.path(), "b.txt", b"one\n");
    ok(repo.path(), &["branch", "create", "feature"]);
    commit_file(repo.path(), "b.txt", b"two\n");
    // The cache does not trust a file written in the last two seconds.
    std::thread::sleep(std::time::Duration::from_millis(2500));
    ok(repo.path(), &["status"]);
    let _held = unreadable(&repo.path().join("a.txt"));

    ok(repo.path(), &["branch", "switch", "feature"]);

    assert_eq!(fs::read(repo.path().join("b.txt")).unwrap(), b"one\n");
}

#[test]
fn stash_apply_refuses_over_an_unreadable_edited_file() {
    let repo = TempDir::new().unwrap();
    ok(repo.path(), &["init", "-q"]);
    commit_file(repo.path(), "a.txt", b"one\n");
    let file = repo.path().join("a.txt");
    fs::write(&file, b"stashed\n").unwrap();
    ok(repo.path(), &["stash", "push"]);
    fs::write(&file, EDIT).unwrap();
    let Some(held) = unreadable(&file) else {
        return;
    };

    let out = fails(repo.path(), &["stash", "apply"]);
    drop(held);

    assert!(out.contains("could not be read"), "{out}");
    assert_eq!(fs::read(&file).unwrap(), EDIT, "the edit was lost");
}

#[test]
fn stash_push_names_the_file_it_could_not_read() {
    let repo = TempDir::new().unwrap();
    ok(repo.path(), &["init", "-q"]);
    commit_file(repo.path(), "a.txt", b"one\n");
    commit_file(repo.path(), "b.txt", b"one\n");
    let file = repo.path().join("a.txt");
    fs::write(&file, EDIT).unwrap();
    let Some(held) = unreadable(&file) else {
        return;
    };

    // Alone it leaves nothing to stash, which must not pass for "no changes".
    let alone = ok(repo.path(), &["stash", "push"]);
    fs::write(repo.path().join("b.txt"), b"two\n").unwrap();
    let with_another = ok(repo.path(), &["stash", "push"]);
    drop(held);

    for out in [alone, with_another] {
        assert!(out.contains("so not stashed: a.txt"), "{out}");
    }
    assert_eq!(fs::read(repo.path().join("b.txt")).unwrap(), b"one\n");
    assert_eq!(fs::read(&file).unwrap(), EDIT);
}

#[test]
fn rebase_continue_says_a_staged_new_file_could_not_be_read() {
    let repo = TempDir::new().unwrap();
    let dir = repo.path();
    ok(dir, &["init", "-q"]);
    commit_file(dir, "shared.txt", b"base\n");
    ok(dir, &["branch", "create", "feature"]);
    commit_file(dir, "shared.txt", b"main\n");
    ok(dir, &["branch", "switch", "feature"]);
    fs::write(dir.join("new.txt"), b"new\n").unwrap();
    ok(dir, &["add", "new.txt"]);
    commit_file(dir, "shared.txt", b"feature\n");
    fails(dir, &["rebase", "main"]);
    fs::write(dir.join("shared.txt"), b"resolved\n").unwrap();
    ok(dir, &["add", "shared.txt", "new.txt"]);
    // Just written, so the stat cache does not answer for it.
    let Some(held) = unreadable(&dir.join("new.txt")) else {
        return;
    };

    let out = fails(dir, &["rebase", "--continue"]);
    drop(held);

    assert!(out.contains("new.txt"), "{out}");
    assert!(out.contains("could not be read"), "{out}");
    ok(dir, &["rebase", "--continue"]);
}
