// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Comprehensive CLI Remote Command Tests
//!
//! Tests for `takewhale remote` command with all subcommands and options.

use assert_cmd::Command;
use predicates::prelude::*;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

#[allow(deprecated)]
fn takewhale() -> Command {
    {
        // `commit` refuses an unconfigured identity (UX-6) instead of
        // authoring as `Unknown <unknown@localhost>`, so tests declare one
        // the way a real user would.
        let mut c = Command::cargo_bin("takewhale").unwrap();
        c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
            .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com");
        c
    }
}

fn init_repo(dir: &Path) {
    takewhale()
        .arg("init")
        .arg("-q")
        .current_dir(dir)
        .assert()
        .success();
}

#[allow(dead_code)]
fn add_and_commit(dir: &Path, name: &str, content: &str, message: &str) {
    fs::write(dir.join(name), content).unwrap();
    takewhale()
        .arg("add")
        .arg(name)
        .current_dir(dir)
        .assert()
        .success();
    takewhale()
        .arg("commit")
        .arg("-m")
        .arg(message)
        .current_dir(dir)
        .assert()
        .success();
}

// ============================================================================
// Remote Add Tests
// ============================================================================

#[test]
fn test_remote_add() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg("http://localhost:3000/test-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    // Verify remote was added
    takewhale()
        .arg("remote")
        .arg("list")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("origin"));
}

#[test]
fn test_remote_add_multiple() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg("http://localhost:3000/test-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("upstream")
        .arg("http://localhost:3000/upstream-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("backup")
        .arg("http://backup-server:3000/backup-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    // Verify all remotes exist
    takewhale()
        .arg("remote")
        .arg("list")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("origin"))
        .stdout(predicate::str::contains("upstream"))
        .stdout(predicate::str::contains("backup"));
}

// ============================================================================
// Remote List Tests
// ============================================================================

#[test]
fn test_remote_list() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg("http://localhost:3000/test-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    takewhale()
        .arg("remote")
        .arg("list")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("origin"));
}

#[test]
fn test_remote_list_verbose() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg("http://localhost:3000/test-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    takewhale()
        .arg("remote")
        .arg("list")
        .arg("-v")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("http://localhost:3000/test-repo"));
}

#[test]
fn test_remote_list_empty() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("list")
        .current_dir(temp_dir.path())
        .assert()
        .success();
}

// ============================================================================
// Remote Remove Tests
// ============================================================================

#[test]
fn test_remote_remove() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg("http://localhost:3000/test-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    takewhale()
        .arg("remote")
        .arg("remove")
        .arg("origin")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    // Verify remote is gone
    takewhale()
        .arg("remote")
        .arg("list")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("origin").not());
}

/// BUG-034: the saved sign-in is keyed by server and shared with other
/// projects and `auth login`, so `remote remove` must leave it. Opt-in: it
/// writes a real OS keychain entry (and deletes it again).
#[test]
fn test_remote_remove_keeps_the_saved_sign_in() {
    if std::env::var_os("TAKEWHALE_TEST_REAL_KEYRING").is_none() {
        eprintln!(
            "skipping: set TAKEWHALE_TEST_REAL_KEYRING=1 to run against the real OS keychain"
        );
        return;
    }
    let account = "http://127.0.0.1:9981";
    let entry = keyring::Entry::new("takewhale", account).unwrap();
    let _ = entry.delete_credential();
    entry.set_password("bearer:bug034-test-token").unwrap();

    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());
    takewhale()
        .args(["remote", "add", "origin", "http://127.0.0.1:9981/hero"])
        .env_remove("TAKEWHALE_NO_KEYRING")
        .current_dir(temp_dir.path())
        .assert()
        .success();
    takewhale()
        .args(["remote", "remove", "origin"])
        .env_remove("TAKEWHALE_NO_KEYRING")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    let kept = entry.get_password();
    let _ = entry.delete_credential();
    assert_eq!(kept.as_deref().ok(), Some("bearer:bug034-test-token"));
}

// ============================================================================
// Remote Rename Tests
// ============================================================================

#[test]
fn test_remote_rename() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg("http://localhost:3000/test-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    takewhale()
        .arg("remote")
        .arg("rename")
        .arg("origin")
        .arg("upstream")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    // Verify rename
    takewhale()
        .arg("remote")
        .arg("list")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("upstream"))
        .stdout(predicate::str::contains("origin").not());
}

// ============================================================================
// Remote Set-URL Tests
// ============================================================================

