// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Download a single file from a remote repository by path (#6).
//!
//! Plain streaming GET against the server's existing browse endpoint
//! (`GET /{repo}/files/{*path}?ref=<ref>`) — deliberately not
//! `StreamingDownloader`, which assumes HEAD+Range support the browse
//! endpoint doesn't offer. Works without a local repository when given a
//! full URL, which is the point: CI/scripting can pull one asset without
//! cloning.

use anyhow::{Context, Result};
use clap::Parser;
use serde::Serialize;
use std::path::{Path, PathBuf};
use takewhale_versioning::{Commit, ObjectDatabase, RefDatabase};
use tokio::io::AsyncWriteExt;

/// `--machine` data for `download`.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export, export_to = "../../../ui/src/api/generated/"))]
pub struct DownloadReport {
    /// File path inside the repository.
    pub path: String,
    /// File the bytes were written to.
    pub output: String,
    #[cfg_attr(test, ts(type = "number"))]
    pub bytes: u64,
    /// `local` (read from this repository's history) or `remote` (server).
    pub source: String,
}

/// Download a single file from a remote repository by path
///
/// Streams the file straight to disk without buffering it fully in memory.
/// Works two ways:
///   - Full URL (no local repository needed): the first path segment after
///     the host is the repository name, everything after it is the file
///     path within that repository.
///   - Repo-relative path (run inside a Takewhale repository): resolved
///     against the current branch's remote (its upstream, else `origin`).
#[derive(Parser, Debug)]
#[command(after_help = "EXAMPLES:
    # Download a file by full URL — no local repository required (CI/scripting)
    takewhale download http://server:3000/my-project/assets/logo.png

    # Download at a specific ref
    takewhale download http://server:3000/my-project/assets/logo.png --ref v1.0

    # Download to a specific output path
    takewhale download http://server:3000/my-project/assets/logo.png -o logo.png

    # Inside a repo, resolves against the current branch's remote (else 'origin')
    takewhale download assets/logo.png

SEE ALSO:
    takewhale-clone(1), takewhale-pull(1)")]
pub struct DownloadCmd {
    /// Remote file to download: a full URL
    /// (`scheme://host[:port]/<repo>/<path...>`), or — when run inside a
    /// Takewhale repository — a path relative to that repo's root, resolved
    /// against the current branch's remote (its upstream, else `origin`).
    #[arg(value_name = "REMOTE_PATH")]
    pub remote_path: String,

    /// Ref to download the file from (branch, tag, or commit OID). Defaults
    /// to the server's advertised default branch (`main`, else `master`,
    /// else the first `refs/heads/*` entry) rather than the literal string
    /// "HEAD" — repos populated purely via `push` have no server-side HEAD
    /// ref for the browse endpoint to resolve, so defaulting to literal
    /// HEAD would make this command fail out of the box on exactly the
    /// repos it's meant for.
    #[arg(long, value_name = "REF")]
    pub r#ref: Option<String>,

    /// Output file path (defaults to the file's base name in the current directory)
    #[arg(short, long, value_name = "PATH")]
    pub output: Option<String>,

    /// Replace the output file if it already exists
    #[arg(long)]
    pub force: bool,

    /// Quiet mode - minimal output
    #[arg(short, long)]
    pub quiet: bool,
}

