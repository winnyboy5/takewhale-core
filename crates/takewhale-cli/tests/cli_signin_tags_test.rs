// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! P2 findings X5 (tag sidecar names from the server), X6 (signed tag under
//! another name), G8 (escrow 401/403), G10 (sign-in not saved).

#![allow(clippy::unwrap_used)]

use assert_cmd::Command;
use axum::Router;
use axum::http::StatusCode;
use axum::routing::get;
use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use takewhale_versioning::{ObjectDatabase, Oid, Ref, RefDatabase, Tag};
use tempfile::TempDir;
use tokio::net::TcpListener;

/// `home` also pins HOME, so no test reads the developer's own settings.
fn takewhale(dir: &Path) -> Command {
    let mut c = Command::cargo_bin("takewhale").unwrap();
    c.current_dir(dir)
        .env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .env("TAKEWHALE_NO_KEYRING", "1")
        .env("HOME", dir)
        .env("USERPROFILE", dir)
        .env_remove("TAKEWHALE_TOKEN")
        .env_remove("TAKEWHALE_API_KEY")
        .env_remove("TAKEWHALE_SIGN")
        .env_remove("TAKEWHALE_SIGN_KEY")
        .env_remove("TAKEWHALE_ENCRYPTION_KEYFILE");
    c
}

/// Exit success and everything printed.
fn run(mut c: Command) -> (bool, String) {
    let out = c.output().unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let mut c = takewhale(dir);
    c.args(args);
    let (success, text) = run(c);
    assert!(success, "{args:?}: {text}");
    text
}

/// The `--machine` envelope of a command.
fn envelope(mut c: Command) -> Value {
    let out = c.output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout).into_owned();
    serde_json::from_str(text.trim())
        .unwrap_or_else(|e| panic!("{e}: {text} {}", String::from_utf8_lossy(&out.stderr)))
}

fn repo_with_file() -> TempDir {
    let repo = TempDir::new().unwrap();
    ok(repo.path(), &["init", "-q"]);
    fs::write(repo.path().join("a.txt"), b"one\n").unwrap();
    ok(repo.path(), &["add", "a.txt"]);
    ok(repo.path(), &["commit", "-m", "first"]);
    repo
}

async fn serve(app: Router) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    base
}

fn refs_route(refs: Value) -> Router {
    let body = json!({ "refs": refs, "capabilities": [], "protocol_version": 1 }).to_string();
    let answer = move || {
        let body = body.clone();
        async move { ([("content-type", "application/json")], body) }
    };
    Router::new().route("/r/info/refs", get(answer))
}

fn find(dir: &Path, suffix: &str, out: &mut Vec<PathBuf>) {
    for entry in fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            find(&path, suffix, out);
        } else if path.to_string_lossy().ends_with(suffix) {
            out.push(path);
        }
    }
}