#[test]
fn test_remote_set_url() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg("http://localhost:3000/old-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    takewhale()
        .arg("remote")
        .arg("set-url")
        .arg("origin")
        .arg("http://localhost:3000/new-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    // Verify new URL
    takewhale()
        .arg("remote")
        .arg("list")
        .arg("-v")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("new-repo"));
}

// ============================================================================
// Remote Show Tests
// ============================================================================

#[test]
fn test_remote_show() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg("http://localhost:3000/test-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    takewhale()
        .arg("remote")
        .arg("show")
        .arg("origin")
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("origin"));
}

// ============================================================================
// Error Handling Tests
// ============================================================================

#[test]
fn test_remote_add_duplicate() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg("http://localhost:3000/test-repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();

    // Adding duplicate should fail
    takewhale()
        .arg("remote")
        .arg("add")
        .arg("origin")
        .arg("http://localhost:3000/other-repo")
        .current_dir(temp_dir.path())
        .assert()
        .failure();
}

/// `remote add -f` really fetches: against a dead server it now fails and
/// says so (it used to print "coming soon" and exit 0). The remote stays.
#[test]
fn test_remote_add_fetch_runs_fetch() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .args(["remote", "add", "-f", "origin", "http://127.0.0.1:1/repo"])
        .current_dir(temp_dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "remote 'origin' was added, but the fetch failed",
        ));

    takewhale()
        .args(["remote", "list"])
        .current_dir(temp_dir.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("origin"));
}

#[test]
fn test_remote_remove_nonexistent() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("remove")
        .arg("nonexistent")
        .current_dir(temp_dir.path())
        .assert()
        .failure();
}

#[test]
fn test_remote_rename_nonexistent() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("rename")
        .arg("nonexistent")
        .arg("newname")
        .current_dir(temp_dir.path())
        .assert()
        .failure();
}

#[test]
fn test_remote_set_url_nonexistent() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("set-url")
        .arg("nonexistent")
        .arg("http://localhost:3000/repo")
        .current_dir(temp_dir.path())
        .assert()
        .failure();
}

#[test]
fn test_remote_help() {
    takewhale()
        .arg("remote")
        .arg("--help")
        .assert()
        .success()
        .stdout(predicate::str::contains("remote"));
}

// ============================================================================
// URL Format Tests
// ============================================================================

#[test]
fn test_remote_add_https_url() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("secure")
        .arg("https://server.example.com/repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();
}

#[test]
fn test_remote_add_with_port() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("custom")
        .arg("http://server.example.com:8080/repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();
}

#[test]
fn test_remote_add_with_path() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());

    takewhale()
        .arg("remote")
        .arg("add")
        .arg("path-remote")
        .arg("http://server.example.com/org/team/project/repo")
        .current_dir(temp_dir.path())
        .assert()
        .success();
}

/// #215: `remote` with none says so and how to add one, without `-v`.
#[test]
fn an_empty_remote_list_says_how_to_add_one() {
    let t = TempDir::new().unwrap();
    takewhale()
        .args(["init", "-q"])
        .current_dir(t.path())
        .assert()
        .success();
    takewhale()
        .arg("remote")
        .current_dir(t.path())
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "No remotes. Add one: takewhale remote add <name> <url>",
        ));
    takewhale()
        .args(["remote", "list", "-q"])
        .current_dir(t.path())
        .assert()
        .success()
        .stdout(predicate::str::is_empty());
}

// #217 follow-up: `remote ls-tree` on an unknown remote carries the add-remote hint.
#[test]
fn test_remote_ls_tree_unknown_remote_hints_add() {
    let t = TempDir::new().unwrap();
    init_repo(t.path());
    takewhale()
        .args(["remote", "ls-tree", "nope"])
        .current_dir(t.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Add it with: takewhale remote add <name> <url>",
        ));
}

// ============================================================================
// Printed URLs carry no credential
// ============================================================================

// The `)` ends a URL in free text, so only `bare_url` hides this password.
const SECRET_URL: &str = "http://ci:made-up-pa)ss@127.0.0.1:9/repo?token=made-up-token";

/// Runs `args` and checks that the URL is named without its credentials.
fn assert_url_scrubbed(dir: &Path, args: &[&str]) {
    let out = takewhale().args(args).current_dir(dir).output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("127.0.0.1:9/repo"), "{args:?}: {text}");
    assert!(!text.contains("made-up"), "{args:?}: {text}");
}