impl DownloadCmd {
    pub async fn execute(&self) -> Result<()> {
        use crate::output;

        // Local case: repo-relative path, run inside a repository — resolve
        // `--ref` and read the blob straight out of local history, no
        // server contact required. Any local miss (unresolvable ref, path
        // not in the tree, no repo, ...) falls through unchanged to the
        // existing remote/URL path below.
        let is_url =
            self.remote_path.starts_with("http://") || self.remote_path.starts_with("https://");
        if !is_url {
            validate_no_path_traversal(&self.remote_path)?;
            if let Ok(repo_root) = crate::repo::find_repo_root() {
                let out_path = self.output_path(&self.remote_path);
                self.refuse_existing(&out_path)?;
                if let Some(len) = self.try_local_extract(&repo_root, &out_path).await {
                    if !self.quiet {
                        output::success(&format!(
                            "Downloaded '{}' ({} bytes) to {}",
                            self.remote_path,
                            len,
                            out_path.display()
                        ));
                    }
                    if output::machine_mode() {
                        return output::emit_ok(&DownloadReport {
                            path: self.remote_path.clone(),
                            output: out_path.display().to_string(),
                            bytes: len,
                            source: "local".into(),
                        });
                    }
                    return Ok(());
                }
            }
        }

        let (base_url, file_path, config, repo_root, source_remote) = self.resolve_source().await?;
        // #251 (F3): one remote names every credential step below, so a
        // token is only ever sent to, invalidated for or saved for the
        // remote whose URL this download goes to.
        let attach_credentials = source_remote.is_some();
        // Only read behind `attach_credentials`.
        let remote = source_remote.unwrap_or_default();
        validate_no_path_traversal(&file_path)?;
        let out_path = self.output_path(&file_path);
        self.refuse_existing(&out_path)?;

        let (mut credentials, cred_source) = if attach_credentials {
            crate::repo::resolve_credentials_tiered(&repo_root, &config, &remote)
        } else {
            // F4: full-URL mode with no repo, or with a repo whose configured
            // remotes don't match the typed host — never fall through to
            // TAKEWHALE_TOKEN/TAKEWHALE_API_KEY, which would otherwise ship a
            // token to whatever host the user typed.
            if !self.quiet
                && (std::env::var("TAKEWHALE_TOKEN")
                    .ok()
                    .filter(|t| !t.trim().is_empty())
                    .is_some()
                    || std::env::var("TAKEWHALE_API_KEY")
                        .ok()
                        .filter(|k| !k.trim().is_empty())
                        .is_some())
            {
                output::info(
                    "Not attaching TAKEWHALE_TOKEN/TAKEWHALE_API_KEY: URL host doesn't match a configured remote",
                );
            }
            (
                takewhale_protocol::Credentials::None,
                crate::repo::CredentialSource::None,
            )
        };
        let mut client = takewhale_protocol::ProtocolClient::new(base_url.clone())
            .with_credentials(credentials.clone());

        let ref_name = match &self.r#ref {
            Some(r) => r.clone(),
            None => self.default_ref(&client).await?,
        };

        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).context("Failed to create output directory")?;
        }

        // Written beside the target and renamed once complete, so a failed
        // download leaves an existing file as it was.
        let part =
            out_path.with_file_name(format!(".takewhale-download-{}.part", std::process::id()));
        let mut file = tokio::fs::File::create(&part)
            .await
            .with_context(|| format!("Failed to create output file '{}'", out_path.display()))?;

        // Real bytes and the server's Content-Length drive the bar (and the app's
        // progress under --machine).
        let progress = crate::progress::ProgressTracker::new(self.quiet);
        let bar = progress.download_bar("Downloading", 0);
        let on_progress = |pos: u64, total: Option<u64>| {
            if let Some(t) = total {
                bar.set_length(t);
            }
            bar.set_position(pos);
        };

        let download_result = client
            .download_file_by_path_with_progress(&file_path, &ref_name, &mut file, &on_progress)
            .await
            .context("Download failed");
        let bytes = match download_result {
            Ok(bytes) => bytes,
            // First (and only, for this command) authenticated call — a
            // cached keychain credential may have expired; on a 401,
            // invalidate it and retry once with the next tier (I11). The
            // partially-written file must be truncated before retrying.
            Err(e)
                if attach_credentials
                    && crate::repo::invalidate_on_unauthorized(
                        &config,
                        &remote,
                        cred_source,
                        &e,
                    ) =>
            {
                credentials = crate::repo::resolve_credentials(&repo_root, &config, &remote);
                client = takewhale_protocol::ProtocolClient::new(base_url.clone())
                    .with_credentials(credentials.clone());
                file = tokio::fs::File::create(&part).await.with_context(|| {
                    format!("Failed to recreate output file '{}'", out_path.display())
                })?;
                match client
                    .download_file_by_path_with_progress(
                        &file_path,
                        &ref_name,
                        &mut file,
                        &on_progress,
                    )
                    .await
                    .context("Download failed")
                {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        drop(file);
                        let _ = tokio::fs::remove_file(&part).await;
                        return Err(e);
                    }
                }
            }
            Err(e) => {
                // Don't leave a stray empty/partial file behind on failure.
                drop(file);
                let _ = tokio::fs::remove_file(&part).await;
                return Err(e);
            }
        };
        // The flush reports a write that failed late (a full disk).
        let flushed = file.flush().await;
        drop(file);
        let moved = match flushed {
            Ok(()) => tokio::fs::rename(&part, &out_path).await,
            Err(e) => Err(e),
        };
        if let Err(e) = moved {
            let _ = tokio::fs::remove_file(&part).await;
            return Err(e)
                .with_context(|| format!("Failed to write output file '{}'", out_path.display()));
        }
        bar.finish_and_clear();
        if attach_credentials {
            crate::repo::remember_credentials(&config, &remote, &credentials);
        }

        if !self.quiet {
            output::success(&format!(
                "Downloaded '{}' ({} bytes) to {}",
                file_path,
                bytes,
                out_path.display()
            ));
        }

        if output::machine_mode() {
            return output::emit_ok(&DownloadReport {
                path: file_path,
                output: out_path.display().to_string(),
                bytes: bytes as u64,
                source: "remote".into(),
            });
        }

        Ok(())
    }

    /// Determine which ref to request when `--ref` wasn't given: the
    /// server's advertised `main`, else `master`, else the first
    /// `refs/heads/*` entry. Falls back to the literal string `"HEAD"` only
    /// if the server advertises no branches at all (e.g. `GET /info/refs`
    /// unsupported/empty) — some server-side repo really might have an
    /// explicit HEAD file in that case.
    async fn default_ref(&self, client: &takewhale_protocol::ProtocolClient) -> Result<String> {
        default_remote_ref(client).await
    }

    /// Resolve the server base URL, the repo-relative file path, a config +
    /// repo root, and the remote whose sign-in may be sent (F4, #251): every
    /// credential step uses that remote, and `None` sends no sign-in.
    ///
    /// Full-URL mode (match-remote-else-strip): best-effort `find_repo_root`
    /// — if inside a repo, its real `Config` is loaded and credentials are
    /// allowed only for the configured remote the typed URL belongs to (see
    /// [`remote_for_url`]). No repo, or no
    /// matching remote, and credentials are disallowed outright: `execute`
    /// then skips `resolve_credentials` entirely, so `TAKEWHALE_TOKEN`/
    /// `TAKEWHALE_API_KEY` never gets attached to an arbitrary host the user
    /// happened to type. This intentionally departs from the old behavior,
    /// which returned a default `Config` and let credentials fall through
    /// to those env vars regardless of host — a token-exfiltration bug.
    ///
    /// Repo-relative mode: credentials are always allowed, resolved the normal
    /// way (per-remote config, then env fallback) for the current branch's
    /// remote, which is the one the URL comes from.
    async fn resolve_source(
        &self,
    ) -> Result<(
        String,
        String,
        takewhale_config::Config,
        PathBuf,
        Option<String>,
    )> {
        if self.remote_path.starts_with("http://") || self.remote_path.starts_with("https://") {
            let (base_url, file_path) = split_repo_url(&self.remote_path)?;
            let cwd = std::env::current_dir().context("Failed to get current directory")?;

            if let Ok(repo_root) = crate::repo::find_repo_root() {
                let config = takewhale_config::Config::load(&repo_root)
                    .await
                    .unwrap_or_default();
                let remote = remote_for_url(&config, &base_url);
                return Ok((base_url, file_path, config, repo_root, remote));
            }
            return Ok((
                base_url,
                file_path,
                takewhale_config::Config::default(),
                cwd,
                None,
            ));
        }

        let repo_root = crate::repo::find_repo_root().context(
            "Not inside a Takewhale repository — pass a full URL to download without one, \
             e.g. `takewhale download http://server:3000/my-project/path/to/file`",
        )?;
        let config = takewhale_config::Config::load(&repo_root).await?;
        let remote = crate::repo::default_remote(&repo_root).await;
        let base_url = config
            .resolve_remote_url(&remote)
            .map_err(crate::output::remote_missing)?;
        Ok((
            base_url,
            self.remote_path.clone(),
            config,
            repo_root,
            Some(remote),
        ))
    }

    /// Try to resolve `--ref` (default `HEAD`) and extract `remote_path`
    /// from local repository history — no server contact. Reuses
    /// `ShowCmd`'s revision-peeling and tree-walk helpers (same logic as
    /// `show <rev>:<path>`). Returns `None` on any local miss (unresolvable
    /// ref, path not found in the tree, storage error, ...) so `execute`
    /// falls back to the existing remote-download path unchanged.
    async fn try_local_extract(&self, repo_root: &Path, out_path: &Path) -> Option<u64> {
        let storage = crate::repo::create_storage_backend(repo_root).await.ok()?;
        let refdb = RefDatabase::new(repo_root.join(".takewhale"));
        let odb = ObjectDatabase::with_smart_compression(storage, 1000);

        let ref_name = self.r#ref.as_deref().unwrap_or("HEAD");
        let oid = takewhale_versioning::resolve_revision(ref_name, &refdb, &odb)
            .await
            .ok()?;
        let commit_oid = super::show::ShowCmd::peel_to_commit(oid, &odb).await.ok()?;
        let commit_data = odb.read(&commit_oid).await.ok()?;
        let commit = Commit::deserialize(&commit_data).ok()?;
        let file_oid =
            super::show::ShowCmd::find_path_in_tree(&odb, &commit.tree, &self.remote_path)
                .await
                .ok()?;
        // Streamed to disk: the blob may be far larger than RAM. A failure
        // leaves no partial file and falls through to the remote path.
        odb.read_to_file(&file_oid, out_path).await.ok()
    }

    fn refuse_existing(&self, out_path: &Path) -> Result<()> {
        if !self.force && out_path.symlink_metadata().is_ok() {
            return Err(crate::output::CodedError::new(
                "file_exists",
                format!(
                    "'{}' already exists. Use --force to replace it, or -o to write elsewhere.",
                    out_path.display()
                ),
            )
            .into());
        }
        Ok(())
    }

    fn output_path(&self, file_path: &str) -> PathBuf {
        if let Some(o) = &self.output {
            return PathBuf::from(o);
        }
        let name = file_path.rsplit('/').next().unwrap_or(file_path);
        PathBuf::from(name)
    }
}

