// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Prompts with no terminal (#116): each secret prompt stops with
//! "Not a terminal" and names the flag or variable to use instead, rather
//! than dialoguer's bare error. Piped stdin into `auth` keeps working.

use assert_cmd::Command;
use std::path::Path;
use tempfile::TempDir;

#[allow(deprecated)]
fn takewhale() -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_NO_KEYRING", "1")
        .env_remove("TAKEWHALE_ENCRYPTION_KEYFILE");
    c
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    takewhale()
        .args(["init", "-q"])
        .current_dir(dir.path())
        .assert()
        .success();
    dir
}

/// Run with a pipe for stdin and stderr (assert_cmd's default): the command
/// must fail, say "Not a terminal", and name `hint`.
fn refuses(dir: &Path, args: &[&str], hint: &str) {
    let out = takewhale().args(args).current_dir(dir).output().unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{args:?} must fail: {err}");
    assert!(err.contains("Not a terminal"), "{args:?}: {err}");
    assert!(err.contains(hint), "{args:?} must name {hint}: {err}");
}

#[test]
fn config_secret_names_value_and_secret_stdin() {
    let dir = repo();
    refuses(
        dir.path(),
        &["config", "set", "storage.access_key_id"],
        "--machine --secret-stdin",
    );
}

#[test]
fn key_recover_names_code_flag() {
    let dir = repo();
    refuses(dir.path(), &["key", "recover"], "--code");
}

/// Opening a repository wrapped with a passphrase: a key file cannot stand
/// in for it, so the hint names stdin only.
#[test]
fn passphrase_unlock_names_secret_stdin_only() {
    let dir = repo();
    takewhale()
        .args(["--machine", "--secret-stdin", "key", "init"])
        .current_dir(dir.path())
        .write_stdin("test passphrase\n")
        .assert()
        .success();
    std::fs::write(dir.path().join("a.txt"), "x").unwrap();
    let out = takewhale()
        .args(["add", "a.txt"])
        .current_dir(dir.path())
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{err}");
    assert!(err.contains("Not a terminal"), "{err}");
    assert!(err.contains("--machine --secret-stdin"), "{err}");
    assert!(!err.contains("TAKEWHALE_ENCRYPTION_KEYFILE"), "{err}");
}

#[test]
fn key_init_passphrase_names_keyfile_variable() {
    let dir = repo();
    refuses(dir.path(), &["key", "init"], "TAKEWHALE_ENCRYPTION_KEYFILE");
}

/// Keeps working: piped stdin still feeds `auth login`, which gets past the
/// prompts and fails only at the (closed) server.
#[test]
fn auth_login_reads_piped_stdin() {
    let dir = TempDir::new().unwrap();
    let out = takewhale()
        .args(["auth", "login", "--server", "http://127.0.0.1:9"])
        .current_dir(dir.path())
        .write_stdin("someone\nsecret\n")
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("not a terminal"), "{err}");
    assert!(!err.contains("Not a terminal"), "{err}");
}

/// A terminal on stdin with stderr redirected: `can_prompt` is false, so
/// `auth login` must refuse and name `--username` instead of reaching
/// dialoguer. Needs a pseudo-terminal, which `script` (util-linux) gives.
#[cfg(target_os = "linux")]
#[test]
fn auth_login_terminal_stdin_redirected_stderr() {
    let dir = TempDir::new().unwrap();
    let err_file = dir.path().join("err.txt");
    let cmd = format!(
        "'{}' auth login --server http://127.0.0.1:9 2>'{}' </dev/tty",
        env!("CARGO_BIN_EXE_takewhale"),
        err_file.display()
    );
    let status = std::process::Command::new("script")
        .args(["-qec", &cmd, "/dev/null"])
        .env("TAKEWHALE_NO_KEYRING", "1")
        .env_remove("TAKEWHALE_ENCRYPTION_KEYFILE")
        .current_dir(dir.path())
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .status()
        .expect("`script` (util-linux) is needed for this test");
    let err = std::fs::read_to_string(&err_file).unwrap();
    assert!(!status.success(), "{err}");
    assert!(err.contains("Not a terminal"), "{err}");
    assert!(err.contains("--username"), "{err}");
}