fn repo_with_secret_remote() -> TempDir {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());
    add_and_commit(temp_dir.path(), "a.txt", "a", "a");
    takewhale()
        .args(["remote", "add", "origin", SECRET_URL])
        .current_dir(temp_dir.path())
        .assert()
        .success();
    temp_dir
}

#[test]
fn test_remote_add_hides_url_credentials() {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());
    assert_url_scrubbed(temp_dir.path(), &["remote", "add", "origin", SECRET_URL]);
}

#[test]
fn test_remote_list_hides_url_credentials() {
    let repo = repo_with_secret_remote();
    assert_url_scrubbed(repo.path(), &["remote", "list", "-v"]);
}

#[test]
fn test_remote_show_hides_url_credentials() {
    let repo = repo_with_secret_remote();
    assert_url_scrubbed(repo.path(), &["remote", "show", "origin"]);
}

#[test]
fn test_remote_show_hides_url_credentials_in_the_error() {
    let repo = repo_with_secret_remote();
    let out = takewhale()
        .args(["--machine", "remote", "show", "origin"])
        .current_dir(repo.path())
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    // The report's URLs stay raw (the desktop app needs them); its error must not.
    let error = stdout
        .split("\"error\":\"")
        .nth(1)
        .and_then(|s| s.split('"').next())
        .unwrap_or_else(|| panic!("no error in: {stdout}"));
    assert!(error.contains("127.0.0.1:9/repo"), "{error}");
    assert!(!error.contains("made-up"), "{error}");

    // Text names the whole chain, scrubbed.
    takewhale()
        .args(["remote", "show", "origin"])
        .current_dir(repo.path())
        .assert()
        .success()
        .stdout(predicate::str::contains(
            "url (http://127.0.0.1:9/repo/info/refs)",
        ));
}

#[test]
fn test_clone_of_an_unknown_scheme_hides_url_credentials() {
    let temp_dir = TempDir::new().unwrap();
    let other_scheme = SECRET_URL.replacen("http", "ssh", 1);
    assert_url_scrubbed(temp_dir.path(), &["clone", &other_scheme]);
}

#[test]
fn test_download_url_without_a_file_hides_url_credentials() {
    let temp_dir = TempDir::new().unwrap();
    assert_url_scrubbed(temp_dir.path(), &["download", SECRET_URL]);
}

// The port makes the URL unparsable, so no part of it past the scheme shows.
const BROKEN_URL: &str = "http://ci:made-up-pa)ss@127.0.0.1:bad/repo?token=made-up-token";

/// Runs `args` in a repository whose origin is [`BROKEN_URL`].
fn assert_invalid_url_hidden(args: &[&str]) {
    let temp_dir = TempDir::new().unwrap();
    init_repo(temp_dir.path());
    takewhale()
        .args(["remote", "add", "origin", BROKEN_URL])
        .current_dir(temp_dir.path())
        .assert()
        .success();
    takewhale()
        .args(args)
        .current_dir(temp_dir.path())
        .assert()
        .failure()
        .stderr(predicate::str::contains("'http://...' is not a valid URL"))
        .stderr(predicate::str::contains("made-up").not());
}

#[test]
fn test_repos_list_invalid_stored_url_hides_credentials() {
    assert_invalid_url_hidden(&["remote", "repos", "list"]);
}

#[test]
fn test_repos_list_invalid_typed_url_hides_credentials() {
    assert_invalid_url_hidden(&["remote", "repos", "list", "--server", BROKEN_URL]);
}

#[test]
fn test_logout_invalid_stored_url_hides_credentials() {
    assert_invalid_url_hidden(&["auth", "logout"]);
}

#[test]
fn test_logout_invalid_typed_url_hides_credentials() {
    assert_invalid_url_hidden(&["auth", "logout", "--server", BROKEN_URL]);
}