/// The server's default ref (see `DownloadCmd::default_ref`); shared with `remote ls-tree`.
pub(super) async fn default_remote_ref(
    client: &takewhale_protocol::ProtocolClient,
) -> Result<String> {
    let refs = client
        .get_refs()
        .await
        .context("Failed to fetch remote refs to determine the default branch")?;
    let has_branch = |name: &str| {
        refs.refs
            .iter()
            .any(|r| r.name == format!("refs/heads/{name}"))
    };
    if has_branch("main") {
        return Ok("refs/heads/main".to_string());
    }
    if has_branch("master") {
        return Ok("refs/heads/master".to_string());
    }
    if let Some(first) = refs.refs.iter().find(|r| r.name.starts_with("refs/heads/")) {
        return Ok(first.name.clone());
    }
    Ok("HEAD".to_string())
}

/// #251 (F3): the configured remote a typed repository URL belongs to, if
/// any. Among the remotes on the same scheme, host and port, the one whose
/// repository path equals the typed one; with none, a remote that is alone on
/// that server. Two or more on one server and no path match: none, so no
/// sign-in is sent. Host case, a default port and user info don't count.
fn remote_for_url(config: &takewhale_config::Config, typed: &str) -> Option<String> {
    fn key(url: &str) -> Option<(String, String)> {
        let origin = crate::repo::remote_origin(url)?;
        let path = url::Url::parse(url)
            .ok()?
            .path()
            .trim_end_matches('/')
            .to_string();
        Some((origin, path))
    }
    let (origin, path) = key(typed)?;
    let on_host: Vec<(&String, String)> = config
        .remotes
        .iter()
        .filter_map(|(name, r)| key(r.fetch_url()).map(|k| (name, k)))
        .filter(|(_, (o, _))| *o == origin)
        .map(|(name, (_, p))| (name, p))
        .collect();
    if let Some((name, _)) = on_host.iter().find(|(_, p)| *p == path) {
        return Some((*name).clone());
    }
    match on_host.as_slice() {
        [(name, _)] => Some((*name).clone()),
        _ => None,
    }
}

