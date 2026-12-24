// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! The branch and the files move together: abort keeps unrelated unsaved
//! edits (C9), a checkout that stops part-way leaves the branch unmoved and
//! can be run again (D12), a staged new file edited afterwards is not
//! overwritten (C3), and `reset --hard` ends a stopped merge (C10).

use assert_cmd::Command;
use std::fs;
use std::path::Path;
use std::sync::Arc;
use tempfile::TempDir;

#[allow(deprecated)]
fn takewhale(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_NO_KEYRING", "1")
        .current_dir(dir);
    c
}

fn ok(dir: &Path, args: &[&str]) {
    takewhale(dir).args(args).assert().success();
}

fn fails(dir: &Path, args: &[&str]) {
    takewhale(dir).args(args).assert().failure();
}

fn write(dir: &Path, name: &str, body: &str) {
    let path = dir.join(name);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

fn read(dir: &Path, name: &str) -> String {
    fs::read_to_string(dir.join(name)).unwrap()
}

fn branch(dir: &Path, name: &str) -> String {
    read(dir, &format!(".takewhale/refs/heads/{name}"))
}

fn commit(dir: &Path, files: &[(&str, &str)], message: &str) {
    for (name, body) in files {
        write(dir, name, body);
    }
    ok(dir, &["add", "--all"]);
    ok(dir, &["commit", "-m", message]);
}

/// `main` and `feature` both change `c.txt`; `other.txt` is left alone.
/// Ends on `main`.
fn clashing_repo() -> TempDir {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    commit(d, &[("c.txt", "base\n"), ("other.txt", "other\n")], "base");
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    commit(d, &[("c.txt", "feature line\n")], "feature");
    ok(d, &["branch", "switch", "main"]);
    commit(d, &[("c.txt", "main line\n")], "main");
    t
}

/// Edit an unrelated file and add an untracked one during a stop, abort, and
/// check both survive while the clashed file is restored.
fn abort_keeps_other_work(dir: &Path, command: &str, on: &str, clashed: &str) {
    let tip = branch(dir, on);
    write(dir, "other.txt", "unsaved edit\n");
    write(dir, "untracked.txt", "mine\n");
    ok(dir, &[command, "--abort"]);
    assert_eq!(read(dir, "other.txt"), "unsaved edit\n");
    assert_eq!(read(dir, "untracked.txt"), "mine\n");
    assert_eq!(read(dir, "c.txt"), clashed);
    assert_eq!(branch(dir, on), tip);
}

#[test]
fn merge_abort_keeps_unrelated_edits() {
    let t = clashing_repo();
    fails(t.path(), &["merge", "feature"]);
    abort_keeps_other_work(t.path(), "merge", "main", "main line\n");
}

#[test]
fn rebase_abort_keeps_unrelated_edits() {
    let t = clashing_repo();
    let d = t.path();
    ok(d, &["branch", "switch", "feature"]);
    fails(d, &["rebase", "main"]);
    abort_keeps_other_work(d, "rebase", "feature", "feature line\n");
}

#[test]
fn cherry_pick_abort_keeps_unrelated_edits() {
    let t = clashing_repo();
    fails(t.path(), &["cherry-pick", "feature"]);
    abort_keeps_other_work(t.path(), "cherry-pick", "main", "main line\n");
}

#[test]
fn revert_abort_keeps_unrelated_edits() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    commit(d, &[("c.txt", "one\n"), ("other.txt", "other\n")], "one");
    commit(d, &[("c.txt", "two\n")], "two");
    commit(d, &[("c.txt", "three\n")], "three");
    fails(d, &["revert", "HEAD~1"]);
    abort_keeps_other_work(d, "revert", "main", "three\n");
}

/// Keeps `locked/h.txt` from being replaced until dropped: on Windows held open
/// sharing reads only (a file that cannot be read is refused before anything is
/// written), a read-only folder elsewhere.
/// `None` where this user can write anyway (root on Unix): the test then
/// has nothing to prove and returns.
#[cfg(windows)]
fn lock(dir: &Path) -> Option<fs::File> {
    use std::os::windows::fs::OpenOptionsExt;
    Some(
        fs::OpenOptions::new()
            .read(true)
            .share_mode(1) // FILE_SHARE_READ
            .open(dir.join("locked/h.txt"))
            .unwrap(),
    )
}

