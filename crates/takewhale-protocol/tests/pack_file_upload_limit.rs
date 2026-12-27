// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! The pack of small files gets a time limit from its size, and stays signed in.
//! Own test binary because the limit is set through a process-wide variable.

use std::sync::{Arc, Mutex};
use std::time::Duration;
use takewhale_protocol::{Credentials, ProtocolClient, RefUpdate};
use takewhale_storage::LocalBackend;
use takewhale_versioning::{ObjectDatabase, ObjectType};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Read a whole request; answer a pack upload only after `quiet`.
async fn answer(mut sock: TcpStream, quiet: Duration, seen: Arc<Mutex<Vec<String>>>) {
    let mut req = Vec::new();
    let mut buf = [0u8; 8192];
    let head = loop {
        let Ok(n @ 1..) = sock.read(&mut buf).await else {
            return;
        };
        req.extend_from_slice(&buf[..n]);
        let Some(end) = req.windows(4).position(|w| w == b"\r\n\r\n") else {
            continue;
        };
        let head = String::from_utf8_lossy(&req[..end]).to_lowercase();
        let len: usize = head
            .lines()
            .find_map(|l| l.strip_prefix("content-length:"))
            .and_then(|v| v.trim().parse().ok())
            .unwrap_or(0);
        if req.len() >= end + 4 + len {
            break head;
        }
    };
    let pack = head.starts_with("post /objects/pack");
    seen.lock().unwrap().push(head);
    if pack {
        tokio::time::sleep(quiet).await;
    }
    let body = r#"{"success":true,"results":[]}"#;
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = sock.write_all(response.as_bytes()).await;
}

#[tokio::test]
async fn a_slow_pack_upload_outlives_the_flat_read_limit() {
    // 1 s flat limit; 128 KiB at the 16 KiB/s floor allows 8 s.
    unsafe {
        std::env::set_var("TAKEWHALE_CONTROL_READ_TIMEOUT_SECS", "1");
        std::env::set_var("TAKEWHALE_RETRY_BUDGET_SECS", "1");
    }

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let log = seen.clone();
    tokio::spawn(async move {
        while let Ok((sock, _)) = listener.accept().await {
            tokio::spawn(answer(sock, Duration::from_secs(3), log.clone()));
        }
    });

    let dir = tempfile::tempdir().unwrap();
    let odb = ObjectDatabase::with_optimizations(
        Arc::new(LocalBackend::new(dir.path()).await.unwrap()),
        10,
        None,
        false,
        0,
    );
    let oid = odb
        .write(ObjectType::Blob, &vec![0xA5; 128 * 1024])
        .await
        .unwrap();

    ProtocolClient::new(url)
        .with_credentials(Credentials::ApiKey("test-key".into()))
        .push(
            &odb,
            vec![RefUpdate {
                name: "refs/heads/main".into(),
                old_oid: None,
                new_oid: oid.to_hex(),
                delete: false,
            }],
            false,
        )
        .await
        .expect("push");

    let seen = seen.lock().unwrap();
    let pack = seen
        .iter()
        .find(|h| h.starts_with("post /objects/pack"))
        .expect("pack upload");
    assert!(pack.contains("x-api-key: test-key"), "{pack}");
}