/// Split a full remote URL into `(base_url_including_repo, file_path)`.
/// The repo name is exactly the first path segment (matching the server's
/// `/{repo}/files/{*path}` route); everything after it is the file path.
///
/// Deliberately parsed with plain string splitting rather than a URL crate
/// — takewhale-cli doesn't otherwise depend on one, and a takewhale remote
/// URL's shape (`scheme://host[:port]/repo/path...`) doesn't need general
/// URL parsing to split at the first two `/`.
fn split_repo_url(url_str: &str) -> Result<(String, String)> {
    let (scheme, rest) = url_str.split_once("://").ok_or_else(|| {
        anyhow::anyhow!(
            "Invalid URL '{}': missing scheme",
            crate::output::bare_url(url_str)
        )
    })?;
    let (authority, path) = match rest.find('/') {
        Some(idx) => (&rest[..idx], &rest[idx + 1..]),
        None => (rest, ""),
    };
    // A query is no part of the file name and can hold a token. `#` can be.
    let path = path.split('?').next().unwrap_or(path);
    let mut segments = path.split('/').filter(|s| !s.is_empty());
    let repo = segments.next().ok_or_else(|| {
        anyhow::anyhow!(
            "URL must include a repository segment and a file path, \
             e.g. http://host/my-repo/path/to/file (got '{}')",
            crate::output::bare_url(url_str)
        )
    })?;
    let file_path: String = segments.collect::<Vec<_>>().join("/");
    if file_path.is_empty() {
        anyhow::bail!(
            "URL must include a file path after the repository segment '{}' (got '{}')",
            // The segment ends the path, so a fragment can be stuck to it.
            repo.split('#').next().unwrap_or(repo),
            crate::output::bare_url(url_str)
        );
    }
    Ok((format!("{scheme}://{authority}/{repo}"), file_path))
}

