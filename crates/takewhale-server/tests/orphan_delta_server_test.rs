// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! A difference on the server whose base is gone does not count as the chunk:
//! the push sends it again, and nothing is built on top of it.

#![allow(clippy::unwrap_used)]

use std::sync::Arc;

use axum::body::{Body, to_bytes};
use axum::http::{Request, StatusCode};
use takewhale_compression::Compressor;
use takewhale_protocol::ProtocolClient;
use takewhale_server::{AppState, create_router};
use takewhale_storage::{LocalBackend, NamespacedBackend, StorageBackend};
use takewhale_versioning::chunking::{ChunkManifest, ChunkRef, ChunkType};
use takewhale_versioning::{
    Commit, DeltaEncoder, FileMode, ObjectDatabase, Oid, Ref, RefDatabase, Signature, Tree,
    TreeEntry,
};
use tempfile::TempDir;
use tower::util::ServiceExt;

struct Server {
    _dir: TempDir,
    state: Arc<AppState>,
    storage: Arc<dyn StorageBackend>,
    url: String,
}

async fn server() -> Server {
    let dir = TempDir::new().unwrap();
    let takewhale = dir.path().join("repoA").join(".takewhale");
    std::fs::create_dir_all(takewhale.join("refs/heads")).unwrap();
    let state = Arc::new(AppState::new(dir.path().to_path_buf()));
    let app = create_router(Arc::clone(&state));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}/repoA", listener.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    // Writes the layout marker, before the first object.
    let opened = send(&state, "GET", "/repoA/info/refs", &[], Vec::new()).await;
    assert_eq!(opened.0, StatusCode::OK);
    let root: Arc<dyn StorageBackend> = Arc::new(LocalBackend::new(&takewhale).await.unwrap());
    let storage = Arc::new(NamespacedBackend::new(root, "repoA").unwrap());
    takewhale_protocol::ensure_crypto_provider();
    Server {
        _dir: dir,
        state,
        storage,
        url,
    }
}