/// Clones `url`, which has no server behind it, and returns everything printed.
fn failed_clone(dir: &Path, url: &str) -> String {
    let out = takewhale()
        .args(["clone", url])
        .current_dir(dir)
        .output()
        .unwrap();
    assert!(!out.status.success());
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn test_clone_folder_is_not_named_after_userinfo() {
    let temp_dir = TempDir::new().unwrap();
    let text = failed_clone(temp_dir.path(), "http://ci:made-up-pw@127.0.0.1:9");
    assert!(!text.contains("made-up"), "{text}");
    assert!(
        text.contains("Could not determine repository name"),
        "{text}"
    );
}

#[test]
fn test_clone_folder_is_not_named_after_a_query() {
    let temp_dir = TempDir::new().unwrap();
    let url = "http://127.0.0.1:9/repo?token=made-up-token";
    let text = failed_clone(temp_dir.path(), url);
    assert!(!text.contains("made-up"), "{text}");
    assert!(text.contains("Cloning into 'repo'"), "{text}");
}

#[test]
fn test_clone_of_a_local_path_keeps_the_folder_name() {
    let source = TempDir::new().unwrap();
    let origin = source.path().join("source repo");
    fs::create_dir(&origin).unwrap();
    init_repo(&origin);
    add_and_commit(&origin, "a.txt", "a", "a");
    let parent = TempDir::new().unwrap();
    takewhale()
        .args(["clone", origin.to_str().unwrap()])
        .current_dir(parent.path())
        .assert()
        .success();
    assert!(parent.path().join("source repo/a.txt").exists());
}

#[test]
fn test_config_list_hides_url_credentials() {
    let repo = repo_with_secret_remote();
    takewhale()
        .args(["remote", "set-url", "--push", "origin", SECRET_URL])
        .current_dir(repo.path())
        .assert()
        .success();
    assert_url_scrubbed(repo.path(), &["config", "list"]);
    // Scripts and the desktop app read the stored value.
    for args in [
        &["config", "get", "remotes.origin.url"][..],
        &["--machine", "config", "list"][..],
    ] {
        takewhale()
            .args(args)
            .current_dir(repo.path())
            .assert()
            .success()
            .stdout(predicate::str::contains(SECRET_URL));
    }
}

#[test]
fn test_config_set_and_endpoint_hide_url_credentials() {
    let repo = repo_with_secret_remote();
    // `storage.endpoint` exists only for S3, and `config set` cannot switch backend.
    let path = repo.path().join(".takewhale/config.toml");
    let config = std::fs::read_to_string(&path).unwrap();
    let (head, storage) = config.split_once("[storage]").unwrap();
    let tail = storage.find("\n[").map_or("", |i| &storage[i..]);
    let s3 = "[storage]\nbackend = \"s3\"\nbucket = \"made-bucket\"\nregion = \"us-east-1\"\n";
    std::fs::write(&path, format!("{head}{s3}{tail}")).unwrap();
    for key in [
        "remotes.origin.url",
        "remotes.origin.fetch",
        "storage.endpoint",
    ] {
        assert_url_scrubbed(repo.path(), &["config", "set", key, SECRET_URL]);
    }
    assert_url_scrubbed(repo.path(), &["config", "list"]);
}

#[test]
fn test_remote_set_url_hides_url_credentials() {
    let repo = repo_with_secret_remote();
    assert_url_scrubbed(repo.path(), &["remote", "set-url", "origin", SECRET_URL]);
    assert_url_scrubbed(
        repo.path(),
        &["remote", "set-url", "--push", "origin", SECRET_URL],
    );
}

#[test]
fn test_fetch_verbose_hides_url_credentials() {
    let repo = repo_with_secret_remote();
    assert_url_scrubbed(repo.path(), &["fetch", "-v", "origin"]);
}

#[test]
fn test_pull_verbose_hides_url_credentials() {
    let repo = repo_with_secret_remote();
    assert_url_scrubbed(repo.path(), &["pull", "-v", "origin"]);
}

#[test]
fn test_push_verbose_hides_url_credentials() {
    let repo = repo_with_secret_remote();
    assert_url_scrubbed(repo.path(), &["push", "-v", "origin"]);
}

/// A repo with one commit, remote `origin`, its tracking branch
/// `origin/main` (and a reflog for it), and a branch `feat` tracking it.
fn repo_tracking_origin(dir: &Path) {
    init_repo(dir);
    add_and_commit(dir, "a.txt", "a", "first");
    takewhale()
        .args(["remote", "add", "origin", "http://127.0.0.1:9/repo"])
        .current_dir(dir)
        .assert()
        .success();
    let meta = dir.join(".takewhale");
    let tip = fs::read_to_string(meta.join("refs/heads/main")).unwrap();
    fs::create_dir_all(meta.join("refs/remotes/origin")).unwrap();
    fs::write(meta.join("refs/remotes/origin/main"), &tip).unwrap();
    fs::create_dir_all(meta.join("logs/refs/remotes/origin")).unwrap();
    fs::write(meta.join("logs/refs/remotes/origin/main"), "history\n").unwrap();
    takewhale()
        .args(["branch", "create", "feat", "--set-upstream", "origin/main"])
        .current_dir(dir)
        .assert()
        .success();
    assert!(config_text(dir).contains("remote = \"origin\""));
}

fn config_text(dir: &Path) -> String {
    fs::read_to_string(dir.join(".takewhale/config.toml")).unwrap()
}

/// #251: a rename moves the tracking branches, their reflogs and every
/// branch upstream to the new name.
#[test]
fn rename_moves_tracking_branches_and_upstreams() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    repo_tracking_origin(dir);
    let meta = dir.join(".takewhale");
    let tip = fs::read_to_string(meta.join("refs/heads/main")).unwrap();

    takewhale()
        .args(["remote", "rename", "origin", "other"])
        .current_dir(dir)
        .assert()
        .success();

    assert_eq!(
        fs::read_to_string(meta.join("refs/remotes/other/main")).unwrap(),
        tip
    );
    assert!(!meta.join("refs/remotes/origin").exists());
    assert_eq!(
        fs::read_to_string(meta.join("logs/refs/remotes/other/main")).unwrap(),
        "history\n"
    );
    assert!(!meta.join("logs/refs/remotes/origin").exists());
    let config = config_text(dir);
    assert!(config.contains("remote = \"other\""), "{config}");
    assert!(!config.contains("\"origin\""), "{config}");
    // The moved tracking branch resolves under the new name.
    takewhale()
        .args(["log", "-n", "1", "other/main"])
        .current_dir(dir)
        .assert()
        .success();
}