#[cfg(unix)]
struct Lock(std::path::PathBuf);

#[cfg(unix)]
impl Drop for Lock {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

#[cfg(unix)]
fn lock(dir: &Path) -> Option<Lock> {
    use std::os::unix::fs::PermissionsExt;
    let folder = dir.join("locked");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o555)).unwrap();
    let held = Lock(folder);
    let probe = held.0.join(".probe");
    if fs::write(&probe, b"").is_ok() {
        let _ = fs::remove_file(probe);
        return None;
    }
    Some(held)
}

/// `feature` changes `a.txt` and `locked/h.txt` and adds `new.txt`; with
/// `diverged`, `main` has a commit of its own too. Ends on `main`.
fn ahead_repo(diverged: bool) -> TempDir {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    commit(d, &[("a.txt", "a1\n"), ("locked/h.txt", "h1\n")], "base");
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    commit(
        d,
        &[
            ("a.txt", "a2 longer\n"),
            ("locked/h.txt", "h2 longer\n"),
            ("new.txt", "new\n"),
        ],
        "feature",
    );
    ok(d, &["branch", "switch", "main"]);
    if diverged {
        commit(d, &[("m.txt", "main only\n")], "main");
    }
    t
}

fn assert_merged(dir: &Path) {
    assert_eq!(read(dir, "a.txt"), "a2 longer\n");
    assert_eq!(read(dir, "locked/h.txt"), "h2 longer\n");
    assert_eq!(read(dir, "new.txt"), "new\n");
}

#[test]
fn fast_forward_with_a_locked_file_can_be_run_again() {
    let t = ahead_repo(false);
    let d = t.path();
    let before = branch(d, "main");
    let Some(held) = lock(d) else {
        eprintln!("skipped: this user can write into a read-only folder");
        return;
    };
    fails(d, &["merge", "feature"]);
    assert_eq!(branch(d, "main"), before, "the branch moved");
    drop(held);
    ok(d, &["merge", "feature"]);
    assert_merged(d);
    assert_eq!(branch(d, "main"), branch(d, "feature"));
}

#[test]
fn true_merge_with_a_locked_file_can_be_run_again() {
    let t = ahead_repo(true);
    let d = t.path();
    let before = branch(d, "main");
    let Some(held) = lock(d) else {
        eprintln!("skipped: this user can write into a read-only folder");
        return;
    };
    fails(d, &["merge", "feature"]);
    assert_eq!(branch(d, "main"), before, "the branch moved");
    drop(held);
    ok(d, &["merge", "feature"]);
    assert_merged(d);
    assert_eq!(read(d, "m.txt"), "main only\n");
    assert_ne!(branch(d, "main"), before);
}

#[test]
fn rebase_with_a_locked_file_can_be_continued() {
    let t = ahead_repo(true);
    let d = t.path();
    // Rebasing `main` onto `feature` brings the locked file's new bytes.
    let before = branch(d, "main");
    let Some(held) = lock(d) else {
        eprintln!("skipped: this user can write into a read-only folder");
        return;
    };
    fails(d, &["rebase", "feature"]);
    assert_eq!(branch(d, "main"), before, "the branch moved");
    drop(held);
    ok(d, &["rebase", "--continue"]);
    assert_merged(d);
    assert_eq!(read(d, "m.txt"), "main only\n");
    assert_ne!(branch(d, "main"), before);
}