async fn send(
    state: &Arc<AppState>,
    method: &str,
    uri: &str,
    headers: &[(&str, String)],
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let mut request = Request::builder()
        .header("x-takewhale-protocol", "1")
        .method(method)
        .uri(uri)
        .header("content-type", "application/json");
    for (name, value) in headers {
        request = request.header(*name, value);
    }
    let response = create_router(Arc::clone(state))
        .oneshot(request.body(Body::from(body)).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = to_bytes(response.into_body(), 1 << 20).await.unwrap();
    (status, body.to_vec())
}

async fn client_db(dir: &TempDir) -> ObjectDatabase {
    let storage = LocalBackend::new(dir.path()).await.unwrap();
    ObjectDatabase::new(Arc::new(storage), 100)
}

/// A file of one chunk, listed in `db` under the id of its content.
async fn file_of_chunk(db: &ObjectDatabase, content: &[u8]) -> Oid {
    let id = Oid::hash(content);
    let manifest = ChunkManifest {
        chunks: vec![ChunkRef {
            id,
            offset: 0,
            size: content.len(),
            chunk_type: ChunkType::Generic,
            codec_hint: Default::default(),
        }],
        total_size: content.len() as u64,
        filename: Some("file.bin".to_string()),
    };
    db.put_manifest(&id, &manifest).await.unwrap();
    id
}

async fn plant_orphan(server: &Server, id: &Oid) {
    let base = format!("base:{}", Oid::hash(b"a base that is gone").to_hex());
    let key = format!("chunk-deltas/{}", id.to_hex());
    server.storage.put(&key, b"payload").await.unwrap();
    server
        .storage
        .put(&format!("{key}.meta"), base.as_bytes())
        .await
        .unwrap();
}

#[tokio::test(flavor = "multi_thread")]
async fn a_push_sends_the_chunk_again_and_a_clone_reads_it() {
    let server = server().await;
    let content = b"the content the orphaned difference stands for ".repeat(64);

    let ours = TempDir::new().unwrap();
    let db = client_db(&ours).await;
    db.put_compressed_chunk(&Oid::hash(&content), &content)
        .await
        .unwrap();
    let file = file_of_chunk(&db, &content).await;
    plant_orphan(&server, &file).await;

    let client = ProtocolClient::new(server.url.clone());
    client
        .upload_chunked_objects(&db, &[file], |_, _| {})
        .await
        .unwrap();

    let theirs = TempDir::new().unwrap();
    let clone = client_db(&theirs).await;
    client
        .download_chunked_objects(&clone, &[file], |_, _, _| {})
        .await
        .unwrap();
    assert_eq!(clone.read(&file).await.unwrap(), content);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_difference_over_a_packed_base_is_not_sent_again() {
    let server = server().await;
    let base = b"a base that lands in a cloud pack; ".repeat(64);
    let target = [base.as_slice(), b"and a changed tail".as_slice()].concat();
    let delta = takewhale_compression::ZlibCompressor::default_level()
        .compress(&DeltaEncoder::encode(&base, &target).to_bytes())
        .unwrap();

    let ours = TempDir::new().unwrap();
    let db = client_db(&ours).await;
    db.put_compressed_chunk(&Oid::hash(&base), &base)
        .await
        .unwrap();
    let first = file_of_chunk(&db, &base).await;
    let client = ProtocolClient::new(server.url.clone());
    client
        .upload_chunked_objects(&db, &[first], |_, _| {})
        .await
        .unwrap();
    let loose = format!("chunks/{}", Oid::hash(&base).to_hex());
    assert!(!server.storage.exists(&loose).await.unwrap(), "not packed");

    db.write_chunk_delta(&Oid::hash(&target), &Oid::hash(&base), &delta)
        .await
        .unwrap();
    let second = file_of_chunk(&db, &target).await;
    client
        .upload_chunked_objects(&db, &[second], |_, _| {})
        .await
        .unwrap();

    let asked = format!(r#"["{}"]"#, Oid::hash(&target).to_hex());
    let (status, body) = send(
        &server.state,
        "POST",
        "/repoA/chunks/check",
        &[],
        asked.into_bytes(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(String::from_utf8_lossy(&body), "[]");
}

/// The base's dead difference is still there after the base came back in a
/// cloud pack: the download must not follow it.
#[tokio::test(flavor = "multi_thread")]
async fn a_file_over_a_resent_packed_base_downloads_whole() {
    let server = server().await;
    let base = b"a base that is sent again into a cloud pack; ".repeat(64);
    let target = [base.as_slice(), b"and a changed tail".as_slice()].concat();
    let delta = takewhale_compression::ZlibCompressor::default_level()
        .compress(&DeltaEncoder::encode(&base, &target).to_bytes())
        .unwrap();

    let ours = TempDir::new().unwrap();
    let db = client_db(&ours).await;
    db.put_compressed_chunk(&Oid::hash(&base), &base)
        .await
        .unwrap();
    let first = file_of_chunk(&db, &base).await;
    plant_orphan(&server, &first).await;
    let client = ProtocolClient::new(server.url.clone());
    client
        .upload_chunked_objects(&db, &[first], |_, _| {})
        .await
        .unwrap();
    let loose = format!("chunks/{}", first.to_hex());
    assert!(!server.storage.exists(&loose).await.unwrap(), "not packed");
    // Whether or not the push cleared it, the dead difference is there now.
    plant_orphan(&server, &first).await;
    let asked = format!(r#"["{}"]"#, first.to_hex());
    let (status, body) = send(
        &server.state,
        "POST",
        "/repoA/chunk-deltas/check",
        &[],
        asked.into_bytes(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        String::from_utf8_lossy(&body),
        "{}",
        "offered as a difference"
    );

    db.write_chunk_delta(&Oid::hash(&target), &first, &delta)
        .await
        .unwrap();
    let second = file_of_chunk(&db, &target).await;
    client
        .upload_chunked_objects(&db, &[second], |_, _| {})
        .await
        .unwrap();

    let odb = ObjectDatabase::with_smart_compression(Arc::clone(&server.storage), 100);
    let mut tree = Tree::new();
    tree.add_entry(TreeEntry::new(
        "file.bin".to_string(),
        FileMode::Regular,
        second,
    ));
    let tree = tree.write(&odb).await.unwrap();
    let who = Signature::now("Test".to_string(), "t@e".to_string());
    let commit = Commit::new(tree, who.clone(), who, "add".to_string())
        .write(&odb)
        .await
        .unwrap();
    RefDatabase::new(server._dir.path().join("repoA/.takewhale"))
        .write(&Ref::new_direct("refs/heads/main".to_string(), commit))
        .await
        .unwrap();

    let asked = format!(
        r#"{{"oids":["{}","{}"],"evict_invalid":false}}"#,
        first.to_hex(),
        second.to_hex()
    );
    let (status, body) = send(
        &server.state,
        "POST",
        "/repoA/objects/verify-integrity",
        &[],
        asked.into_bytes(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let body = String::from_utf8_lossy(&body);
    assert!(body.contains(r#""invalid":[]"#), "{body}");

    let (status, body) = send(
        &server.state,
        "GET",
        "/repoA/files/file.bin?ref=main",
        &[],
        Vec::new(),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, target);
}

/// A difference over a difference over a chunk in a cloud pack.
// A guard: the server's database lists `packs/<id>` itself, so it reads this base.
#[tokio::test(flavor = "multi_thread")]
async fn a_chain_over_a_packed_base_is_pushed_and_cloned() {
    let server = server().await;
    let first = b"a base at the bottom of a chain of two; ".repeat(64);
    let second = [first.as_slice(), b"one".as_slice()].concat();
    let third = [second.as_slice(), b"two".as_slice()].concat();

    let ours = TempDir::new().unwrap();
    let db = client_db(&ours).await;
    db.put_compressed_chunk(&Oid::hash(&first), &first)
        .await
        .unwrap();
    let client = ProtocolClient::new(server.url.clone());
    let mut files = vec![file_of_chunk(&db, &first).await];
    client
        .upload_chunked_objects(&db, &files, |_, _| {})
        .await
        .unwrap();
    let loose = format!("chunks/{}", files[0].to_hex());
    assert!(!server.storage.exists(&loose).await.unwrap(), "not packed");

    for (base, target) in [(&first, &second), (&second, &third)] {
        let delta = takewhale_compression::ZlibCompressor::default_level()
            .compress(&DeltaEncoder::encode(base, target).to_bytes())
            .unwrap();
        db.write_chunk_delta(&Oid::hash(target), &Oid::hash(base), &delta)
            .await
            .unwrap();
        files.push(file_of_chunk(&db, target).await);
        client
            .upload_chunked_objects(&db, &files[files.len() - 1..], |_, _| {})
            .await
            .unwrap();
    }

    for file in &files[1..] {
        let meta = format!("chunk-deltas/{}.meta", file.to_hex());
        assert!(
            server.storage.exists(&meta).await.unwrap(),
            "not a difference"
        );
    }

    let theirs = TempDir::new().unwrap();
    let clone = client_db(&theirs).await;
    client
        .download_chunked_objects(&clone, &files, |_, _, _| {})
        .await
        .unwrap();
    for (file, content) in files.iter().zip([&first, &second, &third]) {
        assert_eq!(&clone.read(file).await.unwrap(), content);
    }
}

#[tokio::test]
async fn a_difference_is_not_stored_over_an_orphaned_one() {
    let server = server().await;
    let base = Oid::hash(b"base");
    plant_orphan(&server, &base).await;

    let uri = format!("/repoA/chunk-deltas/{}", Oid::hash(b"target").to_hex());
    let header = [("x-takewhale-delta-base", base.to_hex())];
    let (status, _) = send(&server.state, "PUT", &uri, &header, b"delta".to_vec()).await;
    assert_eq!(status, StatusCode::FAILED_DEPENDENCY);
}

#[tokio::test]
async fn a_dead_difference_over_a_healed_base_is_removed() {
    let server = server().await;
    let base = b"a base that was sent again in full ".repeat(64);
    let target = [base.as_slice(), b"and a changed tail".as_slice()].concat();
    let delta = takewhale_compression::ZlibCompressor::default_level()
        .compress(&DeltaEncoder::encode(&base, &target).to_bytes())
        .unwrap();
    let id = Oid::hash(&base);
    ObjectDatabase::with_smart_compression(Arc::clone(&server.storage), 100)
        .put_compressed_chunk(&id, &base)
        .await
        .unwrap();
    plant_orphan(&server, &id).await;

    let uri = format!("/repoA/chunk-deltas/{}", Oid::hash(&target).to_hex());
    let header = [("x-takewhale-delta-base", id.to_hex())];
    let (status, _) = send(&server.state, "PUT", &uri, &header, delta).await;
    assert!(status.is_success(), "{status}");
    let meta = format!("chunk-deltas/{}.meta", id.to_hex());
    assert!(!server.storage.exists(&meta).await.unwrap());
}

/// The base's `.meta` is there and cannot be read: not final, try again.
#[tokio::test]
async fn an_unreadable_base_is_503() {
    let server = server().await;
    let id = Oid::hash(b"base");
    // A folder in the object's place: it is there, and reading it fails.
    let meta = format!("chunk-deltas/{}.meta", id.to_hex());
    server
        .storage
        .put(&meta, b"marker of the base")
        .await
        .unwrap();
    // With no payload the base would be certainly gone, which is 424.
    let payload = format!("chunk-deltas/{}", id.to_hex());
    server.storage.put(&payload, b"payload").await.unwrap();
    let path = file_holding(server._dir.path(), b"marker of the base").expect("the file");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();

    let uri = format!("/repoA/chunk-deltas/{}", Oid::hash(b"target").to_hex());
    let header = [("x-takewhale-delta-base", id.to_hex())];
    let (status, _) = send(&server.state, "PUT", &uri, &header, b"delta".to_vec()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

/// The base's own difference cannot be read just now: try again, not refused.
#[tokio::test]
async fn a_base_that_cannot_be_rebuilt_for_now_is_503() {
    let server = server().await;
    let first = b"a full chunk under a difference ".repeat(64);
    let second = [first.as_slice(), b"one".as_slice()].concat();
    let odb = ObjectDatabase::with_smart_compression(Arc::clone(&server.storage), 100);
    odb.put_compressed_chunk(&Oid::hash(&first), &first)
        .await
        .unwrap();
    let delta = takewhale_compression::ZlibCompressor::default_level()
        .compress(&DeltaEncoder::encode(&first, &second).to_bytes())
        .unwrap();
    odb.write_chunk_delta(&Oid::hash(&second), &Oid::hash(&first), &delta)
        .await
        .unwrap();
    // A folder in the payload's place: it is there, and reading it fails.
    let path = file_holding(server._dir.path(), &delta).expect("the payload");
    std::fs::remove_file(&path).unwrap();
    std::fs::create_dir(&path).unwrap();

    let uri = format!("/repoA/chunk-deltas/{}", Oid::hash(b"target").to_hex());
    let header = [("x-takewhale-delta-base", Oid::hash(&second).to_hex())];
    let (status, _) = send(&server.state, "PUT", &uri, &header, b"delta".to_vec()).await;
    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
}

/// Under the base, a `.meta` is left alone: its payload is gone.
#[tokio::test(flavor = "multi_thread")]
async fn a_push_over_a_chain_that_lost_a_payload_goes_through() {
    let server = server().await;
    let first = b"a full chunk under a chain that loses a link; ".repeat(64);
    let second = [first.as_slice(), b"one".as_slice()].concat();
    let third = [second.as_slice(), b"two".as_slice()].concat();

    let ours = TempDir::new().unwrap();
    let db = client_db(&ours).await;
    db.put_compressed_chunk(&Oid::hash(&first), &first)
        .await
        .unwrap();
    let mut files = vec![file_of_chunk(&db, &first).await];
    for (base, target) in [(&first, &second), (&second, &third)] {
        let delta = takewhale_compression::ZlibCompressor::default_level()
            .compress(&DeltaEncoder::encode(base, target).to_bytes())
            .unwrap();
        db.write_chunk_delta(&Oid::hash(target), &Oid::hash(base), &delta)
            .await
            .unwrap();
        files.push(file_of_chunk(&db, target).await);
    }
    let client = ProtocolClient::new(server.url.clone());
    // One at a time: sent together, the second goes in full.
    for file in files[..2].chunks(1) {
        client
            .upload_chunked_objects(&db, file, |_, _| {})
            .await
            .unwrap();
    }
    let payload = format!("chunk-deltas/{}", files[1].to_hex());
    server.storage.delete(&payload).await.unwrap();
    let meta = format!("{payload}.meta");
    assert!(server.storage.exists(&meta).await.unwrap(), "not lone");

    client
        .upload_chunked_objects(&db, &files[1..], |_, _| {})
        .await
        .unwrap();

    let theirs = TempDir::new().unwrap();
    let clone = client_db(&theirs).await;
    client
        .download_chunked_objects(&clone, &files, |_, _, _| {})
        .await
        .unwrap();
    for (file, content) in files.iter().zip([&first, &second, &third]) {
        assert_eq!(&clone.read(file).await.unwrap(), content);
    }
}

/// Damaged, and every byte reads: refused at once, not to be retried.
#[tokio::test]
async fn a_damaged_base_is_refused_not_retried() {
    let server = server().await;
    let first = b"a full chunk under a damaged difference ".repeat(64);
    let second = [first.as_slice(), b"one".as_slice()].concat();
    let odb = ObjectDatabase::with_smart_compression(Arc::clone(&server.storage), 100);
    odb.put_compressed_chunk(&Oid::hash(&first), &first)
        .await
        .unwrap();
    let delta = takewhale_compression::ZlibCompressor::default_level()
        .compress(&DeltaEncoder::encode(&first, &second).to_bytes())
        .unwrap();
    odb.write_chunk_delta(&Oid::hash(&second), &Oid::hash(&first), &delta)
        .await
        .unwrap();
    let payload = format!("chunk-deltas/{}", Oid::hash(&second).to_hex());
    server.storage.delete(&payload).await.unwrap();
    server.storage.put(&payload, b"damaged").await.unwrap();

    let uri = format!("/repoA/chunk-deltas/{}", Oid::hash(b"target").to_hex());
    let header = [("x-takewhale-delta-base", Oid::hash(&second).to_hex())];
    let (status, _) = send(&server.state, "PUT", &uri, &header, b"delta".to_vec()).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
}

/// Every way a full chunk arrives takes the lone `.meta` over it away.
#[tokio::test(flavor = "multi_thread")]
async fn a_full_chunk_clears_the_lone_note_over_it() {
    let server = server().await;
    let note = format!("base:{}", Oid::hash(b"any").to_hex());
    let [single, presigned, packed] = [b"single", b"signed", b"packed"].map(|c| c.repeat(64));
    let metas = [&single, &presigned, &packed]
        .map(|c| format!("chunk-deltas/{}.meta", Oid::hash(c).to_hex()));
    for meta in &metas {
        server.storage.put(meta, note.as_bytes()).await.unwrap();
    }

    let uri = format!("/repoA/chunks/{}", Oid::hash(&single).to_hex());
    let (status, _) = send(&server.state, "PUT", &uri, &[], single.clone()).await;
    assert_eq!(status, StatusCode::OK);

    let id = Oid::hash(&presigned).to_hex();
    server
        .storage
        .put(&format!("chunks/{id}"), &presigned)
        .await
        .unwrap();
    let body = format!(r#"{{"chunk_ids":["{id}"]}}"#).into_bytes();
    let (status, _) = send(&server.state, "POST", "/repoA/chunks/complete", &[], body).await;
    assert_eq!(status, StatusCode::OK);

    let ours = TempDir::new().unwrap();
    let db = client_db(&ours).await;
    db.put_compressed_chunk(&Oid::hash(&packed), &packed)
        .await
        .unwrap();
    let file = file_of_chunk(&db, &packed).await;
    ProtocolClient::new(server.url.clone())
        .upload_chunked_objects(&db, &[file], |_, _| {})
        .await
        .unwrap();
    let loose = format!("chunks/{}", file.to_hex());
    assert!(!server.storage.exists(&loose).await.unwrap(), "not packed");

    for meta in &metas {
        assert!(!server.storage.exists(meta).await.unwrap(), "{meta}");
    }
}

/// A good difference whose base only a cloud pack holds is not "broken".
#[tokio::test(flavor = "multi_thread")]
async fn a_good_difference_over_a_packed_base_keeps_its_note() {
    let server = server().await;
    let base = b"a base that only a later cloud pack holds; ".repeat(64);
    let target = [base.as_slice(), b"and a changed tail".as_slice()].concat();

    // A broken note first: asking about it makes the server's database list the
    // packs, before the base's pack is there.
    let dummy = b"a chunk with a dead difference ".repeat(64);
    plant_orphan(&server, &Oid::hash(&dummy)).await;
    let uri = format!("/repoA/chunks/{}", Oid::hash(&dummy).to_hex());
    let (status, _) = send(&server.state, "PUT", &uri, &[], dummy).await;
    assert_eq!(status, StatusCode::OK);

    let ours = TempDir::new().unwrap();
    let db = client_db(&ours).await;
    let client = ProtocolClient::new(server.url.clone());
    let mut files = Vec::new();
    for content in [&base, &target] {
        db.put_compressed_chunk(&Oid::hash(content), content)
            .await
            .unwrap();
        files.push(file_of_chunk(&db, content).await);
        client
            .upload_chunked_objects(&db, &files[files.len() - 1..], |_, _| {})
            .await
            .unwrap();
    }

    let note = format!("chunk-deltas/{}", files[1].to_hex());
    server.storage.put(&note, b"payload").await.unwrap();
    let meta = format!("{note}.meta");
    let under = format!("base:{}", files[0].to_hex());
    server.storage.put(&meta, under.as_bytes()).await.unwrap();

    // The second pack is completed once more, as a retried request would.
    let lines = pack_lines(server._dir.path(), &files[1].to_hex()).expect("the manifest");
    let pack = lines[0]["pack_oid"].clone();
    let body = serde_json::json!({"pack_oid": pack, "manifest": lines});
    let (status, _) = send(
        &server.state,
        "POST",
        "/repoA/packs/complete",
        &[],
        body.to_string().into_bytes(),
    )
    .await;
    assert!(status.is_success(), "{status}");
    assert!(server.storage.exists(&meta).await.unwrap());
}

/// The lines of the pack manifest that names `chunk`.
fn pack_lines(dir: &std::path::Path, chunk: &str) -> Option<Vec<serde_json::Value>> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        if path.is_dir() {
            return pack_lines(&path, chunk);
        }
        let text = std::fs::read_to_string(&path).ok()?;
        (path.extension()? == "jsonl" && text.contains(chunk)).then(|| {
            text.lines()
                .filter_map(|l| serde_json::from_str(l).ok())
                .collect()
        })
    })
}

fn file_holding(dir: &std::path::Path, content: &[u8]) -> Option<std::path::PathBuf> {
    std::fs::read_dir(dir).ok()?.flatten().find_map(|entry| {
        let path = entry.path();
        if path.is_dir() {
            file_holding(&path, content)
        } else {
            (std::fs::read(&path).ok()? == content).then_some(path)
        }
    })
}
