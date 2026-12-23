// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! `add` must never stage bytes it cannot give back.

use assert_cmd::Command;
use assert_cmd::cargo;
use predicates::str::contains;
use std::fs;
use std::path::Path;
use tempfile::TempDir;

fn takewhale(dir: &Path) -> Command {
    let mut cmd = Command::new(cargo::cargo_bin!("takewhale"));
    cmd.env("TAKEWHALE_AUTHOR_NAME", "Test User")
        .env("TAKEWHALE_AUTHOR_EMAIL", "test@example.com")
        .current_dir(dir);
    cmd
}

fn run(dir: &Path, args: &[&str]) {
    takewhale(dir).args(args).assert().success();
}

fn repo() -> TempDir {
    let dir = TempDir::new().unwrap();
    run(dir.path(), &["init"]);
    dir
}

/// `n` bytes no codec can shrink.
fn noise(n: usize) -> Vec<u8> {
    let mut x = 0x9E37_79B9_7F4A_7C15u64;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 7;
            x ^= x << 17;
            (x >> 24) as u8
        })
        .collect()
}

/// add, commit, delete, restore: the bytes must be the same.
fn assert_round_trip(name: &str, bytes: &[u8]) {
    let dir = repo();
    let file = dir.path().join(name);
    fs::write(&file, bytes).unwrap();
    takewhale(dir.path())
        .env("TAKEWHALE_TENSOR_DELTA", "1")
        .args(["add", name])
        .assert()
        .success();
    run(dir.path(), &["commit", "-m", "file"]);
    fs::remove_file(&file).unwrap();
    run(dir.path(), &["restore", "--source", "HEAD", "-y", name]);
    assert!(fs::read(&file).unwrap() == bytes, "restored bytes differ");
}

/// An MP4 box whose size field says `size`, whatever `body` really holds.
fn atom(kind: &[u8; 4], size: u32, body: &[u8]) -> Vec<u8> {
    let mut v = size.to_be_bytes().to_vec();
    v.extend_from_slice(kind);
    v.extend_from_slice(body);
    v
}

/// ftyp, an empty moov, then a 6 MiB mdat declaring `mdat_size`.
fn mp4(mdat_size: u32) -> Vec<u8> {
    let mut v = atom(b"ftyp", 16, b"isom\0\0\0\0");
    v.extend(atom(b"moov", 8, b""));
    v.extend(atom(b"mdat", mdat_size, &noise(MDAT_BODY)));
    v
}

const MDAT_BODY: usize = 6 * 1024 * 1024;
const MDAT_SIZE: u32 = MDAT_BODY as u32 + 8;

#[test]
fn mp4_with_wrong_box_size_round_trips() {
    assert_round_trip("short.mp4", &mp4(MDAT_SIZE - 100_000));
    assert_round_trip("tiny.mp4", &mp4(3));
}

#[test]
fn mp4_with_zero_box_size_round_trips() {
    assert_round_trip("clip.mp4", &mp4(0));
}

#[test]
fn mp4_cut_off_inside_mdat_round_trips() {
    let full = mp4(MDAT_SIZE);
    assert_round_trip("cut.mp4", &full[..full.len() - 500_000]);
}

#[test]
fn mp4_with_bytes_after_the_last_box_round_trips() {
    for extra in [5, 1000] {
        let mut bytes = mp4(MDAT_SIZE);
        bytes.extend(noise(extra));
        assert_round_trip("tail.mp4", &bytes);
    }
}

#[test]
fn safetensors_with_gaps_and_trailing_bytes_round_trips() {
    const M: usize = 1024 * 1024;
    let header = format!(
        r#"{{"a":{{"dtype":"F32","shape":[{}],"data_offsets":[0,{}]}},"b":{{"dtype":"F32","shape":[{}],"data_offsets":[{},{}]}}}}"#,
        M / 2,
        2 * M,
        M / 2,
        3 * M,
        5 * M
    );
    let mut bytes = (header.len() as u64).to_le_bytes().to_vec();
    bytes.extend_from_slice(header.as_bytes());
    // Gap between `a` and `b`, then a megabyte no tensor claims.
    bytes.extend(noise(6 * M));
    assert_round_trip("model.safetensors", &bytes);
}

/// An AVI of over 5 MB whose RIFF size field was never filled in (an
/// interrupted recording) must come back byte for byte.
#[test]
fn avi_with_zero_riff_size_round_trips() {
    let movie = noise(6 * 1024 * 1024);
    let mut avi = b"RIFF\0\0\0\0AVI LIST".to_vec();
    avi.extend_from_slice(&(movie.len() as u32 + 4).to_le_bytes());
    avi.extend_from_slice(b"movi");
    avi.extend_from_slice(&movie);

    assert_round_trip("clip.avi", &avi);
}

#[test]
fn folder_taking_a_files_name_stages_the_deletion() {
    let dir = repo();
    fs::write(dir.path().join("a"), "file").unwrap();
    run(dir.path(), &["add", "--all"]);
    run(dir.path(), &["commit", "-m", "file"]);
    fs::remove_file(dir.path().join("a")).unwrap();
    fs::create_dir(dir.path().join("a")).unwrap();
    fs::write(dir.path().join("a/b"), "inside").unwrap();

    takewhale(dir.path())
        .args(["add", "--all"])
        .assert()
        .success()
        .stdout(contains("Staged 1 deletion(s)"));
}

#[test]
fn add_force_fails_on_a_file_it_cannot_read() {
    let dir = repo();
    let file = dir.path().join("locked.txt");
    fs::write(&file, "held by someone else").unwrap();

    #[cfg(windows)]
    let _lock = {
        use std::os::windows::fs::OpenOptionsExt;
        fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&file)
            .unwrap()
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&file, fs::Permissions::from_mode(0o000)).unwrap();
        if fs::read(&file).is_ok() {
            return; // running as root: nothing is unreadable
        }
    }

    takewhale(dir.path())
        .args(["add", "--force", "locked.txt"])
        .assert()
        .failure();
}
