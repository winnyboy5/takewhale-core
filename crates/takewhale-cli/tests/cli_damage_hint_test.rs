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
    // A command that fails as a whole gives the code.
    let out = takewhale(&repo)
        .args(["--machine", "reset", "--hard", "--yes", "HEAD"])
        .assert()
        .failure();
    let text = String::from_utf8_lossy(&out.get_output().stdout).into_owned();
    assert!(text.contains(r#""code":"damaged_data""#), "{text}");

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

/// What is damaged in the piece stored as a difference.
#[derive(Clone, Copy, Debug)]
enum Damage {
    Payload,
    Meta,
    /// The difference is bad, and a good full copy lies under it.
    PayloadOverFullCopy,
}

/// #257: `fsck --repair` heals a damaged difference. With a remote the file
/// reads back; a good full copy under the difference is enough by itself;
/// with neither, the bytes are kept in quarantine and the user is told.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn fsck_repair_heals_a_damaged_difference() {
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
    for i in (0..w.len() / 4).step_by(50) {
        w[i * 4] ^= 0x5a;
    }
    add(&w, "v1");
    let content = safetensors(&w);
    run(src.path(), &["remote", "add", "origin", &url]);
    run(src.path(), &["push", "origin", "--all"]);

    for (damage, remote) in [
        (Damage::Payload, true),
        (Damage::Meta, true),
        (Damage::PayloadOverFullCopy, false),
        (Damage::Payload, false),
    ] {
        let case = format!("{damage:?}, remote: {remote}");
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
        let deltas = storage.list_objects("chunk-deltas/").await.unwrap();
        let meta = deltas
            .iter()
            .find(|k| k.ends_with(".meta"))
            .expect("a piece is stored as a difference");
        let payload = meta.trim_end_matches(".meta").to_string();
        let hex = payload.trim_start_matches("chunk-deltas/");
        let id = Oid::from_hex(hex).unwrap();
        let full = ObjectDatabase::with_smart_compression(storage.clone(), 10)
            .get_chunk(&id)
            .await
            .unwrap();
        let victim = match damage {
            Damage::Meta => meta.clone(),
            _ => payload.clone(),
        };
        let mut bytes = storage.get(&victim).await.unwrap();
        let mid = bytes.len() / 2;
        bytes[mid] = b'!';
        bytes[mid - 1] ^= 0xff;
        storage.put(&victim, &bytes).await.unwrap();
        if matches!(damage, Damage::PayloadOverFullCopy) {
            storage.put(&format!("chunks/{hex}"), &full).await.unwrap();
        }
        fs::remove_file(repo.join("m.safetensors")).unwrap();

        let out = takewhale(&repo)
            .args(["fsck", "--repair"])
            .output()
            .unwrap();
        let text = String::from_utf8_lossy(&out.stdout).into_owned()
            + &String::from_utf8_lossy(&out.stderr);
        if remote || matches!(damage, Damage::PayloadOverFullCopy) {
            assert!(out.status.success(), "{case}: {text}");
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
                "{case}: wrong bytes"
            );
        } else {
            assert!(!out.status.success(), "{case}: {text}");
            assert!(text.contains("quarantine"), "{case}: {text}");
            let kept = repo.join(".takewhale/quarantine/chunk-delta").join(hex);
            assert_eq!(fs::read(kept).unwrap(), bytes, "{case}");
        }
        if matches!(damage, Damage::PayloadOverFullCopy) {
            assert!(
                storage.exists(&format!("chunks/{hex}")).await.unwrap(),
                "{case}: the good full copy stays"
            );
        }
    }
}