async fn start_test_server(repos_dir: std::path::PathBuf) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(takewhale_server::AppState::new(repos_dir));
    let app = takewhale_server::create_router(state);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    tokio::time::sleep(tokio::time::Duration::from_millis(100)).await;
    format!("http://{}", addr)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pull_with_a_locked_file_can_be_run_again() {
    let repos_root = TempDir::new().unwrap();
    let base_url = start_test_server(repos_root.path().to_path_buf()).await;
    fs::create_dir_all(repos_root.path().join("d12")).unwrap();
    let url = format!("{base_url}/d12");

    let writer = TempDir::new().unwrap();
    let w = writer.path();
    ok(w, &["init", "-q"]);
    commit(w, &[("a.txt", "a1\n"), ("locked/h.txt", "h1\n")], "base");
    ok(w, &["remote", "add", "origin", &url]);
    ok(w, &["push", "-u", "origin"]);

    let reader = TempDir::new().unwrap();
    ok(reader.path(), &["clone", &url, "r"]);
    let r = reader.path().join("r");

    commit(
        w,
        &[
            ("a.txt", "a2 longer\n"),
            ("locked/h.txt", "h2 longer\n"),
            ("new.txt", "new\n"),
        ],
        "second",
    );
    ok(w, &["push"]);

    let before = branch(&r, "main");
    let Some(held) = lock(&r) else {
        eprintln!("skipped: this user can write into a read-only folder");
        return;
    };
    fails(&r, &["pull"]);
    assert_eq!(branch(&r, "main"), before, "the branch moved");
    drop(held);
    ok(&r, &["pull"]);
    assert_merged(&r);
    assert_eq!(branch(&r, "main"), branch(w, "main"));
}

#[test]
fn staged_new_file_edited_afterwards_is_not_overwritten() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    commit(d, &[("a.txt", "a\n")], "base");
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    commit(d, &[("n.txt", "staged\n")], "feature");
    ok(d, &["branch", "switch", "main"]);

    write(d, "n.txt", "staged\n");
    ok(d, &["add", "n.txt"]);
    write(d, "n.txt", "edited after staging\n");

    fails(d, &["branch", "switch", "feature"]);
    assert_eq!(read(d, "n.txt"), "edited after staging\n");
}

#[test]
fn reset_hard_ends_a_stopped_merge() {
    let t = clashing_repo();
    let d = t.path();
    fails(d, &["merge", "feature"]);
    ok(d, &["reset", "--hard", "--yes"]);
    let tip = branch(d, "main");
    // Something staged, so only the missing merge can make `--continue` refuse.
    write(d, "other.txt", "new work\n");
    ok(d, &["add", "other.txt"]);
    fails(d, &["merge", "--continue"]);
    assert_eq!(branch(d, "main"), tip);
}

#[test]
fn rebase_abort_after_a_half_written_second_stop_restores_the_folder() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    commit(
        d,
        &[
            ("c.txt", "base\n"),
            ("d.txt", "base\n"),
            ("locked/h.txt", "h1\n"),
            ("other.txt", "other\n"),
        ],
        "base",
    );
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    commit(d, &[("c.txt", "feature c\n")], "first stop");
    let clean = [("locked/h.txt", "h2 longer\n"), ("g.txt", "g\n")];
    commit(d, &clean, "clean");
    commit(d, &[("d.txt", "feature d\n")], "second stop");
    ok(d, &["branch", "switch", "main"]);
    let main = [
        ("c.txt", "main c\n"),
        ("d.txt", "main d\n"),
        ("m.txt", "m\n"),
    ];
    commit(d, &main, "main");
    ok(d, &["branch", "switch", "feature"]);
    let tip = branch(d, "feature");

    fails(d, &["rebase", "main"]);
    write(d, "c.txt", "resolved c\n");
    ok(d, &["add", "c.txt"]);
    let Some(held) = lock(d) else {
        eprintln!("skipped: this user can write into a read-only folder");
        return;
    };
    fails(d, &["rebase", "--continue"]);
    drop(held);
    write(d, "other.txt", "unsaved edit\n");
    ok(d, &["rebase", "--abort"]);

    assert_eq!(read(d, "c.txt"), "feature c\n");
    assert_eq!(read(d, "d.txt"), "feature d\n");
    assert_eq!(read(d, "locked/h.txt"), "h2 longer\n");
    assert_eq!(read(d, "g.txt"), "g\n");
    assert!(!d.join("m.txt").exists());
    assert_eq!(read(d, "other.txt"), "unsaved edit\n");
    assert_eq!(branch(d, "feature"), tip);
}

/// `ahead_repo`'s folder as `main` left it, plus an edit made after the failure.
fn assert_undone(dir: &Path, before: &str) {
    assert_eq!(read(dir, "a.txt"), "a1\n");
    assert_eq!(read(dir, "locked/h.txt"), "h1\n");
    assert!(!dir.join("new.txt").exists());
    assert_eq!(read(dir, "m.txt"), "unsaved edit\n");
    assert_eq!(branch(dir, "main"), before);
}

