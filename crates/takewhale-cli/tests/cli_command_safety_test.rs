// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Commands must not destroy or hide things: dry runs write nothing, download
//! keeps existing files, branch names that differ in capitals, damaged and
//! unreadable files. Full-review findings G1-G4, C1, G13, G16.

#![allow(clippy::unwrap_used)]

use assert_cmd::Command;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tempfile::TempDir;
use tokio::net::TcpListener;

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

fn repo_with_file() -> TempDir {
    let repo = TempDir::new().unwrap();
    ok(repo.path(), &["init", "-q"]);
    commit_file(repo.path(), "a.txt", b"one\n");
    repo
}

/// Every file and folder under `root`, with each file's bytes.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, Option<Vec<u8>>>) {
        for entry in fs::read_dir(dir).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                // The server writes its bitmap cache in the background, so
                // files there may vanish while being read.
                if path.ends_with("bitmaps") {
                    continue;
                }
                out.insert(path.clone(), None);
                walk(&path, out);
            } else {
                out.insert(path.clone(), Some(fs::read(&path).unwrap()));
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(root, &mut out);
    out
}

/// A picture of the server folder once its background work is over.
fn server_snapshot(root: &Path) -> BTreeMap<PathBuf, Option<Vec<u8>>> {
    // A file or folder may vanish during the walk.
    fn has_pending(dir: &Path) -> bool {
        fs::read_dir(dir).is_ok_and(|entries| {
            entries.flatten().any(|entry| {
                let path = entry.path();
                path.extension().is_some_and(|e| e == "pending") || has_pending(&path)
            })
        })
    }
    // A push is answered before the server has checked the pack; the
    // `.pending` file stays until it has.
    let start = Instant::now();
    while has_pending(root) {
        assert!(
            start.elapsed() < Duration::from_secs(30),
            "a .pending file is still under {root:?} after 30 s"
        );
        std::thread::sleep(Duration::from_millis(50));
    }
    snapshot(root)
}

/// Names what changed instead of dumping file contents.
fn assert_unchanged(root: &Path, before: &BTreeMap<PathBuf, Option<Vec<u8>>>) {
    assert_same(before, &snapshot(root));
}

fn assert_same(
    before: &BTreeMap<PathBuf, Option<Vec<u8>>>,
    after: &BTreeMap<PathBuf, Option<Vec<u8>>>,
) {
    let changed: Vec<_> = before
        .keys()
        .chain(after.keys())
        .filter(|p| before.get(*p) != after.get(*p))
        .collect();
    assert!(changed.is_empty(), "changed: {changed:?}");
}

/// Pseudo-random bytes, so a large file stays large on disk.
fn noise(len: usize) -> Vec<u8> {
    let mut x: u64 = 0x2545_F491_4F6C_DD1D;
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

async fn serve(state: takewhale_server::AppState) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let app = takewhale_server::create_router(Arc::new(state));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

/// A server with an empty repository `r`, and a local repository pointing at it.
async fn with_remote() -> (TempDir, TempDir, String) {
    let server = TempDir::new().unwrap();
    fs::create_dir_all(server.path().join("r")).unwrap();
    let base = serve(takewhale_server::AppState::new(server.path().to_path_buf())).await;
    let repo = repo_with_file();
    let url = format!("{base}/r");
    ok(repo.path(), &["remote", "add", "origin", &url]);
    (server, repo, url)
}

// ---- G1: --dry-run writes nothing ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn push_delete_dry_run_keeps_the_remote_branch() {
    let (server, repo, _) = with_remote().await;
    ok(repo.path(), &["push"]);
    ok(repo.path(), &["branch", "create", "feature"]);
    ok(repo.path(), &["push", "-u", "origin", "feature"]);
    let (local, remote) = (snapshot(repo.path()), server_snapshot(server.path()));

    let out = ok(
        repo.path(),
        &["push", "--delete", "--dry-run", "origin", "feature"],
    );

    assert!(out.contains("Would delete"), "{out}");
    assert_unchanged(repo.path(), &local);
    assert_same(&remote, &server_snapshot(server.path()));
}

/// Removes the keychain entry of the test server's origin, also on a panic.
#[cfg(windows)]
struct KeychainEntry(keyring::Entry);

#[cfg(windows)]
impl Drop for KeychainEntry {
    fn drop(&mut self) {
        let _ = self.0.delete_credential();
    }
}