/// #251: tracking branches already under the new name are not mixed in;
/// the rename is refused and nothing changes.
#[test]
fn rename_onto_existing_tracking_branches_changes_nothing() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    repo_tracking_origin(dir);
    let meta = dir.join(".takewhale");
    fs::create_dir_all(meta.join("refs/remotes/other")).unwrap();
    let config = config_text(dir);

    takewhale()
        .args(["remote", "rename", "origin", "other"])
        .current_dir(dir)
        .assert()
        .failure()
        .stderr(predicate::str::contains("Nothing was renamed"));

    assert_eq!(config_text(dir), config);
    assert!(meta.join("refs/remotes/origin/main").exists());
    assert!(meta.join("logs/refs/remotes/origin/main").exists());
}

/// #251: a rename stopped after it moved a folder, the config still naming the
/// old remote, says how to finish it. Each mix of the two folders.
#[test]
fn an_interrupted_rename_says_how_to_finish() {
    let both = ["refs/remotes", "logs/refs/remotes"];
    for moved in [&both[..1], &both[1..], &both[..]] {
        let temp = TempDir::new().unwrap();
        let dir = temp.path();
        repo_tracking_origin(dir);
        let meta = dir.join(".takewhale");
        for root in moved {
            fs::rename(
                meta.join(root).join("origin"),
                meta.join(root).join("other"),
            )
            .unwrap();
        }
        let config = config_text(dir);
        let rename = || {
            let mut c = takewhale();
            c.args(["remote", "rename", "origin", "other"])
                .current_dir(dir);
            c
        };

        let out = rename().output().unwrap();
        let text = String::from_utf8_lossy(&out.stderr).replace('\\', "/");
        assert!(!out.status.success(), "{moved:?}: {text}");
        assert!(text.contains("interrupted"), "{moved:?}: {text}");
        assert!(text.contains("removed remote"), "{moved:?}: {text}");
        for root in both {
            let named = text.contains(&format!(".takewhale/{root}/other' back to"));
            assert_eq!(named, moved.contains(&root), "{moved:?}: {text}");
        }
        assert_eq!(config_text(dir), config);

        // Do what it says, then rename again.
        for root in moved {
            fs::rename(
                meta.join(root).join("other"),
                meta.join(root).join("origin"),
            )
            .unwrap();
        }
        rename().assert().success();
        for root in both {
            assert!(meta.join(root).join("other/main").is_file(), "{moved:?}");
        }
    }
}

/// #251: the new name becomes a folder, so a name with `/` is refused.
#[test]
fn rename_to_a_path_like_name_changes_nothing() {
    let temp = TempDir::new().unwrap();
    let dir = temp.path();
    repo_tracking_origin(dir);
    let config = config_text(dir);
    for bad in ["a/b", "../heads", "x."] {
        takewhale()
            .args(["remote", "rename", "origin", bad])
            .current_dir(dir)
            .assert()
            .failure()
            .stderr(predicate::str::contains("nothing was renamed"));
    }
    assert_eq!(config_text(dir), config);
    assert!(dir.join(".takewhale/refs/remotes/origin/main").exists());
}
