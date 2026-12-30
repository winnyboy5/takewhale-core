// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #257: a damaged piece met by `restore` says how to repair it, and following
//! that hint gives the file back.

use assert_cmd::Command;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tempfile::TempDir;
use tokio::net::TcpListener;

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

async fn start_test_server(repos_dir: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(takewhale_server::AppState::new(repos_dir));
    let app = takewhale_server::create_router(state);
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_damaged_piece_says_to_repair_and_the_repair_works() {
    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let url = format!(
        "{}/media",
        start_test_server(repos.path().to_path_buf()).await
    );

    let mut x = 77u64;
    let content: Vec<u8> = (0..12 << 20)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect();
    let src = TempDir::new().unwrap();
    run(src.path(), &["init", "-q"]);
    fs::write(src.path().join("plate.exr"), &content).unwrap();
    run(src.path(), &["add", "."]);
    run(src.path(), &["commit", "-m", "v0"]);
    run(src.path(), &["remote", "add", "origin", &url]);
    run(src.path(), &["push", "origin", "--all"]);

    let parent = TempDir::new().unwrap();
    let repo = parent.path().join("copy");
    run(parent.path(), &["clone", &url, repo.to_str().unwrap()]);
    let storage = takewhale_cli::repo::create_storage_backend(&repo)
        .await
        .unwrap();
    let chunks = storage.list_objects("chunks/").await.unwrap();
    let victim = &chunks[chunks.len() / 2];
    let mut bytes = storage.get(victim).await.unwrap();
    let mid = bytes.len() / 2;
    bytes[mid] ^= 0xff;
    storage.put(victim, &bytes).await.unwrap();
    drop(storage);
    fs::remove_file(repo.join("plate.exr")).unwrap();

    let restore = ["restore", "--yes", "--source", "HEAD", "--", "plate.exr"];
    let out = takewhale(&repo)
        .arg("--machine")
        .args(restore)
        .assert()
        .failure();
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(text.contains("takewhale fsck --repair"), "{text}");
    let out = takewhale(&repo).args(restore).assert().failure();
    let text = String::from_utf8_lossy(&out.get_output().stderr).into_owned();
    assert!(text.contains("takewhale fsck --repair"), "{text}");
    // #275: `reset --hard` writes what it can and lists the damaged file.
    let out = takewhale(&repo)
        .args(["--machine", "reset", "--hard", "--yes", "HEAD"])
        .assert()
        .failure();
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(text.contains(r#""code":"files_damaged""#), "{text}");
    assert!(text.contains("plate.exr"), "{text}");
    assert!(text.contains("takewhale fsck --repair"), "{text}");

    run(&repo, &["fsck", "--repair"]);
    run(&repo, &restore);
    assert_eq!(fs::read(repo.join("plate.exr")).unwrap(), content);
}

fn safetensors(weights: &[u8]) -> Vec<u8> {
    let header = format!(
        r#"{{"w":{{"dtype":"F32","shape":[{}],"data_offsets":[0,{}]}}}}"#,
        weights.len() / 4,
        weights.len()
    );
    let mut out = (header.len() as u64).to_le_bytes().to_vec();
    out.extend_from_slice(header.as_bytes());
    out.extend_from_slice(weights);
    out
}

fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let target = to.join(e.file_name());
        if e.path().is_dir() {
            copy_dir(&e.path(), &target);
        } else {
            fs::copy(e.path(), target).unwrap();
        }
    }
}

/// What is damaged around a piece stored as a difference.
#[derive(Clone, Copy, PartialEq)]
enum Damage {
    Payload,
    Meta,
    /// The difference is bad, and a good full copy lies under it.
    PayloadOverFullCopy,
    /// The full piece the difference rests on.
    Base,
    BaseGone,
    /// The same, and no branch on the server leads to the base any more.
    BaseGoneUnlisted,
    /// A repair cut after the `.meta` moved.
    MetaGone,
    /// The `.meta` names a base that is nowhere.
    MetaNamesNothing,
    /// The base is such a difference, so both pieces are kept and only the
    /// base is full on the server. No branch there leads to it.
    BaseNamesNothing,
    /// Full copy written, old `.meta` still there, its base gone: a repair
    /// cut between the two.
    FullCopyUnderLostBase,
    /// The `.meta` names nothing and no branch on the server leads to the
    /// piece, which the server holds as a difference.
    ServerHoldsDifference,
    /// As `MetaNamesNothing`, and the server refuses the branch download.
    DownloadFails,
}

/// A server over `repos_dir` that refuses every pack download.
async fn start_server_without_packs(repos_dir: PathBuf) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let state = Arc::new(takewhale_server::AppState::new(repos_dir));
    let app = takewhale_server::create_router(state).layer(axum::middleware::from_fn(
        |request: axum::extract::Request, next: axum::middleware::Next| async {
            if request.uri().path().ends_with("/objects/pack") {
                return axum::response::IntoResponse::into_response(
                    axum::http::StatusCode::FORBIDDEN,
                );
            }
            next.run(request).await
        },
    ));
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    format!("http://{addr}")
}

