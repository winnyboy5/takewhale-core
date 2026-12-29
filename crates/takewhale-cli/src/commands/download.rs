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
            validate_no_dotdot(&self.remote_path)?;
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

        // #251 (F3): one remote names every credential step below, so a
        // token is only ever sent to, invalidated for or saved for the
        // remote whose URL this download goes to.
        let (base_url, file_path, config, repo_root, sign_in) = self.resolve_source().await?;
        validate_no_path_traversal(&file_path)?;
        let out_path = self.output_path(&file_path);
        self.refuse_existing(&out_path)?;

        let (mut credentials, cred_source) = if let Some(s) = &sign_in {
            s.resolve(&repo_root, &config)
        } else {
            // F4: full-URL mode with no repo, or with a repo whose configured
            // remotes don't match the typed host — never fall through to
            // TAKEWHALE_TOKEN/TAKEWHALE_API_KEY, which would otherwise ship a
            // token to whatever host the user typed.
            if !self.quiet && crate::repo::env_credentials().is_some() {
                output::info(
                    "Not attaching TAKEWHALE_TOKEN/TAKEWHALE_API_KEY: URL host doesn't match a configured remote",
                );
            }
            (
                takewhale_protocol::Credentials::None,
                crate::repo::CredentialSource::None,
            )
        };
        // Written beside the target and renamed once complete, so a failed
        // download leaves an existing file as it was.
        let part =
            out_path.with_file_name(format!(".takewhale-download-{}.part", std::process::id()));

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

        // The ref lookup and the download are one step, so a 401 from either
        // is handled: a cached keychain credential may have expired, so it is
        // invalidated and the step runs once more with the next tier (I11).
        let attempt =
            |creds| self.fetch_to(&part, &out_path, &base_url, creds, &file_path, &on_progress);
        let (bytes, mut file) = match attempt(credentials.clone()).await {
            Ok(done) => done,
            Err(e)
                if sign_in.as_ref().is_some_and(|s| {
                    crate::repo::invalidate_on_unauthorized(&config, s.remote(), cred_source, &e)
                }) =>
            {
                if let Some(s) = &sign_in {
                    credentials = s.resolve(&repo_root, &config).0;
                }
                attempt(credentials.clone()).await?
            }
            Err(e) => return Err(e),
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
        if let Some(s) = &sign_in {
            crate::repo::remember_credentials(&config, s.remote(), &credentials);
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
                bytes,
                source: "remote".into(),
            });
        }

        Ok(())
    }

    /// Download `file_path` into `part`, asking the server for its default
    /// ref when `--ref` wasn't given. A failed download removes `part`.
    async fn fetch_to(
        &self,
        part: &Path,
        out_path: &Path,
        base_url: &str,
        credentials: takewhale_protocol::Credentials,
        file_path: &str,
        on_progress: &(dyn Fn(u64, Option<u64>) + Sync),
    ) -> Result<(u64, tokio::fs::File)> {
        let client = takewhale_protocol::ProtocolClient::new(base_url.to_string())
            .with_credentials(credentials);
        let ref_name = match &self.r#ref {
            Some(r) => r.clone(),
            None => default_remote_ref(&client).await?,
        };

        if let Some(parent) = out_path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).context("Failed to create output directory")?;
        }
        let mut file = tokio::fs::File::create(part)
            .await
            .with_context(|| format!("Failed to create output file '{}'", out_path.display()))?;

        match client
            .download_file_by_path_with_progress(file_path, &ref_name, &mut file, on_progress)
            .await
            .context("Download failed")
        {
            Ok(bytes) => Ok((bytes, file)),
            Err(e) => {
                // Don't leave a stray empty/partial file behind on failure.
                drop(file);
                let _ = tokio::fs::remove_file(part).await;
                Err(e)
            }
        }
    }

    /// Resolve the server base URL, the repo-relative file path, a config +
    /// repo root, and the sign-in that may be sent (F4, #251): every
    /// credential step uses it, and `None` sends no sign-in.
    ///
    /// Full-URL mode (match-remote-else-split): best-effort `find_repo_root`
    /// — if inside a repo, its real `Config` is loaded. A URL under a
    /// remote's whole address is that remote's (see [`match_remote`]); any
    /// other is split by [`split_repo_url`] and gets the sign-in of
    /// [`remote_for_url`]. Both read the file path with [`url_file_path`].
    /// No repo, or a host no remote has, and credentials are disallowed
    /// outright: `execute`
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
        Option<SignIn>,
    )> {
        if self.remote_path.starts_with("http://") || self.remote_path.starts_with("https://") {
            let found = crate::repo::find_repo_root().ok();
            let config = match &found {
                Some(root) => takewhale_config::Config::load(root)
                    .await
                    .unwrap_or_default(),
                None => takewhale_config::Config::default(),
            };
            let repo_root = match found {
                Some(root) => root,
                None => std::env::current_dir().context("Failed to get current directory")?,
            };
            let (base_url, file_path, sign_in) = match match_remote(&config, &self.remote_path) {
                Some((name, base_url, rest)) => {
                    (base_url, url_file_path(rest)?, Some(SignIn::Remote(name)))
                }
                None => {
                    let (base_url, file_path) = split_repo_url(&self.remote_path)?;
                    let sign_in = remote_for_url(&config, &base_url);
                    (base_url, file_path, sign_in)
                }
            };
            return Ok((base_url, file_path, config, repo_root, sign_in));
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
            Some(SignIn::Remote(remote)),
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

/// Determine which ref to request when `--ref` wasn't given: the
/// server's advertised `main`, else `master`, else the first
/// `refs/heads/*` entry. Falls back to the literal string `"HEAD"` only
/// if the server advertises no branches at all (e.g. `GET /info/refs`
/// unsupported/empty) — some server-side repo really might have an
/// explicit HEAD file in that case.
/// Shared with `remote ls-tree`.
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

/// Which sign-in a download sends.
#[derive(Debug, PartialEq)]
enum SignIn {
    /// A configured remote's: every tier of the usual chain.
    Remote(String),
    /// The one stored for a server, for a repository no remote names. `remote`
    /// is any remote on that server: its keychain account is the server's.
    Server { origin: String, remote: String },
}

impl SignIn {
    /// The remote that names the keychain account to forget or save.
    fn remote(&self) -> &str {
        match self {
            Self::Remote(remote) | Self::Server { remote, .. } => remote,
        }
    }

    fn resolve(
        &self,
        repo_root: &Path,
        config: &takewhale_config::Config,
    ) -> (
        takewhale_protocol::Credentials,
        crate::repo::CredentialSource,
    ) {
        match self {
            Self::Remote(name) => crate::repo::resolve_credentials_tiered(repo_root, config, name),
            Self::Server { origin, .. } => crate::repo::resolve_credentials_for_origin(origin),
        }
    }
}

/// `scheme://authority` and the path (with its leading `/`) of a URL.
fn split_authority(url: &str) -> Option<(&str, &str)> {
    let start = url.find("://")? + 3;
    let end = url[start..].find('/').map_or(url.len(), |i| start + i);
    Some(url.split_at(end))
}

/// #251 (F3): the remote whose whole URL, plus `/`, starts the typed one, as
/// `(name, base URL, untouched rest)`. The longest remote URL wins. Scheme and
/// host case, a default port and user info don't count; the path is exact.
fn match_remote<'a>(
    config: &takewhale_config::Config,
    typed: &'a str,
) -> Option<(String, String, &'a str)> {
    let (server, path) = split_authority(typed)?;
    let origin = crate::repo::remote_origin(server)?;
    config
        .remotes
        .iter()
        .filter_map(|(name, r)| {
            let (remote_server, remote_path) = split_authority(r.fetch_url())?;
            let remote_path = remote_path.trim_end_matches('/');
            if remote_path.is_empty()
                || crate::repo::remote_origin(remote_server).as_ref() != Some(&origin)
            {
                return None;
            }
            let rest = path.strip_prefix(remote_path)?.strip_prefix('/')?;
            Some((name, remote_path, rest))
        })
        // Two remotes can share a URL: `origin`, then the first name.
        .max_by_key(|(name, remote_path, _)| {
            (
                remote_path.len(),
                *name == "origin",
                std::cmp::Reverse(*name),
            )
        })
        .map(|(name, remote_path, rest)| (name.clone(), format!("{server}{remote_path}"), rest))
}

/// The file name in the part of a URL after its repository. The first literal
/// `?` starts a query, which is no part of the name and can hold a token; the
/// rest is percent-decoded, so a name with `?` is written `%3F` (and `%` as
/// `%25`), as the desktop app sends it. `#` can be literal. A segment that
/// does not decode to UTF-8 stays as typed; one that decodes to a `/` or a NUL
/// is refused. A bare path, not in a URL, is never read this way.
fn url_file_path(rest: &str) -> Result<String> {
    let segments = rest
        .split('?')
        .next()
        .unwrap_or(rest)
        .split('/')
        .filter(|s| !s.is_empty())
        .map(|s| {
            let name = percent_encoding::percent_decode_str(s)
                .decode_utf8()
                .map_or_else(|_| s.to_string(), |d| d.into_owned());
            if name.contains(['/', '\0']) {
                anyhow::bail!("Remote file path must not encode '/' or NUL: '{s}'");
            }
            Ok(name)
        })
        .collect::<Result<Vec<_>>>()?;
    Ok(segments.join("/"))
}

/// #251 (F3): the sign-in for a repository URL no remote's address starts.
/// Among the remotes on the same scheme, host and port: a remote that is alone
/// on that server, else the server's stored sign-in. A host no remote has gets
/// none.
fn remote_for_url(config: &takewhale_config::Config, typed: &str) -> Option<SignIn> {
    let origin = crate::repo::remote_origin(typed)?;
    let on_host: Vec<&String> = config
        .remotes
        .iter()
        .filter(|(_, r)| crate::repo::host_matches_remote(typed, r.fetch_url()))
        .map(|(name, _)| name)
        .collect();
    match on_host.as_slice() {
        [] => None,
        [name] => Some(SignIn::Remote((*name).clone())),
        [name, ..] => Some(SignIn::Server {
            origin,
            remote: (*name).clone(),
        }),
    }
}

/// Split a full remote URL into `(base_url_including_repo, file_path)`.
/// The repo name is exactly the first path segment (matching the server's
/// `/{repo}/files/{*path}` route); everything after it is the file path.
fn split_repo_url(url_str: &str) -> Result<(String, String)> {
    let (server, path) = split_authority(url_str).ok_or_else(|| {
        anyhow::anyhow!(
            "Invalid URL '{}': missing scheme",
            crate::output::bare_url(url_str)
        )
    })?;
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
    let file_path = url_file_path(&segments.collect::<Vec<_>>().join("/"))?;
    if file_path.is_empty() {
        anyhow::bail!(
            "URL must include a file path after the repository segment '{}' (got '{}')",
            // The segment ends the path, so a fragment can be stuck to it.
            repo.split('#').next().unwrap_or(repo),
            crate::output::bare_url(url_str)
        );
    }
    Ok((format!("{server}/{repo}"), file_path))
}

/// Reject `..` path-traversal components client-side, in addition to
/// whatever the server validates. Backslashes are rejected too since a
/// server on a Windows host could otherwise reinterpret them as separators.
pub(super) fn validate_no_path_traversal(file_path: &str) -> Result<()> {
    validate_no_dotdot(file_path)?;
    // The request drops tab, CR and LF, so `.<tab>.` would act as `..`.
    if file_path.chars().any(char::is_control) {
        anyhow::bail!("Remote file path must not contain control characters: {file_path:?}");
    }
    Ok(())
}

/// [`validate_no_path_traversal`] without the rule for requests: a local read
/// takes any name a tree can hold.
fn validate_no_dotdot(file_path: &str) -> Result<()> {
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

    /// The request drops a tab, so `.<tab>.` would act as `..` and `a<tab>b`
    /// would fetch `ab`.
    #[test]
    fn validate_no_path_traversal_rejects_control_characters() {
        assert!(validate_no_path_traversal("a\tb").is_err());
        assert!(validate_no_path_traversal(".\n./x").is_err());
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
    use super::{SignIn, match_remote, remote_for_url};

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

    fn alone(name: &str) -> Option<SignIn> {
        Some(SignIn::Remote(name.into()))
    }

    #[test]
    fn the_matching_repository_wins_on_a_shared_server() {
        let c = config(&[
            ("origin", "http://h:3000/a"),
            ("studio", "http://h:3000/b/"),
        ]);
        let name = |c: &takewhale_config::Config, url| match_remote(c, url).map(|m| m.0);
        assert_eq!(name(&c, "http://h:3000/b/x").as_deref(), Some("studio"));
        assert_eq!(name(&c, "http://h:3000/a/x").as_deref(), Some("origin"));
        // `/a` is not a prefix of `/ab`.
        assert_eq!(name(&c, "http://h:3000/ab/x"), None);
        // Host case, a default port and user info are the same server.
        let c = config(&[("origin", "http://H:80/a"), ("studio", "http://h/b")]);
        assert_eq!(name(&c, "http://u@h/a/x").as_deref(), Some("origin"));
        // The path is not.
        assert_eq!(name(&c, "http://h/A/x"), None);
    }

    #[test]
    fn remotes_with_one_url_are_picked_by_name() {
        let name =
            |remotes: &[(&str, &str)]| match_remote(&config(remotes), "http://h/r/x").map(|m| m.0);
        let url = "http://h/r";
        let same = [("d", url), ("b", url), ("a", url), ("c", url), ("e", url)];
        assert_eq!(name(&same).as_deref(), Some("a"));
        assert_eq!(
            name(&[("a", url), ("origin", url)]).as_deref(),
            Some("origin")
        );
    }

    #[test]
    fn a_lone_remote_on_the_server_matches_any_repository() {
        let c = config(&[("origin", "http://h:3000/a"), ("other", "http://x:3000/a")]);
        assert_eq!(remote_for_url(&c, "http://h:3000/zzz"), alone("origin"));
    }

    #[test]
    fn two_on_a_server_and_no_repository_match_uses_the_servers_sign_in() {
        let c = config(&[("origin", "http://h:3000/a"), ("studio", "http://h:3000/b")]);
        assert!(matches!(
            remote_for_url(&c, "http://h:3000/c"),
            Some(SignIn::Server { origin, .. }) if origin == "http://h:3000"
        ));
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

/// #251 (F3): whole downloads against a fake server that records each request.
#[cfg(test)]
pub(crate) mod full_url_download_tests {
    use super::DownloadCmd;
    use crate::commands::utils::test_support::REPO_ENV_LOCK;
    use std::sync::{Arc, Mutex};

    /// (request path, `Authorization` header or "")
    pub(crate) type Seen = Arc<Mutex<Vec<(String, String)>>>;

    /// Answers 401 to the `Authorization` value `reject` ("*": to all).
    pub(crate) async fn server(reject: &'static str) -> (String, Seen) {
        let seen = Seen::default();
        let log = seen.clone();
        let app = axum::Router::new().fallback(move |req: axum::extract::Request| {
            let auth = req.headers().get("authorization");
            let auth = auth.map_or("", |v| v.to_str().unwrap()).to_string();
            let status = if reject == "*" || (!reject.is_empty() && auth == reject) {
                axum::http::StatusCode::UNAUTHORIZED
            } else {
                axum::http::StatusCode::OK
            };
            let path = req.uri().path().to_string();
            let body = if path.ends_with("/info/refs") {
                r#"{"refs":[{"name":"refs/heads/main","oid":"0","target":null}],"capabilities":[]}"#
            } else {
                "data"
            };
            log.lock().unwrap().push((path, auth));
            async move { (status, body) }
        });
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        (url, seen)
    }

    /// A repository with these `(name, url, token)` remotes.
    pub(crate) async fn repo(remotes: &[(&str, String, Option<&str>)]) -> tempfile::TempDir {
        let tmp = tempfile::TempDir::new().unwrap();
        std::fs::create_dir(tmp.path().join(".takewhale")).unwrap();
        let mut config = takewhale_config::Config::default();
        for (name, url, token) in remotes {
            let mut remote = takewhale_config::RemoteConfig::new(url.clone());
            remote.token = token.map(str::to_string);
            config.remotes.insert((*name).to_string(), remote);
        }
        config.save(tmp.path()).unwrap();
        takewhale_test_utils::set_var("TAKEWHALE_REPO", tmp.path());
        takewhale_test_utils::remove_var("TAKEWHALE_TOKEN");
        takewhale_test_utils::remove_var("TAKEWHALE_API_KEY");
        tmp
    }

    /// Puts an environment variable back as it was.
    pub(crate) struct Restore(&'static str, Option<std::ffi::OsString>);

    impl Restore {
        pub(crate) fn of(key: &'static str) -> Self {
            Self(key, std::env::var_os(key))
        }
    }

    impl Drop for Restore {
        fn drop(&mut self) {
            match &self.1 {
                Some(v) => takewhale_test_utils::set_var(self.0, v),
                None => takewhale_test_utils::remove_var(self.0),
            }
        }
    }

    /// Download `url` from `main`; give back the first request it made.
    async fn download(url: String, seen: &Seen) -> (String, String) {
        run(url, Some("main"), seen).await;
        seen.lock().unwrap().first().cloned().unwrap_or_default()
    }

    /// Download `url`; `seen` then holds this run's requests only.
    async fn run(url: String, git_ref: Option<&str>, seen: &Seen) {
        seen.lock().unwrap().clear();
        let out = tempfile::TempDir::new().unwrap();
        let cmd = DownloadCmd {
            remote_path: url,
            r#ref: git_ref.map(String::from),
            output: Some(out.path().join("f").to_string_lossy().into_owned()),
            force: false,
            quiet: true,
        };
        let _ = cmd.execute().await;
    }

    fn got(path: &str, auth: &str) -> (String, String) {
        (path.to_string(), auth.to_string())
    }

    #[allow(clippy::await_holding_lock)] // the env lock is held for the whole test
    #[tokio::test]
    async fn a_full_url_finds_its_remote_by_the_whole_address() {
        takewhale_protocol::ensure_crypto_provider();
        let _guard = REPO_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _keyring = Restore::of("TAKEWHALE_NO_KEYRING");
        let _token = Restore::of("TAKEWHALE_TOKEN");
        let _repo_var = Restore::of("TAKEWHALE_REPO");
        takewhale_test_utils::set_var("TAKEWHALE_NO_KEYRING", "1");
        let (a, seen) = server("").await;
        let (foreign, foreign_seen) = server("").await;
        let _repo = repo(&[
            ("outer", format!("{a}/s"), Some("outer")),
            ("origin", format!("{a}/s/repo/"), Some("inner")),
        ])
        .await;

        // A server behind a path prefix; the longest remote URL wins.
        assert_eq!(
            download(format!("{a}/s/repo/d/a.png"), &seen).await,
            got("/s/repo/files/d/a.png", "Bearer inner")
        );
        // The desktop's encoding of a real "?", "%" and "#" in a name.
        assert_eq!(
            download(format!("{a}/s/repo/a%3Fb%25%23.png"), &seen).await,
            got("/s/repo/files/a%3Fb%25%23.png", "Bearer inner")
        );
        // A query is no part of the name.
        assert_eq!(
            download(format!("{a}/s/repo/a.png?token=made-up"), &seen).await,
            got("/s/repo/files/a.png", "Bearer inner")
        );
        // Bytes that are not UTF-8 stay as typed.
        assert_eq!(
            download(format!("{a}/s/repo/a%ff.png"), &seen).await,
            got("/s/repo/files/a%25ff.png", "Bearer inner")
        );
        // A "%" that starts no escape stays.
        assert_eq!(
            download(format!("{a}/s/repo/100%.png"), &seen).await,
            got("/s/repo/files/100%25.png", "Bearer inner")
        );
        // An encoded traversal, separator or NUL is refused before any request.
        for name in [
            "%2e%2e/x",
            "a%5cb",
            "d%2f..%2f..%2fx",
            "a%2fb",
            "a%00b",
            ".%09./x",
        ] {
            assert_eq!(
                download(format!("{a}/s/repo/{name}"), &seen).await,
                Default::default(),
                "{name}"
            );
        }
        // A host no remote has gets nothing.
        takewhale_test_utils::set_var("TAKEWHALE_TOKEN", "env");
        assert_eq!(
            download(format!("{foreign}/s/a.png"), &foreign_seen).await,
            got("/s/files/a.png", "")
        );
        assert!(
            foreign_seen
                .lock()
                .unwrap()
                .iter()
                .all(|(_, h)| h.is_empty())
        );
        takewhale_test_utils::remove_var("TAKEWHALE_TOKEN");
    }

    /// The mock keychain. Linux CI has no secret service to start from.
    #[cfg(any(windows, target_os = "macos"))]
    #[allow(clippy::await_holding_lock)] // the env lock is held for the whole test
    #[tokio::test]
    async fn a_shared_server_uses_and_forgets_only_its_own_sign_in() {
        takewhale_protocol::ensure_crypto_provider();
        let _guard = REPO_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _keyring = Restore::of("TAKEWHALE_NO_KEYRING");
        let _token = Restore::of("TAKEWHALE_TOKEN");
        let _repo_var = Restore::of("TAKEWHALE_REPO");
        takewhale_test_utils::remove_var("TAKEWHALE_NO_KEYRING");
        // Start the OS store first, so that it cannot replace the mock.
        keyring::Entry::store_status().as_ref().unwrap();
        keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());

        let (a, a_seen) = server("").await;
        let (b, b_seen) = server("*").await;
        let (c, c_seen) = server("Bearer old").await;
        let saved = |url: &str| {
            let entry = keyring::Entry::new("takewhale", url).unwrap();
            entry.get_password().ok()
        };
        let save = |url: &str, v: &str| {
            let entry = keyring::Entry::new("takewhale", url).unwrap();
            entry.set_password(v).unwrap();
        };
        save(&a, "bearer:aaa");
        save(&b, "bearer:bbb");
        // An expired sign-in, and behind it the one under the old full-URL key.
        save(&c, "bearer:old");
        let c_repo = format!("{c}/r");
        save(&c_repo, "bearer:new");
        let _repo = repo(&[
            ("origin", format!("{a}/one"), Some("config-one")),
            ("two", format!("{a}/two"), Some("config-two")),
            ("three", format!("{b}/three"), None),
            ("four", format!("{b}/four"), None),
            ("five", c_repo.clone(), None),
        ])
        .await;

        // A third repository on a shared server: the server's sign-in.
        assert_eq!(
            download(format!("{a}/third/x.png"), &a_seen).await,
            got("/third/files/x.png", "Bearer aaa")
        );
        takewhale_test_utils::set_var("TAKEWHALE_TOKEN", "env");
        assert_eq!(
            download(format!("{a}/third/x.png"), &a_seen).await,
            got("/third/files/x.png", "Bearer env")
        );
        takewhale_test_utils::remove_var("TAKEWHALE_TOKEN");

        // A 401 from server B drops B's sign-in and leaves A's.
        assert_eq!(
            download(format!("{b}/third/x.png"), &b_seen).await,
            got("/third/files/x.png", "Bearer bbb")
        );
        assert_eq!(saved(&b), None);
        assert_eq!(saved(&a).as_deref(), Some("bearer:aaa"));
        assert!(
            b_seen
                .lock()
                .unwrap()
                .iter()
                .all(|(_, h)| h != "Bearer aaa"),
            "A's token reached B"
        );

        // Without `--ref` the ref lookup meets the 401 first: the expired
        // sign-in is dropped there too and the next one is used.
        run(format!("{c}/r/x.png"), None, &c_seen).await;
        assert_eq!(
            *c_seen.lock().unwrap(),
            [
                got("/r/info/refs", "Bearer old"),
                got("/r/info/refs", "Bearer new"),
                got("/r/files/x.png", "Bearer new"),
            ]
        );
        // A second 401 is the answer.
        save(&b, "bearer:bbb");
        run(format!("{b}/third/x.png"), None, &b_seen).await;
        assert_eq!(
            *b_seen.lock().unwrap(),
            [
                got("/third/info/refs", "Bearer bbb"),
                got("/third/info/refs", ""),
            ]
        );
    }
}
