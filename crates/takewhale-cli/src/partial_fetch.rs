// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #154: where a partial clone's promised files come from.
//!
//! A partial clone (`.takewhale/partial`) holds every commit, tree and small
//! file, but a large file only once something needs it. [`arm`] installs a
//! [`RemoteFetcher`] for the process, the way the at-rest key is armed, so
//! every object store the command builds can fetch a promised file from the
//! remote the clone came from. Outside a partial clone it does nothing.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use takewhale_versioning::{ObjectDatabase, ObjectFetcher, Oid};

/// Fetches promised objects from one remote of one repository.
///
/// #181: one connection for the life of the process. The first fetch starts
/// a worker thread that owns a small runtime and the remote's client (config
/// read and credentials resolved once); every later fetch reuses them, so a
/// command that reads promised files one at a time pays the setup once. The
/// client stays on the runtime its connections were made on. The worker
/// waits for work until the process ends (or the fetcher is dropped).
pub struct RemoteFetcher {
    repo_root: PathBuf,
    remote: String,
    worker: std::sync::Mutex<Option<std::sync::mpsc::Sender<Job>>>,
}

/// One fetch handed to the worker. Only owned values cross over.
struct Job {
    odb: ObjectDatabase,
    oids: Vec<Oid>,
    reply: tokio::sync::oneshot::Sender<anyhow::Result<()>>,
}

impl RemoteFetcher {
    pub fn new(repo_root: &Path, remote: &str) -> Self {
        Self {
            repo_root: repo_root.to_path_buf(),
            remote: remote.to_string(),
            worker: std::sync::Mutex::new(None),
        }
    }

    /// Hand `job` to the worker, starting it if needed (again if it died).
    fn submit(&self, mut job: Job) -> anyhow::Result<()> {
        let mut worker = self.worker.lock().unwrap_or_else(|e| e.into_inner());
        for _ in 0..2 {
            if worker.is_none() {
                *worker = Some(start_worker(self.repo_root.clone(), self.remote.clone())?);
            }
            match worker.as_ref().expect("started above").send(job) {
                Ok(()) => return Ok(()),
                Err(std::sync::mpsc::SendError(back)) => {
                    job = back;
                    *worker = None;
                }
            }
        }
        anyhow::bail!("the download worker for remote '{}' stopped", self.remote)
    }
}

#[async_trait::async_trait]
impl ObjectFetcher for RemoteFetcher {
    async fn fetch(&self, odb: &ObjectDatabase, oids: &[Oid]) -> anyhow::Result<()> {
        tracing::debug!(count = oids.len(), remote = %self.remote, "fetching promised objects");
        let (reply, done) = tokio::sync::oneshot::channel();
        self.submit(Job {
            odb: odb.clone(),
            oids: oids.to_vec(),
            reply,
        })?;
        done.await
            .map_err(|_| anyhow::anyhow!("the download worker stopped mid-download"))?
    }
}

/// The remote's client and what it was built from, kept between fetches.
struct Conn {
    config: takewhale_config::Config,
    url: String,
    source: crate::repo::CredentialSource,
    client: takewhale_protocol::ProtocolClient,
}

fn start_worker(
    repo_root: PathBuf,
    remote: String,
) -> anyhow::Result<std::sync::mpsc::Sender<Job>> {
    let (tx, rx) = std::sync::mpsc::channel::<Job>();
    // The chunked download's future cannot be proven Send (its progress
    // callback has a higher-ranked `&str` argument), so it runs here, on a
    // thread with its own runtime, as the mmap chunker already does. The
    // runtime is built on that thread, so it is never dropped in async code.
    std::thread::Builder::new()
        .name("takewhale-partial-fetch".into())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(rt) => rt,
                Err(e) => {
                    for job in rx {
                        let _ = job
                            .reply
                            .send(Err(anyhow::anyhow!("could not start downloads: {e}")));
                    }
                    return;
                }
            };
            let mut conn: Option<Conn> = None;
            while let Ok(job) = rx.recv() {
                let result =
                    runtime.block_on(run_job(&repo_root, &remote, &mut conn, &job.odb, &job.oids));
                let _ = job.reply.send(result);
            }
        })?;
    Ok(tx)
}

async fn connect(repo_root: &Path, remote: &str) -> anyhow::Result<Conn> {
    let config = takewhale_config::Config::load(repo_root).await?;
    let url = config.resolve_remote_url(remote).map_err(|e| {
        anyhow::anyhow!("this partial clone needs remote '{remote}' to download large files: {e}")
    })?;
    let (credentials, source) =
        crate::repo::resolve_credentials_tiered(repo_root, &config, remote, &url);
    tracing::debug!(remote, "connecting to the remote for promised objects");
    let client = build_client(&url, credentials, &config);
    Ok(Conn {
        config,
        url,
        source,
        client,
    })
}

fn build_client(
    url: &str,
    credentials: takewhale_protocol::Credentials,
    config: &takewhale_config::Config,
) -> takewhale_protocol::ProtocolClient {
    let client =
        takewhale_protocol::ProtocolClient::new(url.to_string()).with_credentials(credentials);
    match config.performance.download_concurrency {
        Some(n) => client.with_concurrent_downloads(n),
        None => client,
    }
}

async fn run_job(
    repo_root: &Path,
    remote: &str,
    conn: &mut Option<Conn>,
    odb: &ObjectDatabase,
    oids: &[Oid],
) -> anyhow::Result<()> {
    // Hold chunks.lock shared like every other chunk writer, so a `gc` in
    // another shell cannot sweep a reused chunk before its manifest lands.
    // Taken here, by the code that writes, so it is held even if the caller
    // gives up waiting.
    let _chunks = crate::chunks_lock::shared(repo_root).await?;
    if conn.is_none() {
        *conn = Some(connect(repo_root, remote).await?);
    }
    let c = conn.as_mut().expect("connected above");
    let mut joined = c.client.fetch_missing_objects(odb, oids).await;
    if let Err(e) = &joined {
        if crate::repo::invalidate_on_unauthorized(&c.url, c.source, e) {
            // As clone and fetch do: a stored credential may have expired, so
            // forget it and try once more with the next tier, and keep that.
            let (credentials, source) =
                crate::repo::resolve_credentials_tiered(repo_root, &c.config, remote, &c.url);
            c.client = build_client(&c.url, credentials, &c.config);
            c.source = source;
        } else {
            // A kept connection may have been closed by the server while the
            // worker sat idle: try once more on a new client.
            c.client = build_client(&c.url, c.client.credentials().clone(), &c.config);
        }
        joined = c.client.fetch_missing_objects(odb, oids).await;
    }
    let url = crate::output::bare_url(&c.url);
    if joined.is_err() {
        // Start from scratch next time: config, credentials and connection.
        *conn = None;
    }
    joined.map_err(|e| {
        anyhow::anyhow!(
            "could not download {} large file(s) from remote '{remote}' ({url}): {e:#}. \
             This is a partial clone, so large files are downloaded when needed; \
             check the connection and try again",
            oids.len()
        )
    })
}

/// Install the fetcher for this process when `repo_root` is a partial clone.
pub fn arm(repo_root: &Path) -> anyhow::Result<()> {
    let Some(partial) = takewhale_versioning::partial::load(repo_root) else {
        return Ok(());
    };
    takewhale_versioning::set_process_fetcher(Arc::new(RemoteFetcher::new(
        repo_root,
        &partial.remote,
    )))
}