/// Windows only: Linux CI has no keychain.
#[cfg(windows)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn dry_runs_do_not_store_the_sign_in() {
    let (_server, repo, url) = with_remote().await;
    ok(repo.path(), &["push"]);
    ok(repo.path(), &["branch", "create", "feature"]);
    ok(repo.path(), &["push", "-u", "origin", "feature"]);
    // A token from the repository config is one a real push stores.
    let mut config = takewhale_config::Config::load(repo.path()).await.unwrap();
    config.remotes.get_mut("origin").unwrap().token = Some("test-token".to_string());
    config.save(repo.path()).unwrap();

    let origin = url.strip_suffix("/r").unwrap();
    let entry = KeychainEntry(keyring::Entry::new("takewhale", origin).unwrap());
    let stored = || entry.0.get_password().ok();
    let with_keychain = |args: &[&str]| {
        takewhale(repo.path())
            .env_remove("TAKEWHALE_NO_KEYRING")
            .env_remove("TAKEWHALE_TOKEN")
            .env_remove("TAKEWHALE_API_KEY")
            .args(args)
            .assert()
            .success();
    };
    assert_eq!(stored(), None);

    // Every offender is collected, so one failing run names them all.
    let mut offenders = Vec::new();
    for args in [
        &["push", "--delete", "--dry-run", "origin", "feature"][..],
        &["push", "--dry-run"],
        &["push", "--repair", "--dry-run"],
        &["pull", "--dry-run"],
    ] {
        with_keychain(args);
        if stored().is_some() {
            offenders.push(args.join(" "));
            entry.0.delete_credential().unwrap();
        }
    }
    assert!(offenders.is_empty(), "stored the sign-in: {offenders:?}");

    // A real push does store it, so the checks above can see an entry.
    with_keychain(&["push"]);
    assert_eq!(stored().as_deref(), Some("bearer:test-token"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn push_dry_run_does_not_escrow_the_key() {
    let keys = TempDir::new().unwrap();
    let client_key = keys.path().join("client.key");
    let server_key = keys.path().join("server.key");
    fs::write(&client_key, "11".repeat(32)).unwrap();
    fs::write(&server_key, "22".repeat(32)).unwrap();
    let master = takewhale_server::encryption::load_master_key(
        &takewhale_server::config::EncryptionConfig {
            enabled: true,
            master_key_path: Some(server_key.clone()),
        },
    )
    .unwrap();
    let server = TempDir::new().unwrap();
    fs::create_dir_all(server.path().join("r")).unwrap();
    let base = serve(
        takewhale_server::AppState::new(server.path().to_path_buf()).with_encryption_master(master),
    )
    .await;

    let repo = TempDir::new().unwrap();
    let keyed = |args: &[&str]| {
        takewhale(repo.path())
            .env("TAKEWHALE_ENCRYPTION_KEYFILE", &client_key)
            .args(args)
            .assert()
            .success();
    };
    keyed(&["init", "-q"]);
    keyed(&["key", "init"]);
    fs::write(repo.path().join("a.txt"), b"one\n").unwrap();
    keyed(&["add", "a.txt"]);
    keyed(&["commit", "-m", "one"]);
    keyed(&["remote", "add", "origin", &format!("{base}/r")]);
    let (local, remote) = (snapshot(repo.path()), server_snapshot(server.path()));

    keyed(&["push", "--dry-run"]);

    assert_unchanged(repo.path(), &local);
    // The server lays out an empty project the first time it is asked about
    // it (its settings file and LAYOUT marker). That says nothing about the
    // key; anything else written there would.
    let after = server_snapshot(server.path());
    let laid_out = |p: &Path| {
        let rel = p.strip_prefix(server.path()).unwrap();
        let rel = rel.to_string_lossy().replace('\\', "/");
        [
            "r/.takewhale",
            "r/.takewhale/config.toml",
            "r/.takewhale/r",
            "r/.takewhale/r/LAYOUT",
        ]
        .contains(&rel.as_str())
    };
    let changed: Vec<_> = remote
        .keys()
        .chain(after.keys())
        .filter(|p| remote.get(*p) != after.get(*p) && !laid_out(p))
        .collect();
    assert!(changed.is_empty(), "changed on the server: {changed:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn push_repair_dry_run_repairs_nothing() {
    let (server, repo, _) = with_remote().await;
    commit_file(repo.path(), "big.bin", &noise(6 * 1024 * 1024));
    ok(repo.path(), &["push"]);
    // Let the server finish checking the pack, so it never sees the damage.
    server_snapshot(server.path());
    damage_largest_file(server.path());
    let (local, remote) = (snapshot(repo.path()), server_snapshot(server.path()));

    ok(repo.path(), &["push", "--repair", "--dry-run"]);

    assert_unchanged(repo.path(), &local);
    assert_same(&remote, &server_snapshot(server.path()));
}

#[test]
fn commit_all_dry_run_stages_nothing() {
    let repo = repo_with_file();
    commit_file(repo.path(), "gone.txt", b"bye\n");
    fs::write(repo.path().join("a.txt"), b"two\n").unwrap();
    fs::remove_file(repo.path().join("gone.txt")).unwrap();
    let before = snapshot(repo.path());

    let out = ok(repo.path(), &["commit", "-a", "-m", "x", "--dry-run"]);

    assert_unchanged(repo.path(), &before);
    assert!(out.contains("a.txt"), "{out}");
    assert!(out.contains("deleted: gone.txt"), "{out}");
}

#[test]
fn commit_include_dry_run_stages_nothing() {
    let repo = repo_with_file();
    fs::write(repo.path().join("a.txt"), b"two\n").unwrap();
    let before = snapshot(repo.path());

    let out = ok(
        repo.path(),
        &["commit", "--include", "a.txt", "-m", "x", "--dry-run"],
    );

    assert_unchanged(repo.path(), &before);
    assert!(out.contains("a.txt"), "{out}");
}

// ---- G3: only a branch has a remote-tracking entry ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn deleting_a_remote_tag_keeps_the_local_tag() {
    let (_server, repo, _) = with_remote().await;
    ok(repo.path(), &["tag", "create", "v1"]);
    ok(repo.path(), &["push", "--tags"]);

    ok(repo.path(), &["push", "--delete", "origin", "refs/tags/v1"]);

    assert!(repo.path().join(".takewhale/refs/tags/v1").exists());
}

// ---- G2: download keeps what is there ----

#[test]
fn local_download_refuses_an_existing_file() {
    let repo = repo_with_file();
    fs::write(repo.path().join("a.txt"), b"my unsaved work\n").unwrap();

    let out = fails(repo.path(), &["download", "a.txt"]);

    assert!(out.contains("a.txt") && out.contains("--force"), "{out}");
    assert_eq!(
        fs::read(repo.path().join("a.txt")).unwrap(),
        b"my unsaved work\n"
    );
    ok(repo.path(), &["download", "a.txt", "--force"]);
    assert_eq!(fs::read(repo.path().join("a.txt")).unwrap(), b"one\n");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn remote_download_keeps_the_existing_file_unless_forced() {
    let (_server, repo, url) = with_remote().await;
    ok(repo.path(), &["push"]);
    let out_dir = TempDir::new().unwrap();
    let kept = out_dir.path().join("kept.txt");
    fs::write(&kept, b"mine\n").unwrap();
    let file = format!("{url}/a.txt");
    let missing = format!("{url}/no-such.txt");
    let only_the_target = || fs::read_dir(out_dir.path()).unwrap().count() == 1;

    let refused = fails(
        out_dir.path(),
        &["--machine", "download", &file, "-o", "kept.txt"],
    );
    assert!(refused.contains(r#""file_exists""#), "{refused}");

    // Success path: not replaced.
    fails(out_dir.path(), &["download", &file, "-o", "kept.txt"]);
    assert_eq!(fs::read(&kept).unwrap(), b"mine\n");

    // Failure path: not deleted, with or without --force.
    fails(out_dir.path(), &["download", &missing, "-o", "kept.txt"]);
    fails(
        out_dir.path(),
        &["download", &missing, "-o", "kept.txt", "--force"],
    );
    assert_eq!(fs::read(&kept).unwrap(), b"mine\n");
    assert!(only_the_target(), "a temporary file was left behind");

    ok(
        out_dir.path(),
        &["download", &file, "-o", "kept.txt", "--force"],
    );
    assert_eq!(fs::read(&kept).unwrap(), b"one\n");
    assert!(only_the_target(), "a temporary file was left behind");
}

// ---- G4: only an absent branch starts a history ----

#[test]
fn commit_refuses_an_empty_branch_file() {
    let repo = repo_with_file();
    fs::write(repo.path().join(".takewhale/refs/heads/main"), b"").unwrap();
    fs::write(repo.path().join("a.txt"), b"two\n").unwrap();

    let out = fails(repo.path(), &["commit", "-a", "-m", "x"]);

    assert!(out.contains("refs/heads/main"), "{out}");
    let branch = fs::read(repo.path().join(".takewhale/refs/heads/main")).unwrap();
    assert!(branch.is_empty(), "a new history was started");
}

/// Guard: passes on the old code too.
#[test]
fn first_commit_on_a_new_repository_works() {
    repo_with_file();
}

// ---- C1: capitals ----

/// Windows and macOS: both spellings open the same file.
fn ignores_case(repo: &Path) -> bool {
    repo.join(".takewhale/refs/heads/MAIN").exists()
}

fn branch_names(repo: &Path) -> Vec<String> {
    let mut names: Vec<String> = fs::read_dir(repo.join(".takewhale/refs/heads"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    names
}

#[test]
fn renaming_only_the_capitals_keeps_the_branch() {
    let repo = repo_with_file();
    ok(repo.path(), &["branch", "create", "feature"]);

    ok(
        repo.path(),
        &["branch", "rename", "feature", "Feature", "--force"],
    );
    assert_eq!(branch_names(repo.path()), ["Feature", "main"]);

    // The current branch: HEAD follows.
    ok(repo.path(), &["branch", "rename", "main", "Main"]);
    assert_eq!(branch_names(repo.path()), ["Feature", "Main"]);
    commit_file(repo.path(), "b.txt", b"b\n");
    assert_eq!(branch_names(repo.path()), ["Feature", "Main"]);
}

#[test]
fn renaming_the_capitals_of_a_folder() {
    let repo = repo_with_file();
    let folders = || branch_names(repo.path());
    let inside = |folder: &str| -> Vec<String> {
        fs::read_dir(repo.path().join(".takewhale/refs/heads").join(folder))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect()
    };
    if !ignores_case(repo.path()) {
        return;
    }
    ok(repo.path(), &["branch", "create", "Feature/x"]);

    // Alone in its folder: the folder is respelled too.
    ok(repo.path(), &["branch", "rename", "Feature/x", "feature/x"]);
    assert_eq!(folders(), ["feature", "main"]);
    assert_eq!(inside("feature"), ["x"]);

    // Shared folder: refused, nothing changed.
    ok(repo.path(), &["branch", "create", "feature/y"]);
    let before = snapshot(repo.path());
    let out = fails(repo.path(), &["branch", "rename", "feature/x", "Feature/x"]);
    assert!(out.contains("feature/y"), "{out}");
    assert_unchanged(repo.path(), &before);
}

#[test]
fn deleting_the_current_branch_in_other_capitals_is_refused() {
    let repo = repo_with_file();
    if !ignores_case(repo.path()) {
        return;
    }

    fails(repo.path(), &["branch", "delete", "MAIN", "-D"]);

    assert_eq!(branch_names(repo.path()), ["main"]);
}

// ---- G13: verify reads the content ----

fn damage_largest_file(root: &Path) {
    let (path, bytes) = snapshot(root)
        .into_iter()
        .filter_map(|(p, b)| b.map(|b| (p, b)))
        .max_by_key(|(_, b)| b.len())
        .unwrap();
    let mut bytes = bytes;
    let middle = bytes.len() / 2;
    for b in &mut bytes[middle..middle + 16] {
        *b ^= 0xff;
    }
    fs::write(path, bytes).unwrap();
}

#[test]
fn verify_commit_finds_damaged_content() {
    let repo = repo_with_file();
    commit_file(repo.path(), "big.bin", &noise(6 * 1024 * 1024));
    ok(repo.path(), &["verify", "HEAD"]);
    damage_largest_file(&repo.path().join(".takewhale"));

    let out = fails(repo.path(), &["verify", "HEAD"]);

    assert!(out.contains("big.bin"), "{out}");
    ok(repo.path(), &["verify", "HEAD", "--quick"]);
}

// ---- G16: an unreadable file is listed ----

/// Keeps `path` from being read while the returned handle lives.
#[cfg(windows)]
fn make_unreadable(path: &Path) -> fs::File {
    use std::os::windows::fs::OpenOptionsExt;
    fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(path)
        .unwrap()
}

#[cfg(unix)]
fn make_unreadable(path: &Path) -> fs::File {
    use std::os::unix::fs::PermissionsExt;
    let handle = fs::File::open(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o000)).unwrap();
    handle
}

#[test]
fn status_lists_a_file_it_cannot_read() {
    let repo = repo_with_file();
    let file = repo.path().join("a.txt");
    fs::write(&file, b"changed, and held open\n").unwrap();
    let _held = make_unreadable(&file);
    if fs::read(&file).is_ok() {
        return; // root ignores file permissions
    }

    let human = ok(repo.path(), &["status"]);
    assert!(human.contains("could not be read: a.txt"), "{human}");
    assert!(!human.contains("working tree clean"), "{human}");

    let machine = ok(repo.path(), &["--machine", "status"]);
    assert!(machine.contains(r#""unreadable":["a.txt"]"#), "{machine}");
}