// ---- X5 ----

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_tag_meta_name_from_the_server_writes_no_file() {
    let repo = repo_with_file();
    // An object the repository already has, so nothing needs downloading.
    let head = RefDatabase::new(repo.path().join(".takewhale"))
        .resolve("HEAD")
        .await
        .unwrap()
        .to_hex();
    let base = serve(refs_route(json!([
        { "name": "refs/tag-meta/../../../escaped", "oid": head, "target": null },
        { "name": "refs/tag-meta/plain", "oid": head, "target": null },
    ])))
    .await;
    ok(
        repo.path(),
        &["remote", "add", "origin", &format!("{base}/r")],
    );

    ok(repo.path(), &["fetch"]);

    let mut written = Vec::new();
    find(repo.path(), ".meta", &mut written);
    assert!(written.is_empty(), "written from server names: {written:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn annotated_tags_arrive_by_clone_and_fetch() {
    let server = TempDir::new().unwrap();
    fs::create_dir_all(server.path().join("r")).unwrap();
    let state = takewhale_server::AppState::new(server.path().to_path_buf());
    let base = serve(takewhale_server::create_router(Arc::new(state))).await;
    let url = format!("{base}/r");
    let source = repo_with_file();
    ok(source.path(), &["remote", "add", "origin", &url]);
    ok(
        source.path(),
        &["tag", "create", "v1", "-m", "first release"],
    );
    // A sidecar an older version left behind stays where it is.
    fs::write(source.path().join(".takewhale/refs/tags/v1.meta"), b"{}").unwrap();
    ok(source.path(), &["push", "-u", "origin"]);
    ok(source.path(), &["push", "origin", "--tags"]);
    let mut sent = Vec::new();
    find(server.path(), "", &mut sent);
    sent.retain(|p| p.to_string_lossy().contains("tag-meta"));
    assert!(sent.is_empty(), "tag metadata sent: {sent:?}");

    let parent = TempDir::new().unwrap();
    ok(parent.path(), &["clone", &url, "copy"]);
    let copy = parent.path().join("copy");
    let out = ok(&copy, &["tag", "verify", "v1", "--verbose"]);
    assert!(out.contains("(annotated)"), "{out}");

    ok(
        source.path(),
        &["tag", "create", "v2", "-m", "second release"],
    );
    ok(source.path(), &["push", "origin", "--tags"]);
    ok(&copy, &["fetch"]);
    let out = ok(&copy, &["tag", "verify", "v2", "--verbose"]);
    assert!(out.contains("(annotated)"), "{out}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_branch_or_tag_name_that_is_no_ref_name_is_skipped() {
    let repo = repo_with_file();
    let refdb = RefDatabase::new(repo.path().join(".takewhale"));
    let head = refdb.resolve("HEAD").await.unwrap().to_hex();
    let base = serve(refs_route(json!([
        { "name": "refs/tags/bad.meta", "oid": head, "target": null },
        { "name": "refs/tags/../../escape", "oid": head, "target": null },
        { "name": "refs/heads/bad.meta", "oid": head, "target": null },
        { "name": "refs/tags/good", "oid": head, "target": null },
        { "name": "refs/heads/fine", "oid": head, "target": null },
    ])))
    .await;
    ok(
        repo.path(),
        &["remote", "add", "origin", &format!("{base}/r")],
    );

    let out = ok(repo.path(), &["fetch"]);

    assert!(out.contains("bad.meta"), "no warning: {out}");
    let mut written = Vec::new();
    find(repo.path(), ".meta", &mut written);
    assert!(written.is_empty(), "written: {written:?}");
    assert!(refdb.exists("refs/tags/good").await.unwrap());
    assert!(refdb.exists("refs/remotes/origin/fine").await.unwrap());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn pull_skips_a_branch_name_that_is_no_ref_name() {
    let repo = repo_with_file();
    let refdb = RefDatabase::new(repo.path().join(".takewhale"));
    let head = refdb.resolve("HEAD").await.unwrap().to_hex();
    let base = serve(refs_route(json!([
        { "name": "refs/heads/main", "oid": head, "target": null },
        { "name": "refs/heads/bad\u{1b}.meta", "oid": head, "target": null },
        { "name": "refs/heads/fine", "oid": head, "target": null },
    ])))
    .await;
    ok(
        repo.path(),
        &["remote", "add", "origin", &format!("{base}/r")],
    );

    let out = ok(repo.path(), &["pull"]);

    assert!(out.contains("bad.meta"), "no warning: {out}");
    assert!(
        !out.contains('\u{1b}'),
        "control character printed: {out:?}"
    );
    let mut written = Vec::new();
    find(repo.path(), ".meta", &mut written);
    assert!(written.is_empty(), "written: {written:?}");
    assert!(refdb.exists("refs/remotes/origin/fine").await.unwrap());
}

/// A trailing dot names a file of its own only outside Windows.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn prune_keeps_the_tracking_ref_of_a_refused_name() {
    let repo = repo_with_file();
    let refdb = RefDatabase::new(repo.path().join(".takewhale"));
    let head = refdb.resolve("HEAD").await.unwrap().to_hex();
    let base = serve(refs_route(json!([
        { "name": "refs/heads/main", "oid": head, "target": null },
        { "name": "refs/heads/old.", "oid": head, "target": null },
    ])))
    .await;
    ok(
        repo.path(),
        &["remote", "add", "origin", &format!("{base}/r")],
    );
    let tracking = repo.path().join(".takewhale/refs/remotes/origin");
    fs::create_dir_all(&tracking).unwrap();
    let main = repo.path().join(".takewhale/refs/heads/main");
    // Already fetched: this server lists branches but has no objects to send.
    fs::copy(&main, tracking.join("main")).unwrap();
    fs::copy(&main, tracking.join("old.")).unwrap();
    fs::copy(&main, tracking.join("gone")).unwrap();

    ok(repo.path(), &["fetch", "--prune"]);

    assert!(tracking.join("old.").exists(), "a refused name was pruned");
    assert!(!tracking.join("gone").exists());
}

// ---- X6 ----

fn copy_tag_ref(repo: &Path, from: &str, to: &str) {
    let tags = repo.join(".takewhale").join("refs").join("tags");
    fs::copy(tags.join(from), tags.join(to)).unwrap();
}

#[test]
fn verify_refuses_a_signed_tag_under_another_name() {
    use ssh_key::{Algorithm, PrivateKey, rand_core::OsRng};
    let repo = repo_with_file();
    let dir = repo.path();
    let keys = TempDir::new().unwrap();
    let key = keys.path().join("id_ed25519");
    let pem = PrivateKey::random(&mut OsRng, Algorithm::Ed25519)
        .unwrap()
        .to_openssh(ssh_key::LineEnding::LF)
        .unwrap();
    fs::write(&key, pem.as_bytes()).unwrap();
    let mut sign = takewhale(dir);
    sign.args(["tag", "create", "v1", "-m", "release"])
        .env("TAKEWHALE_SIGN", "1")
        .env("TAKEWHALE_SIGN_KEY", &key);
    let (success, text) = run(sign);
    assert!(success, "{text}");
    copy_tag_ref(dir, "v1", "v9");

    let out = ok(dir, &["tag", "verify", "v1"]);
    assert!(out.contains("valid signature"), "{out}");

    let mut c = takewhale(dir);
    c.args(["tag", "verify", "v9"]);
    let (success, text) = run(c);
    assert!(!success, "{text}");
    assert!(text.contains("'v1'"), "{text}");

    let mut c = takewhale(dir);
    c.args(["--machine", "tag", "verify", "v9"]);
    let report = envelope(c);
    assert_eq!(report["ok"], false, "{report}");
    assert!(report.to_string().contains("'v1'"), "{report}");
}

#[test]
fn verify_accepts_an_unsigned_alias_of_a_tag() {
    let repo = repo_with_file();
    ok(repo.path(), &["tag", "create", "v1", "-m", "release"]);
    ok(repo.path(), &["tag", "create", "v2", "v1"]);
    ok(repo.path(), &["tag", "verify", "v2"]);
}

/// A forged tag is called invalid, not "the signed tag under another name".
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_checks_the_signature_before_the_name() {
    use ssh_key::{Algorithm, PrivateKey, rand_core::OsRng};
    let repo = repo_with_file();
    let dir = repo.path();
    let keys = TempDir::new().unwrap();
    let key = keys.path().join("id_ed25519");
    let pem = PrivateKey::random(&mut OsRng, Algorithm::Ed25519)
        .unwrap()
        .to_openssh(ssh_key::LineEnding::LF)
        .unwrap();
    fs::write(&key, pem.as_bytes()).unwrap();
    let mut sign = takewhale(dir);
    sign.args(["tag", "create", "v1", "-m", "release"])
        .env("TAKEWHALE_SIGN", "1")
        .env("TAKEWHALE_SIGN_KEY", &key);
    let (success, text) = run(sign);
    assert!(success, "{text}");

    let refdb = RefDatabase::new(dir.join(".takewhale"));
    let odb = ObjectDatabase::with_smart_compression(
        takewhale_cli::repo::create_storage_backend(dir)
            .await
            .unwrap(),
        100,
    );
    let oid = refdb.read("refs/tags/v1").await.unwrap().oid.unwrap();
    let mut tag = Tag::deserialize(&odb.read(&oid).await.unwrap()).unwrap();
    tag.message = "forged".to_string();
    let forged = tag.write(&odb).await.unwrap();
    refdb
        .write(&Ref::new_direct("refs/tags/v9".to_string(), forged))
        .await
        .unwrap();

    let mut c = takewhale(dir);
    c.args(["tag", "verify", "v9"]);
    let (success, text) = run(c);
    assert!(!success, "{text}");
    assert!(text.contains("INVALID signature"), "{text}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn verify_fails_when_the_tag_object_is_missing() {
    let repo = repo_with_file();
    RefDatabase::new(repo.path().join(".takewhale"))
        .write(&Ref::new_direct(
            "refs/tags/ghost".to_string(),
            Oid::from_hex(&"ab".repeat(32)).unwrap(),
        ))
        .await
        .unwrap();

    let mut c = takewhale(repo.path());
    c.args(["tag", "verify", "ghost"]);
    let (success, text) = run(c);
    assert!(!success, "{text}");
    assert!(text.contains("cannot be verified"), "{text}");

    let mut c = takewhale(repo.path());
    c.args(["--machine", "tag", "verify", "ghost"]);
    let report = envelope(c);
    assert_eq!(report["ok"], false, "{report}");
}

// ---- G8 ----

/// A keyed repository whose remote answers the key request as `app` says.
async fn keyed_push(app: Router) -> Value {
    let keys = TempDir::new().unwrap();
    let keyfile = keys.path().join("master.key");
    fs::write(&keyfile, "11".repeat(32)).unwrap();
    let base = serve(app).await;
    let repo = TempDir::new().unwrap();
    let dir = repo.path();
    ok(dir, &["init", "-q"]);
    let keyed = |args: &[&str]| {
        let mut c = takewhale(dir);
        c.args(args).env("TAKEWHALE_ENCRYPTION_KEYFILE", &keyfile);
        c
    };
    fs::write(dir.join("a.txt"), b"one\n").unwrap();
    for args in [
        &["key", "init"][..],
        &["add", "a.txt"],
        &["commit", "-m", "first"],
    ] {
        let (success, text) = run(keyed(args));
        assert!(success, "{args:?}: {text}");
    }
    ok(dir, &["remote", "add", "origin", &format!("{base}/r")]);
    envelope(keyed(&["--machine", "push"]))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_refused_key_request_says_sign_in() {
    for (status, code) in [
        (StatusCode::UNAUTHORIZED, "not_signed_in"),
        (StatusCode::FORBIDDEN, "no_access"),
    ] {
        // Asking for the key is refused.
        let app =
            refs_route(json!([])).route("/r/encryption-key", get(move || async move { status }));
        let report = keyed_push(app).await;
        assert_eq!(report["error"]["code"], code, "GET {status}: {report}");

        // No key yet, and handing one over is refused.
        let app = refs_route(json!([])).route(
            "/r/encryption-key",
            get(|| async { StatusCode::NOT_FOUND }).put(move || async move { status }),
        );
        let report = keyed_push(app).await;
        assert_eq!(report["error"]["code"], code, "PUT {status}: {report}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_project_with_plain_data_is_not_called_rekeyed() {
    let app = refs_route(json!([])).route(
        "/r/encryption-key",
        get(|| async { StatusCode::NOT_FOUND }).put(|| async {
            (
                StatusCode::CONFLICT,
                "the project holds unencrypted data; only an empty project can take a key",
            )
        }),
    );
    let report = keyed_push(app).await.to_string();
    assert!(report.contains("holds unencrypted data"), "{report}");
    assert!(!report.contains("re-keyed"), "{report}");
    assert!(!report.contains("DIFFERENT"), "{report}");
}

// ---- G10 ----

#[test]
fn login_says_when_saving_is_switched_off() {
    let dir = TempDir::new().unwrap();
    let out = ok(
        dir.path(),
        &[
            "auth",
            "login",
            "--server",
            "http://127.0.0.1:9",
            "--token",
            "abc",
        ],
    );
    assert!(out.contains("not saved"), "{out}");
    assert!(!out.contains("Stored"), "{out}");
}

/// Inside a repository the remote's own save path answers; with a token in the
/// environment it stores nothing.
#[test]
fn login_in_a_repository_says_when_nothing_was_saved() {
    let repo = repo_with_file();
    ok(
        repo.path(),
        &["remote", "add", "origin", "http://127.0.0.1:9/r"],
    );
    let mut c = takewhale(repo.path());
    c.args([
        "auth",
        "login",
        "--server",
        "http://127.0.0.1:9",
        "--token",
        "abc",
    ])
    .env_remove("TAKEWHALE_NO_KEYRING")
    .env("TAKEWHALE_TOKEN", "from-env");
    let (success, out) = run(c);
    assert!(success, "{out}");
    assert!(out.contains("not saved"), "{out}");
}

#[test]
fn logout_with_saving_switched_off_says_nothing_is_saved() {
    let dir = TempDir::new().unwrap();
    let out = ok(
        dir.path(),
        &["auth", "logout", "--server", "http://127.0.0.1:9"],
    );
    assert!(out.contains("Nothing is saved on this computer"), "{out}");
}

/// Windows refuses a credential over 2560 bytes, so the real keychain fails
/// here and nothing is stored in it.
#[cfg(windows)]
mod keychain_refuses {
    use super::*;
    use axum::routing::post;

    fn long_token() -> String {
        "a".repeat(4000)
    }

    fn with_keychain(dir: &Path, args: &[&str]) -> Command {
        let mut c = takewhale(dir);
        c.args(args).env_remove("TAKEWHALE_NO_KEYRING");
        c
    }

    async fn auth_server() -> String {
        let body = json!({
            "user": {
                "id": "1", "username": "mira", "email": "m@x.io",
                "role": "Write", "permissions": []
            },
            "tokens": {
                "access_token": long_token(), "refresh_token": "r", "expires_in": 60
            }
        })
        .to_string();
        let answer = move || {
            let body = body.clone();
            async move { ([("content-type", "application/json")], body) }
        };
        serve(
            Router::new()
                .route("/auth/login", post(answer.clone()))
                .route("/auth/register", post(answer)),
        )
        .await
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn in_a_terminal_it_warns_and_succeeds() {
        let dir = TempDir::new().unwrap();
        let base = auth_server().await;
        let token = long_token();
        let (success, out) = run(with_keychain(
            dir.path(),
            &["auth", "login", "--server", &base, "--token", &token],
        ));
        assert!(success, "{out}");
        assert!(out.contains("not saved"), "{out}");
    }

    /// Removes the keychain entry of the test server's origin, also on a panic.
    struct KeychainEntry(keyring::Entry);

    impl Drop for KeychainEntry {
        fn drop(&mut self) {
            let _ = self.0.delete_credential();
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn an_older_sign_in_is_named_when_the_new_one_is_not_saved() {
        let dir = TempDir::new().unwrap();
        let base = auth_server().await;
        let entry = KeychainEntry(keyring::Entry::new("takewhale", &base).unwrap());
        entry.0.set_password("bearer:old").unwrap();
        let token = long_token();
        let (success, out) = run(with_keychain(
            dir.path(),
            &["auth", "login", "--server", &base, "--token", &token],
        ));
        assert!(success, "{out}");
        assert!(out.contains("earlier sign-in"), "{out}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_partly_refused_sign_out_says_how_many_were_removed() {
        let repo = repo_with_file();
        let base = serve(Router::new()).await;
        let entry = KeychainEntry(keyring::Entry::new("takewhale", &base).unwrap());
        entry.0.set_password("bearer:old").unwrap();
        let refused = format!("http://{}.example/r", "a".repeat(600));
        ok(
            repo.path(),
            &["remote", "add", "origin", &format!("{base}/r")],
        );
        ok(repo.path(), &["remote", "add", "other", &refused]);
        let (success, out) = run(with_keychain(repo.path(), &["auth", "logout", "--all"]));
        assert!(!success, "{out}");
        assert!(out.contains("1 stored sign-in(s) removed"), "{out}");
    }

    /// An account name over Windows' 513 characters: the keychain answers
    /// with an error that is not "no such entry".
    #[test]
    fn a_sign_out_the_keychain_refuses_is_not_called_signed_out() {
        let dir = TempDir::new().unwrap();
        let server = format!("http://{}.example", "a".repeat(600));
        let (success, out) = run(with_keychain(
            dir.path(),
            &["auth", "logout", "--server", &server],
        ));
        assert!(!success, "{out}");

        let report = envelope(with_keychain(
            dir.path(),
            &["--machine", "auth", "logout", "--server", &server],
        ));
        assert_eq!(report["error"]["code"], "keychain_unavailable", "{report}");
    }

    #[test]
    fn unsetting_a_token_the_keychain_keeps_is_an_error() {
        let repo = repo_with_file();
        let server = format!("http://{}.example/r", "a".repeat(600));
        ok(repo.path(), &["remote", "add", "origin", &server]);
        let report = envelope(with_keychain(
            repo.path(),
            &["--machine", "config", "unset", "remotes.origin.token"],
        ));
        assert_eq!(report["error"]["code"], "keychain_unavailable", "{report}");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn for_the_app_sign_in_and_register_fail_with_their_own_codes() {
        let dir = TempDir::new().unwrap();
        let base = auth_server().await;
        for (args, code) in [
            (&["login", "--username", "mira"][..], "keychain_unavailable"),
            (
                &["register", "--username", "mira", "--email", "m@x.io"],
                "account_created_not_saved",
            ),
        ] {
            let mut c = with_keychain(dir.path(), &["--machine", "--secret-stdin", "auth"]);
            c.args(args)
                .args(["--server", &base])
                .write_stdin("a-long-password-1\n");
            let report = envelope(c);
            assert_eq!(report["error"]["code"], code, "{report}");
        }
    }
}
