// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #251: a remote that moves to another server does not take its config secret
//! along.

use assert_cmd::Command;
use std::fs;
use tempfile::TempDir;

fn takewhale(dir: &TempDir) -> Command {
    let mut cmd = Command::new(assert_cmd::cargo::cargo_bin!("takewhale"));
    cmd.current_dir(dir.path())
        .env("TAKEWHALE_NO_KEYRING", "1")
        .env_remove("TAKEWHALE_REPO")
        .env_remove("TAKEWHALE_TOKEN")
        .env_remove("TAKEWHALE_API_KEY");
    cmd
}

/// A repository whose `origin` is `http://old.example/r`, with this secret.
fn repo(secret: &str) -> TempDir {
    let dir = TempDir::new().unwrap();
    takewhale(&dir).arg("init").assert().success();
    takewhale(&dir)
        .args(["remote", "add", "origin", "http://old.example/r"])
        .assert()
        .success();
    let path = dir.path().join(".takewhale/config.toml");
    let config = fs::read_to_string(&path).unwrap();
    let with = format!("[remotes.origin]\n{secret} = \"aaa\"");
    fs::write(&path, config.replace("[remotes.origin]", &with)).unwrap();
    dir
}

fn keeps_secret(dir: &TempDir) -> bool {
    let config = fs::read_to_string(dir.path().join(".takewhale/config.toml")).unwrap();
    config.contains("aaa")
}

#[test]
fn a_move_to_another_server_removes_the_config_secret() {
    let moves: [&[&str]; 2] = [
        &["remote", "set-url", "origin"],
        &["config", "set", "remotes.origin.url"],
    ];
    for command in moves {
        for secret in ["token", "api_key"] {
            // Another path on the same server keeps it.
            let dir = repo(secret);
            takewhale(&dir)
                .args(command)
                .arg("http://old.example/other")
                .assert()
                .success();
            assert!(keeps_secret(&dir), "{command:?} {secret}: same server");

            for url in ["http://new.example/r", "https://old.example/r"] {
                let dir = repo(secret);
                let out = takewhale(&dir).args(command).arg(url).output().unwrap();
                let text = String::from_utf8_lossy(&out.stdout).to_string();
                assert!(out.status.success(), "{command:?} {secret} {url}: {text}");
                assert!(!keeps_secret(&dir), "{command:?} {secret} {url}");
                assert!(
                    text.contains(
                        "The sign-in for http://old.example:80 was removed from 'origin'"
                    ),
                    "{text}"
                );
                assert!(
                    text.contains("takewhale auth login --server http"),
                    "{text}"
                );
            }

            let dir = repo(secret);
            let out = takewhale(&dir)
                .arg("--machine")
                .args(command)
                .arg("http://new.example/r")
                .output()
                .unwrap();
            let text = String::from_utf8_lossy(&out.stdout).to_string();
            assert!(
                text.contains(r#""sign_in_removed":"http://old.example:80""#),
                "{text}"
            );
        }
    }

    // The push address has no secret of its own.
    let dir = repo("token");
    takewhale(&dir)
        .args([
            "remote",
            "set-url",
            "--push",
            "origin",
            "http://new.example/r",
        ])
        .assert()
        .success();
    assert!(keeps_secret(&dir));
}