fn kept_as_is(text: &str, name: &str) -> bool {
    text.contains(name) && !text.contains("panicked")
}

/// A repository whose `v1` is stored as differences on `v0`, damaged in a
/// copy, then `fsck --repair`ed. `v0` is always on the server; `v1` only if
/// `pushed`. Without a `remote` the copy has none to ask.
async fn repair_case(damage: Damage, pushed: bool, remote: bool) {
    use takewhale_versioning::{ObjectDatabase, Oid};

    let repos = TempDir::new().unwrap();
    fs::create_dir_all(repos.path().join("media")).unwrap();
    let url = format!(
        "{}/media",
        start_test_server(repos.path().to_path_buf()).await
    );
    // Float weights with a few low bytes changed: v1 is stored as differences.
    let mut x = 0x2545_F491_4F6C_DD1Du64;
    let mut w = Vec::with_capacity(6 << 20);
    for _ in 0..(6usize << 20) / 4 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let f = ((x >> 40) as f32 / 16_777_216.0) - 0.5;
        w.extend_from_slice(&f.to_le_bytes());
    }
    let src = TempDir::new().unwrap();
    run(src.path(), &["init", "-q"]);
    let add = |w: &[u8], message: &str| {
        fs::write(src.path().join("m.safetensors"), safetensors(w)).unwrap();
        takewhale(src.path())
            .env("TAKEWHALE_TENSOR_DELTA", "1")
            .args(["add", "m.safetensors"])
            .assert()
            .success();
        run(src.path(), &["commit", "-m", message]);
    };
    add(&w, "v0");
    run(src.path(), &["remote", "add", "origin", &url]);
    run(src.path(), &["push", "origin", "--all"]);
    for i in (0..w.len() / 4).step_by(50) {
        w[i * 4] ^= 0x5a;
    }
    add(&w, "v1");
    if pushed {
        run(src.path(), &["push", "origin", "--all"]);
    }
    let content = safetensors(&w);

    let parent = TempDir::new().unwrap();
    let repo = parent.path().join("copy");
    // A copy of the author's repository: it holds the differences.
    copy_dir(src.path(), &repo);
    if !remote {
        run(&repo, &["remote", "remove", "origin"]);
    }
    let storage = takewhale_cli::repo::create_storage_backend(&repo)
        .await
        .unwrap();
    let keys = storage.list_objects("chunk-deltas/").await.unwrap();
    let meta = keys
        .iter()
        .find(|k| k.ends_with(".meta"))
        .expect("a piece is stored as a difference")
        .clone();
    let payload = meta.trim_end_matches(".meta").to_string();
    let hex = payload.trim_start_matches("chunk-deltas/").to_string();
    let base = String::from_utf8(storage.get(&meta).await.unwrap()).unwrap();
    let base = base.trim().trim_start_matches("base:").to_string();
    let difference = storage.get(&payload).await.unwrap();
    let victim = match damage {
        Damage::Meta => meta.clone(),
        Damage::Base => format!("chunks/{base}"),
        _ => payload.clone(),
    };
    if matches!(
        damage,
        Damage::PayloadOverFullCopy | Damage::FullCopyUnderLostBase
    ) {
        let full = ObjectDatabase::with_smart_compression(storage.clone(), 10)
            .get_chunk(&Oid::from_hex(&hex).unwrap())
            .await
            .unwrap();
        storage.put(&format!("chunks/{hex}"), &full).await.unwrap();
    }
    let mut bytes = storage.get(&victim).await.unwrap();
    match damage {
        Damage::MetaGone => storage.delete(&meta).await.unwrap(),
        Damage::BaseGone | Damage::BaseGoneUnlisted => {
            storage.delete(&format!("chunks/{base}")).await.unwrap();
            if damage == Damage::BaseGoneUnlisted {
                let refs = repos.path().join("media/.takewhale/refs/heads");
                fs::remove_dir_all(refs).unwrap();
            }
        }
        Damage::BaseNamesNothing => {
            storage.delete(&format!("chunks/{base}")).await.unwrap();
            let nothing = format!("base:{}", Oid::hash(b"nothing").to_hex());
            let key = format!("chunk-deltas/{base}");
            storage
                .put(&format!("{key}.meta"), nothing.as_bytes())
                .await
                .unwrap();
            storage.put(&key, b"junk").await.unwrap();
            fs::remove_dir_all(repos.path().join("media/.takewhale/refs/heads")).unwrap();
        }
        Damage::MetaNamesNothing
        | Damage::DownloadFails
        | Damage::FullCopyUnderLostBase
        | Damage::ServerHoldsDifference => {
            let nothing = format!("base:{}", Oid::hash(b"nothing").to_hex());
            storage.put(&meta, nothing.as_bytes()).await.unwrap();
            if damage == Damage::ServerHoldsDifference {
                fs::remove_dir_all(repos.path().join("media/.takewhale/refs/heads")).unwrap();
            }
        }
        _ => {
            let mid = bytes.len() / 2;
            bytes[mid] = b'!';
            bytes[mid - 1] ^= 0xff;
            storage.put(&victim, &bytes).await.unwrap();
        }
    }
    fs::remove_file(repo.join("m.safetensors")).unwrap();
    if damage == Damage::DownloadFails {
        let url = start_server_without_packs(repos.path().to_path_buf()).await;
        run(&repo, &["remote", "remove", "origin"]);
        run(&repo, &["remote", "add", "origin", &format!("{url}/media")]);
    }

    if damage == Damage::PayloadOverFullCopy {
        let dry = takewhale(&repo)
            .args(["fsck", "--repair", "--dry-run"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&dry.stdout);
        assert!(!text.contains("no longer be restored"), "{text}");
    }

    let out = takewhale(&repo)
        .args(["fsck", "--repair"])
        .output()
        .unwrap();
    let text =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    // Healed by a good copy already here, or by one the server has.
    let heals = damage == Damage::PayloadOverFullCopy
        || damage == Damage::FullCopyUnderLostBase
        || (remote
            && damage != Damage::ServerHoldsDifference
            && (pushed
                || matches!(
                    damage,
                    Damage::Base
                        | Damage::BaseGone
                        | Damage::BaseGoneUnlisted
                        | Damage::BaseNamesNothing
                )));
    if heals {
        assert!(out.status.success(), "{text}");
        run(&repo, &["fsck"]);
        run(
            &repo,
            &[
                "restore",
                "--yes",
                "--source",
                "HEAD",
                "--",
                "m.safetensors",
            ],
        );
        assert!(
            fs::read(repo.join("m.safetensors")).unwrap() == content,
            "wrong bytes"
        );
        return;
    }
    assert!(!out.status.success(), "{text}");
    assert!(kept_as_is(&text, "m.safetensors"), "{text}");
    if damage == Damage::ServerHoldsDifference {
        // A failed request is not "the server has no copy".
        assert!(text.contains("could not be fetched"), "{text}");
        assert!(!text.contains("did not have a good copy"), "{text}");
    } else if damage == Damage::DownloadFails {
        // Not every piece was asked for, so nothing is said about the copies.
        assert!(text.contains("refused the login"), "{text}");
        assert!(!text.contains("did not have a good copy"), "{text}");
    } else if damage == Damage::MetaNamesNothing {
        assert!(text.contains("did not have a good copy"), "{text}");
    }
    match damage {
        // Its own bytes are bad: moved aside, never deleted.
        Damage::Payload => {
            let kept = repo.join(".takewhale/quarantine/chunk-delta").join(&hex);
            assert_eq!(fs::read(kept).unwrap(), bytes);
        }
        // The difference itself is fine, or cannot be judged: it stays.
        _ => {
            assert_eq!(storage.get(&payload).await.unwrap(), difference);
            assert!(storage.exists(&meta).await.unwrap(), "{text}");
        }
    }
}

