// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! G17: offline admin commands see a server that listens on all addresses.

#![allow(clippy::unwrap_used)]

use std::net::TcpListener;
use std::process::Command;

fn reset_password(host: &str, port: u16) -> String {
    let dir = tempfile::TempDir::new().unwrap();
    let config = dir.path().join("server.toml");
    let repos = dir.path().join("repos").display().to_string();
    std::fs::write(
        &config,
        format!(
            "host = \"{host}\"\nport = {port}\nrepos_dir = '{repos}'\nenable_auth = true\n\
             jwt_secret = \"0123456789abcdef0123456789abcdef\"\n"
        ),
    )
    .unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_takewhale-server"))
        .args(["admin", "--config"])
        .arg(&config)
        .args(["reset-password", "nobody", "--password"])
        .arg("render farm quiet hum")
        .output()
        .unwrap();
    assert!(!out.status.success(), "there is no such user");
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// Red on the old code on Windows only: elsewhere a connect to `0.0.0.0`
/// reaches the loopback listener.
#[test]
fn a_listener_on_all_addresses_is_seen() {
    for (bind, host) in [("0.0.0.0:0", "0.0.0.0"), ("[::]:0", "::")] {
        let listener = TcpListener::bind(bind).unwrap();
        let err = reset_password(host, listener.local_addr().unwrap().port());
        assert!(err.contains("appears to be running"), "{host}: {err}");
    }
}

#[test]
fn an_address_that_cannot_be_resolved_counts_as_running() {
    let err = reset_password("no-such-host.invalid", 9743);
    assert!(err.contains("appears to be running"), "{err}");
}