#[test]
fn cherry_pick_abort_undoes_a_half_written_pick() {
    let t = ahead_repo(true);
    let d = t.path();
    let before = branch(d, "main");
    let Some(held) = lock(d) else {
        eprintln!("skipped: this user can write into a read-only folder");
        return;
    };
    fails(d, &["cherry-pick", "feature"]);
    drop(held);
    write(d, "m.txt", "unsaved edit\n");
    ok(d, &["cherry-pick", "--abort"]);
    assert_undone(d, &before);
}

#[test]
fn revert_abort_undoes_a_half_written_revert() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    let base = [
        ("a.txt", "a1\n"),
        ("locked/h.txt", "h1\n"),
        ("m.txt", "m\n"),
    ];
    commit(d, &base, "base");
    let second = [("a.txt", "a2 longer\n"), ("locked/h.txt", "h2 longer\n")];
    commit(d, &second, "second");
    let before = branch(d, "main");
    let Some(held) = lock(d) else {
        eprintln!("skipped: this user can write into a read-only folder");
        return;
    };
    fails(d, &["revert", "HEAD"]);
    assert_eq!(branch(d, "main"), before, "the branch moved");
    drop(held);
    write(d, "m.txt", "unsaved edit\n");
    ok(d, &["revert", "--abort"]);
    assert_eq!(read(d, "a.txt"), "a2 longer\n");
    assert_eq!(read(d, "locked/h.txt"), "h2 longer\n");
    assert_eq!(read(d, "m.txt"), "unsaved edit\n");
    assert_eq!(branch(d, "main"), before);
}

#[test]
fn cherry_pick_abort_moves_a_detached_head_back() {
    let t = clashing_repo();
    let d = t.path();
    let start = branch(d, "main");
    write(d, ".takewhale/HEAD", &start);
    fails(d, &["cherry-pick", "feature"]);
    // HEAD moved during the stop.
    write(d, ".takewhale/HEAD", &branch(d, "feature"));
    ok(d, &["cherry-pick", "--abort"]);
    assert_eq!(read(d, ".takewhale/HEAD").trim(), start.trim());
    assert_eq!(read(d, "c.txt"), "main line\n");
}

/// Their side also changes `t.txt` cleanly. "Exclude all" (`reset .`) during
/// the stop takes it out of the index; abandoning must still put it back.
fn excluded_then_abandoned(command: &str) {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    commit(d, &[("c.txt", "base\n"), ("t.txt", "base\n")], "base");
    ok(d, &["branch", "create", "feature"]);
    ok(d, &["branch", "switch", "feature"]);
    commit(
        d,
        &[("c.txt", "feature line\n"), ("t.txt", "theirs\n")],
        "feature",
    );
    ok(d, &["branch", "switch", "main"]);
    commit(d, &[("c.txt", "main line\n")], "main");
    let tip = branch(d, "main");

    fails(d, &[command, "feature"]);
    assert_eq!(
        read(d, "t.txt"),
        "theirs\n",
        "fixture: the clean change is on disk"
    );
    ok(d, &["reset", "."]);
    ok(d, &[command, "--abort"]);

    assert_eq!(
        read(d, "t.txt"),
        "base\n",
        "their clean change stayed after abandon"
    );
    assert_eq!(read(d, "c.txt"), "main line\n");
    assert_eq!(branch(d, "main"), tip);
}

#[test]
fn merge_abort_after_exclude_all_puts_their_changes_back() {
    excluded_then_abandoned("merge");
}

#[test]
fn cherry_pick_abort_after_exclude_all_puts_their_changes_back() {
    excluded_then_abandoned("cherry-pick");
}

/// A run of two where the first finishes and the second is refused without a
/// clash leaves no stop behind: nothing is in progress.
#[test]
fn revert_refused_second_revert_leaves_no_state() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    ok(d, &["init", "-q"]);
    commit(d, &[("a.txt", "base\n")], "base");
    commit(d, &[("a.txt", "one\n")], "one");
    let one = branch(d, "main").trim().to_string();

    fails(d, &["revert", &one, &one]);

    assert_eq!(read(d, "a.txt"), "base\n", "fixture: the first revert ran");
    assert!(
        !d.join(".takewhale/REVERT_STATE").exists(),
        "a refused run left a revert in progress"
    );
}