macro_rules! repair_cases {
    ($($name:ident: $damage:ident, $pushed:expr, $remote:expr;)*) => {$(
        #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
        async fn $name() {
            repair_case(Damage::$damage, $pushed, $remote).await;
        }
    )*};
}

// #257: what `fsck --repair` does with each.
repair_cases! {
    repair_bad_difference_from_the_server: Payload, true, true;
    repair_bad_meta_from_the_server: Meta, true, true;
    repair_bad_difference_over_a_full_copy: PayloadOverFullCopy, true, false;
    repair_bad_difference_without_a_remote: Payload, true, false;
    repair_damaged_base_under_unpushed_work: Base, false, true;
    repair_damaged_base_without_a_remote: Base, false, false;
    repair_missing_base_under_unpushed_work: BaseGone, false, true;
    repair_missing_base_no_branch_leads_to: BaseGoneUnlisted, false, true;
    repair_replaces_a_difference_no_download_would: BaseNamesNothing, false, true;
    repair_difference_whose_meta_is_gone: MetaGone, true, true;
    repair_meta_naming_nothing_from_the_server: MetaNamesNothing, true, true;
    repair_meta_naming_nothing_keeps_unpushed_work: MetaNamesNothing, false, true;
    repair_uses_the_full_copy_a_cut_repair_wrote: FullCopyUnderLostBase, true, false;
    repair_says_why_a_piece_was_not_fetched: ServerHoldsDifference, true, true;
    repair_does_not_blame_the_server_for_a_failed_download: DownloadFails, false, true;
}