/// Reject `..` path-traversal components client-side, in addition to
/// whatever the server validates. Backslashes are rejected too since a
/// server on a Windows host could otherwise reinterpret them as separators.
pub(super) fn validate_no_path_traversal(file_path: &str) -> Result<()> {
    if file_path.is_empty() {
        anyhow::bail!("Empty remote file path");
    }
    if file_path.contains('\\') {
        anyhow::bail!("Remote file path must not contain backslashes: '{file_path}'");
    }
    if file_path.split('/').any(|part| part == "..") {
        anyhow::bail!("Remote file path must not contain '..': '{file_path}'");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_repo_url_extracts_repo_and_path() {
        let (base, path) =
            split_repo_url("http://localhost:3000/my-project/assets/logo.png").unwrap();
        assert_eq!(base, "http://localhost:3000/my-project");
        assert_eq!(path, "assets/logo.png");
    }

    #[test]
    fn split_repo_url_with_port_and_nested_path() {
        let (base, path) = split_repo_url("https://host.example:8443/repo/a/b/c.bin").unwrap();
        assert_eq!(base, "https://host.example:8443/repo");
        assert_eq!(path, "a/b/c.bin");
    }

    #[test]
    fn split_repo_url_rejects_missing_file_path() {
        assert!(split_repo_url("http://localhost:3000/my-project").is_err());
    }

    #[test]
    fn split_repo_url_rejects_missing_repo() {
        assert!(split_repo_url("http://localhost:3000/").is_err());
    }

    #[test]
    fn validate_no_path_traversal_rejects_dotdot() {
        assert!(validate_no_path_traversal("../etc/passwd").is_err());
        assert!(validate_no_path_traversal("assets/../../etc/passwd").is_err());
    }

    #[test]
    fn validate_no_path_traversal_rejects_backslash() {
        assert!(validate_no_path_traversal("assets\\logo.png").is_err());
    }

    #[test]
    fn validate_no_path_traversal_accepts_normal_path() {
        assert!(validate_no_path_traversal("assets/logo.png").is_ok());
    }

    #[test]
    fn split_repo_url_leaves_a_query_out_of_the_file_path() {
        let (base, path) = split_repo_url("http://h/repo/a.bin?token=made-up").unwrap();
        assert_eq!((base.as_str(), path.as_str()), ("http://h/repo", "a.bin"));
    }

    #[test]
    fn split_repo_url_keeps_a_hash_in_a_file_name() {
        assert_eq!(
            split_repo_url("http://h/repo/a#1.bin").unwrap().1,
            "a#1.bin"
        );
    }

    #[test]
    fn output_path_defaults_to_basename() {
        let cmd = DownloadCmd {
            remote_path: "http://x/repo/a/b/c.bin".to_string(),
            r#ref: None,
            output: None,
            force: false,
            quiet: false,
        };
        assert_eq!(cmd.output_path("a/b/c.bin"), PathBuf::from("c.bin"));
    }

    #[test]
    fn output_path_honors_explicit_output() {
        let cmd = DownloadCmd {
            remote_path: "http://x/repo/a/b/c.bin".to_string(),
            r#ref: None,
            output: Some("out/here.bin".to_string()),
            force: false,
            quiet: false,
        };
        assert_eq!(cmd.output_path("a/b/c.bin"), PathBuf::from("out/here.bin"));
    }
}

#[cfg(test)]
mod remote_for_url_tests {
    use super::remote_for_url;

    fn config(remotes: &[(&str, &str)]) -> takewhale_config::Config {
        let mut c = takewhale_config::Config::default();
        for (name, url) in remotes {
            c.remotes.insert(
                (*name).to_string(),
                takewhale_config::RemoteConfig::new(url.to_string()),
            );
        }
        c
    }

    #[test]
    fn the_matching_repository_wins_on_a_shared_server() {
        let c = config(&[
            ("origin", "http://h:3000/a"),
            ("studio", "http://h:3000/b/"),
        ]);
        assert_eq!(
            remote_for_url(&c, "http://h:3000/b").as_deref(),
            Some("studio")
        );
        assert_eq!(
            remote_for_url(&c, "http://h:3000/a").as_deref(),
            Some("origin")
        );
        // Host case, a default port and user info are the same server.
        let c = config(&[("origin", "http://H:80/a"), ("studio", "http://h/b")]);
        assert_eq!(
            remote_for_url(&c, "http://u@h/a").as_deref(),
            Some("origin")
        );
    }

    #[test]
    fn a_lone_remote_on_the_server_matches_any_repository() {
        let c = config(&[("origin", "http://h:3000/a"), ("other", "http://x:3000/a")]);
        assert_eq!(
            remote_for_url(&c, "http://h:3000/zzz").as_deref(),
            Some("origin")
        );
    }

    #[test]
    fn two_on_a_server_and_no_repository_match_sends_no_sign_in() {
        let c = config(&[("origin", "http://h:3000/a"), ("studio", "http://h:3000/b")]);
        assert_eq!(remote_for_url(&c, "http://h:3000/c"), None);
        assert_eq!(remote_for_url(&c, "http://other:1/a"), None);
        // https on the same host is another server.
        assert_eq!(remote_for_url(&c, "https://h:3000/a"), None);
    }

    #[test]
    fn split_repo_url_gives_the_repository_url() {
        let (base, file) = super::split_repo_url("http://h:3000/b/x/y.png").unwrap();
        assert_eq!(
            (base.as_str(), file.as_str()),
            ("http://h:3000/b", "x/y.png")
        );
    }
}
