// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Repository utilities for Takewhale CLI
//!
//! Shared utilities for repository discovery, path handling, and storage backend creation.

use anyhow::{Context, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use takewhale_storage::StorageBackend;
use takewhale_versioning::{ObjectDatabase, RefDatabase};

/// Drop a Windows verbatim prefix (`\\?\C:\x` to `C:\x`, `\\?\UNC\h\s` to
/// `\\h\s`). `dunce` keeps the prefix for paths over 260 characters, reserved
/// names (`aux.txt`) and trailing dots; the repository root never carries it,
/// so a plain `strip_prefix` between the two fails (BUG-008).
fn strip_verbatim(p: &Path) -> PathBuf {
    let s = p.to_string_lossy();
    if let Some(rest) = s.strip_prefix(r"\\?\UNC\") {
        PathBuf::from(format!(r"\\{rest}"))
    } else if let Some(rest) = s.strip_prefix(r"\\?\") {
        PathBuf::from(rest)
    } else {
        p.to_path_buf()
    }
}

/// The one way to turn an absolute path into the repo-relative, `/`-separated
/// path that goes into the index and trees.
///
/// Both sides are brought to the same form first. A path that is not under
/// `repo_root`, or whose result is absolute or contains `..`, is an error:
/// falling back to the absolute path stored the user's local folder in history
/// and made every later checkout of that version fail (BUG-008).
pub fn repo_relative(repo_root: &Path, abs: &Path) -> Result<PathBuf> {
    let root = strip_verbatim(repo_root);
    let abs_plain = strip_verbatim(abs);
    let rel = abs_plain.strip_prefix(&root).map_err(|_| {
        anyhow::anyhow!(
            "'{}' is not inside the repository at '{}'",
            abs.display(),
            repo_root.display()
        )
    })?;
    if rel.as_os_str().is_empty() {
        anyhow::bail!(
            "'{}' is the repository folder itself, not a file",
            abs.display()
        );
    }
    // A backslash is a separator only on Windows; elsewhere it is a legal
    // name character.
    let rel = rel.to_string_lossy();
    let rel = if cfg!(windows) {
        rel.replace('\\', "/")
    } else {
        rel.into_owned()
    };
    takewhale_versioning::check_tracked_path(&rel)
        .map_err(|e| anyhow::anyhow!("'{}' cannot be tracked: {e}", abs.display()))?;
    Ok(PathBuf::from(rel))
}

/// A pathspec as a repo-relative scope string: `""` for the repository folder
/// itself (everything), else the `/`-separated relative path. `.` and `..` are
/// resolved lexically first. `None` if it lies outside the repository.
pub fn repo_scope(repo_root: &Path, path: &Path) -> Option<String> {
    use std::path::Component;
    let mut clean = PathBuf::new();
    for c in path.components() {
        match c {
            Component::ParentDir => {
                clean.pop();
            }
            Component::CurDir => {}
            other => clean.push(other.as_os_str()),
        }
    }
    // An existing path is judged in its canonical spelling, so the repository
    // folder written in another letter case (Windows) is still the root.
    let clean = if clean.exists() {
        dunce::canonicalize(&clean).unwrap_or(clean)
    } else {
        clean
    };
    if strip_verbatim(&clean) == strip_verbatim(repo_root) {
        return Some(String::new());
    }
    repo_relative(repo_root, &clean)
        .ok()
        .map(|p| p.to_string_lossy().into_owned())
}

/// Normalize a file path to a repo-relative path with forward slashes.
///
/// Handles `./`, `.\`, backslash separators, and non-canonical paths by:
/// 1. Attempting `dunce::canonicalize()` + [`repo_relative`]
/// 2. Falling back to manual normalization if canonicalization fails
///
/// A relative `path` is taken to already be repo-relative. An absolute path
/// outside `repo_root` is an error, never returned as-is.
///
/// # Arguments
/// * `path` - The path to normalize (absolute or relative)
/// * `repo_root` - The canonicalized repository root
///
/// # Returns
/// A repo-relative `PathBuf` with forward slashes (e.g. `dir/file.txt`)
pub fn normalize_path(path: &Path, repo_root: &Path) -> Result<PathBuf> {
    // Try canonicalize + repo_relative first (handles symlinks, 8.3 names, etc.)
    if let Ok(abs) = dunce::canonicalize(path)
        && let Ok(rel) = repo_relative(repo_root, &abs)
    {
        return Ok(rel);
    }

    // Fallback: manual normalization
    let s = path.to_string_lossy();

    // Strip leading ./ or .\ prefix
    let stripped = s
        .strip_prefix("./")
        .or_else(|| s.strip_prefix(".\\"))
        .unwrap_or(&s);

    // Normalize separators and collect components to resolve .. etc.
    let normalized = stripped.replace('\\', "/");
    let clean: PathBuf = Path::new(&normalized).components().collect();

    if clean.is_absolute() || strip_verbatim(&clean) != clean {
        repo_relative(repo_root, &clean)
    } else {
        let rel = clean.to_string_lossy().replace('\\', "/");
        takewhale_versioning::check_tracked_path(&rel)
            .map_err(|e| anyhow::anyhow!("'{}' cannot be tracked: {e}", path.display()))?;
        Ok(PathBuf::from(rel))
    }
}

/// Refuse, before anything is written, to build on an index or commits that
/// hold an absolute or `..` path (left by releases before BUG-008 was fixed).
/// Without this the same refusal fires at tree-write time, after refs or
/// merge/rebase state may already have moved. The error names the path and the
/// way out (`takewhale add --all`, or `takewhale reset -- PATH`).
pub async fn ensure_no_unsafe_paths(
    odb: &ObjectDatabase,
    repo_root: &Path,
    commits: &[takewhale_versioning::Oid],
) -> Result<()> {
    let index = takewhale_versioning::Index::load(repo_root)?;
    for e in index.entries() {
        takewhale_versioning::check_tracked_path(&e.path.to_string_lossy())
            .map_err(|e| anyhow::anyhow!("The staging area holds an unsafe path: {e}"))?;
    }
    for oid in commits {
        let commit = takewhale_versioning::Commit::deserialize(&odb.read(oid).await?)?;
        let tree = takewhale_versioning::Tree::deserialize(&odb.read(&commit.tree).await?)?;
        for entry in tree.iter() {
            takewhale_versioning::check_tracked_path(&entry.name).map_err(|e| {
                anyhow::anyhow!("Commit {} holds an unsafe path: {e}", oid.to_hex())
            })?;
        }
        // Checkout's own rules, so the refusal comes before any state moves.
        takewhale_versioning::CheckoutManager::new(odb, repo_root)
            .check_version(oid)
            .await
            .map_err(|e| anyhow::anyhow!("Commit {} holds an unsafe path: {e:#}", oid.to_hex()))?;
    }
    Ok(())
}

/// True when `dir` holds a `.takewhale` folder. An empty one is a half-deleted
/// repository, not a new one, so it is an error (IMP-021).
fn has_repo_dir(dir: &Path) -> Result<bool> {
    let m = dir.join(".takewhale");
    if !m.exists() {
        return Ok(false);
    }
    if m.read_dir().is_ok_and(|mut d| d.next().is_none()) {
        anyhow::bail!(
            "The .takewhale folder in {} is empty. This repository is damaged or incomplete.",
            dir.display()
        );
    }
    Ok(true)
}

/// Find the root of the Takewhale repository by walking up from current directory.
///
/// # Returns
/// - `Ok(PathBuf)` - Path to repository root (directory containing `.takewhale`)
/// - `Err` - If not inside a Takewhale repository
///
/// # Example
/// ```no_run
/// use takewhale_cli::repo::find_repo_root;
///
/// let root = find_repo_root()?;
/// println!("Repository at: {}", root.display());
/// # Ok::<(), anyhow::Error>(())
/// ```
pub fn find_repo_root() -> Result<PathBuf> {
    // Honor -C flag (stored as TAKEWHALE_REPO env var by main.rs)
    if let Ok(repo_path) = std::env::var("TAKEWHALE_REPO") {
        let path = PathBuf::from(&repo_path);
        // Try as-is first
        if has_repo_dir(&path)? {
            return Ok(path);
        }
        // Try canonicalized
        if let Ok(canonical) = dunce::canonicalize(&path)
            && has_repo_dir(&canonical)?
        {
            return Ok(canonical);
        }
        // Walk up from the given path
        return find_repo_root_from(&path);
    }

    let mut current = std::env::current_dir()?;

    loop {
        if has_repo_dir(&current)? {
            return Ok(current);
        }

        if !current.pop() {
            anyhow::bail!("Not a takewhale repository (or any parent up to mount point)");
        }
    }
}

/// Find repository root from a specific starting path.
///
/// # Arguments
/// * `start` - Starting directory to search from
///
/// # Returns
/// - `Ok(PathBuf)` - Path to repository root
/// - `Err` - If not inside a Takewhale repository
pub fn find_repo_root_from(start: &std::path::Path) -> Result<PathBuf> {
    let mut current = start.to_path_buf();

    loop {
        if has_repo_dir(&current)? {
            return Ok(current);
        }

        if !current.pop() {
            anyhow::bail!("Not a takewhale repository (or any parent up to mount point)");
        }
    }
}

/// Which credential-resolution tier answered (I11). Threaded through so a
/// 401 can invalidate specifically the OS-keychain cache without touching
/// an env var or an explicit `config.toml` value — those are the user's own
/// stated intent, and a failed request must never silently erase them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialSource {
    Env,
    Config,
    Keychain,
    None,
}

/// Resolve client credentials for talking to `remote_name` (M2 client auth,
/// OS-keychain tier added for I10, reordered + origin-keyed for I11).
///
/// A secret goes only to the origin (scheme, host, port) it was saved for, so
/// `url` is the address this command contacts, never a remote's name alone.
///
/// Precedence: env `TAKEWHALE_TOKEN` / `TAKEWHALE_API_KEY` → explicit
/// per-remote config (`remotes.<name>.token` / `.api_key` in config.toml) →
/// OS keychain (skipped entirely if `TAKEWHALE_NO_KEYRING` is set) → `None`.
/// `token` wins over `api_key` within the config tier if a remote somehow
/// has both set. Threaded into `ProtocolClient::with_credentials` by every
/// remote command (fetch, pull, push, clone, download, lock).
///
/// The config tier now outranks the keychain (I11): an explicitly
/// configured token is the operator's stated intent and must beat an opaque
/// write-cache — see [`remember_credentials`] for why the keychain is a
/// cache, not a source of truth. Env still wins over both, matching
/// `credentials_resolution_test.rs`'s "env beats config" assertion.
///
/// Missing/no remote entry (e.g. `clone`, which has no repo config yet) or
/// unknown `remote_name` falls straight through to the next tier.
///
/// Callers should follow up with [`remember_credentials`] once these
/// credentials have been accepted by the server, so the next invocation can
/// skip straight to the (faster, no file/env lookup) keychain tier. On a
/// 401, callers should use [`resolve_credentials_tiered`] instead so they
/// have a [`CredentialSource`] to pass to [`invalidate_on_unauthorized`].
pub fn resolve_credentials(
    repo_root: &Path,
    config: &takewhale_config::Config,
    remote_name: &str,
    url: &str,
) -> takewhale_protocol::Credentials {
    resolve_credentials_tiered(repo_root, config, remote_name, url).0
}

/// The env tier: `TAKEWHALE_TOKEN`, then `TAKEWHALE_API_KEY` (blank = unset).
pub(crate) fn env_credentials() -> Option<takewhale_protocol::Credentials> {
    let var = |k| {
        std::env::var(k)
            .ok()
            .filter(|v: &String| !v.trim().is_empty())
    };
    var("TAKEWHALE_TOKEN")
        .map(takewhale_protocol::Credentials::Bearer)
        .or_else(|| var("TAKEWHALE_API_KEY").map(takewhale_protocol::Credentials::ApiKey))
}

/// Like [`resolve_credentials`], but also returns which tier answered — the
/// [`CredentialSource`] a caller needs to invalidate the keychain (and only
/// the keychain) on a 401 via [`invalidate_on_unauthorized`].
pub fn resolve_credentials_tiered(
    repo_root: &Path,
    config: &takewhale_config::Config,
    remote_name: &str,
    url: &str,
) -> (takewhale_protocol::Credentials, CredentialSource) {
    if let Some(creds) = env_credentials() {
        return (creds, CredentialSource::Env);
    }
    // A config secret belongs to the server of the remote's `url`. A push or
    // fetch address on another server does not get it.
    if let Some(remote) = config.remotes.get(remote_name)
        && host_matches_remote(url, &remote.url)
    {
        if let Some(token) = remote.token.as_deref().filter(|t| !t.trim().is_empty()) {
            warn_if_config_world_readable(repo_root);
            return (
                takewhale_protocol::Credentials::Bearer(token.to_string()),
                CredentialSource::Config,
            );
        }
        if let Some(key) = remote.api_key.as_deref().filter(|k| !k.trim().is_empty()) {
            warn_if_config_world_readable(repo_root);
            return (
                takewhale_protocol::Credentials::ApiKey(key.to_string()),
                CredentialSource::Config,
            );
        }
    }
    if !keyring_disabled()
        && let Some(creds) = keyring_read_with_migration(url)
    {
        return (creds, CredentialSource::Keychain);
    }
    (
        takewhale_protocol::Credentials::None,
        CredentialSource::None,
    )
}

/// True if the OS-keychain tier should be skipped entirely (opt-out knob,
/// I10) — resolution behaves exactly as it did before this feature existed.
fn keyring_disabled() -> bool {
    std::env::var_os("TAKEWHALE_NO_KEYRING").is_some()
}

/// Service name every Takewhale keychain entry is stored under. Shared with
/// `encryption.rs`, which keys the at-rest master key under the same service.
pub(crate) const KEYRING_SERVICE: &str = "takewhale";

/// scheme+host+port for a remote URL — the shared "origin" normalization
/// used both as the keychain account key (I11, below) and to gate
/// credential attachment in `download`'s full-URL mode. Port is
/// the explicit port if given, else the scheme's well-known default
/// (80/443/...); a URL failing to parse or
/// missing a host yields `None` (the credential gate then matches nothing;
/// the keychain key falls back to the bare URL string).
pub(crate) fn remote_origin(url_str: &str) -> Option<String> {
    let url = url::Url::parse(url_str).ok()?;
    let host = url.host_str()?;
    let port = url.port_or_known_default()?;
    Some(format!("{}://{}:{}", url.scheme(), host, port))
}

/// Keychain account key (I11): the *origin* (scheme+host+port) of the
/// contacted URL, else the text itself. Keying by origin rather than the full
/// URL means one `auth login` covers every repo on the same server — and lets
/// `clone` find a credential before any repo-local config exists.
fn keyring_account(url: &str) -> String {
    remote_origin(url).unwrap_or_else(|| url.to_string())
}

/// Read a previously-stored credential from the OS keychain. Any failure —
/// locked/unavailable keychain service, missing entry, corrupt payload —
/// degrades silently to `None`: a broken keyring must never break a
/// push/fetch that would otherwise work off env or config.toml.
fn keyring_read(account: &str) -> Option<takewhale_protocol::Credentials> {
    let entry = keyring::Entry::new(KEYRING_SERVICE, account).ok()?;
    let stored = entry.get_password().ok()?;
    let (kind, value) = stored.split_once(':')?;
    match kind {
        "bearer" => Some(takewhale_protocol::Credentials::Bearer(value.to_string())),
        "apikey" => Some(takewhale_protocol::Credentials::ApiKey(value.to_string())),
        _ => None,
    }
}

/// Read the keychain tier with I11's origin migration: try the origin-keyed
/// account first, then (only if that key differs) the legacy full-URL
/// account. A legacy hit is written under the origin key and the legacy
/// entry removed, so migration happens exactly once per remote — every
/// failure along the way (parse, keyring I/O) degrades silently, same as
/// [`keyring_read`] itself.
fn keyring_read_with_migration(url: &str) -> Option<takewhale_protocol::Credentials> {
    let origin_account = keyring_account(url);
    if let Some(creds) = keyring_read(&origin_account) {
        return Some(creds);
    }
    // Pre-I11 entries were keyed by the full URL.
    if url == origin_account {
        return None;
    }
    let creds = keyring_read(url)?;
    if let Some(payload) = credential_payload(&creds)
        && let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, &origin_account)
    {
        let _ = entry.set_password(&payload);
    }
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, url) {
        let _ = entry.delete_credential();
    }
    Some(creds)
}

/// Serialize a credential into the `"<kind>:<value>"` keychain payload
/// format read back by [`keyring_read`]. `None` for `Credentials::None`,
/// which is never itself written to the keychain.
fn credential_payload(creds: &takewhale_protocol::Credentials) -> Option<String> {
    match creds {
        takewhale_protocol::Credentials::Bearer(t) => Some(format!("bearer:{t}")),
        takewhale_protocol::Credentials::ApiKey(k) => Some(format!("apikey:{k}")),
        takewhale_protocol::Credentials::None => None,
    }
}

/// What became of a credential handed to the OS keychain.
#[derive(Debug)]
pub enum Remembered {
    Saved,
    /// Not tried: saving is switched off, a credential variable is in effect,
    /// or there is nothing to save.
    Off,
    /// The keychain refused; holds its reason.
    Failed(String),
}

fn save_in_keychain(account: &str, creds: &takewhale_protocol::Credentials) -> Remembered {
    let Some(payload) = credential_payload(creds) else {
        return Remembered::Off;
    };
    match keyring::Entry::new(KEYRING_SERVICE, account).and_then(|e| e.set_password(&payload)) {
        Ok(()) => Remembered::Saved,
        Err(e) if keyring_read(account).is_some() => Remembered::Failed(format!(
            "{e}. An earlier sign-in for this server may still be used"
        )),
        Err(e) => Remembered::Failed(e.to_string()),
    }
}

/// What became of a sign-out.
#[derive(Debug)]
pub enum Forgotten {
    Removed,
    /// There was no entry.
    Nothing,
    /// Saving is switched off, so nothing is saved.
    Off,
    /// The keychain did not delete it; holds its reason.
    Failed(String),
}

fn delete_from_keychain(account: &str) -> Forgotten {
    match keyring::Entry::new(KEYRING_SERVICE, account).and_then(|e| e.delete_credential()) {
        Ok(()) => Forgotten::Removed,
        Err(keyring::Error::NoEntry) => Forgotten::Nothing,
        Err(e) => Forgotten::Failed(e.to_string()),
    }
}

/// Write-through: persist `creds` into the OS keychain after the server has
/// accepted a request made with them, so the next command for this remote
/// resolves straight from the keychain tier when env/config don't provide
/// one (I11: the keychain tier is checked *after* config now, so this is
/// purely a fallback cache — it no longer risks shadowing a subsequently
/// fixed `config.toml`/env value).
///
/// Call only after a successful (non-error) response — never speculatively.
/// Best-effort, the same "never break a working command" rule as the read
/// side: only `auth login`/`register` look at the answer.
///
/// ponytail: re-writing a value that was itself just read from the keychain
/// is a harmless idempotent no-op, so every call site can call this
/// unconditionally after success without checking [`CredentialSource`] first.
pub fn remember_credentials(url: &str, creds: &takewhale_protocol::Credentials) -> Remembered {
    // Env credentials are per-process (a CI job, a script). Env outranks every
    // other tier, so if one is set it is what `creds` came from: caching it
    // would overwrite the user's own sign-in for this server.
    if keyring_disabled() || env_credentials().is_some() {
        return Remembered::Off;
    }
    save_in_keychain(&keyring_account(url), creds)
}

/// Store credentials directly under an explicit server origin, bypassing
/// remote-name/config resolution entirely (`takewhale auth login`/`register`,
/// which may run before any repo — and therefore any `remotes.<name>`
/// config — exists). Once a repo is later cloned from that same origin,
/// [`remember_credentials`]'s normal per-remote path reads back from this
/// same keychain entry, since both key by origin (I11).
pub fn remember_credentials_for_origin(
    origin: &str,
    creds: &takewhale_protocol::Credentials,
) -> Remembered {
    if keyring_disabled() {
        return Remembered::Off;
    }
    save_in_keychain(origin, creds)
}

/// Store an explicit remote bearer token in the OS keychain (never in
/// config.toml). Unlike [`remember_credentials`] this is not best-effort: a
/// missing keychain (`TAKEWHALE_NO_KEYRING`, headless box without a secret
/// service) is an error, so the token is never silently written in plaintext.
pub fn store_remote_token(url: &str, token: &str) -> anyhow::Result<()> {
    let unavailable = |why: String| {
        crate::output::CodedError::new(
            "keychain_unavailable",
            format!(
                "cannot store the remote token: {why}. Tokens are kept in the OS keychain, \
                 not config.toml; set TAKEWHALE_TOKEN instead, or run where a keychain is available"
            ),
        )
    };
    if keyring_disabled() {
        return Err(unavailable("the keychain is disabled (TAKEWHALE_NO_KEYRING)".into()).into());
    }
    keyring::Entry::new(KEYRING_SERVICE, &keyring_account(url))
        .and_then(|e| e.set_password(&format!("bearer:{token}")))
        .map_err(|e| unavailable(e.to_string()))?;
    Ok(())
}

/// Resolve credentials for a bare server origin, with no repo/config
/// context: env `TAKEWHALE_TOKEN`/`TAKEWHALE_API_KEY`, then the OS keychain
/// keyed by `origin`, then `None`. Used by `takewhale auth *` when given an
/// explicit `--server` (or run outside any repository) — there is no
/// `remotes.<name>` to consult in that case, so this is a smaller tier chain
/// than [`resolve_credentials_tiered`], not a replacement for it: inside a
/// repo with no `--server` override, callers should still resolve against
/// the repo's own `origin` remote via [`resolve_credentials_tiered`] so the
/// config tier and legacy-key migration keep working.
pub fn resolve_credentials_for_origin(
    origin: &str,
) -> (takewhale_protocol::Credentials, CredentialSource) {
    if let Some(creds) = env_credentials() {
        return (creds, CredentialSource::Env);
    }
    if !keyring_disabled()
        && let Some(creds) = keyring_read(origin)
    {
        return (creds, CredentialSource::Keychain);
    }
    (
        takewhale_protocol::Credentials::None,
        CredentialSource::None,
    )
}

/// Delete the keychain entry stored under `origin` directly (`takewhale auth
/// logout` with no local repo/remote context, or an explicit `--server`).
pub fn forget_credentials_for_origin(origin: &str) -> Forgotten {
    if keyring_disabled() {
        return Forgotten::Off;
    }
    delete_from_keychain(origin)
}

/// Delete both the origin-keyed and (if different) legacy full-URL-keyed
/// keychain entries for `url` (`takewhale auth logout` run inside a
/// repo). Both are tried; a failure of either is the answer.
pub fn forget_credentials(url: &str) -> Forgotten {
    if keyring_disabled() {
        return Forgotten::Off;
    }
    let origin_account = keyring_account(url);
    let origin = delete_from_keychain(&origin_account);
    if url == origin_account {
        return origin;
    }
    match (origin, delete_from_keychain(url)) {
        (Forgotten::Failed(why), _) | (_, Forgotten::Failed(why)) => Forgotten::Failed(why),
        (Forgotten::Removed, _) | (_, Forgotten::Removed) => Forgotten::Removed,
        _ => Forgotten::Nothing,
    }
}

/// True if the server answered 401 Unauthorized (a typed `HttpError` anywhere
/// in the chain).
fn is_unauthorized(err: &anyhow::Error) -> bool {
    err.chain().any(|c| {
        c.downcast_ref::<takewhale_protocol::http_error::HttpError>()
            .is_some_and(|h| h.status == 401)
    })
}

/// True if a 401 observed on a call made with `source` credentials should
/// invalidate the keychain: only when `source` is
/// [`CredentialSource::Keychain`] — an env var or an explicit config.toml
/// token is the user's own stated intent and must never be silently erased
/// by a failed request; only the opaque write-cache is safe to blow away
/// automatically. Split out from [`invalidate_on_unauthorized`] so the
/// decision can be unit-tested without touching a real keychain.
fn should_invalidate_keychain(source: CredentialSource, err: &anyhow::Error) -> bool {
    source == CredentialSource::Keychain && is_unauthorized(err)
}

/// On a 401 whose credential came from the keychain, delete that keychain
/// entry so the next [`resolve_credentials`]/[`resolve_credentials_tiered`]
/// call for this remote falls through to the next tier instead of reusing
/// the same bad cached value forever (I11). Returns `true` if it
/// invalidated anything — callers should then re-resolve and retry the call
/// once. No-op (`false`) for every other tier or non-401 error.
pub fn invalidate_on_unauthorized(
    url: &str,
    source: CredentialSource,
    err: &anyhow::Error,
) -> bool {
    if !should_invalidate_keychain(source, err) {
        return false;
    }
    if let Ok(entry) = keyring::Entry::new(KEYRING_SERVICE, &keyring_account(url)) {
        let _ = entry.delete_credential();
    }
    true
}

/// The old origin, if a remote that moves from `old` to `new` leaves the
/// server its config secret belongs to. A URL with no origin counts as moved.
pub fn left_origin(old: &str, new: &str) -> Option<String> {
    if old == new || host_matches_remote(old, new) {
        return None;
    }
    Some(remote_origin(old).unwrap_or_else(|| crate::output::bare_url(old)))
}

/// The one line that says a config secret was removed by a move.
pub fn sign_in_removed(origin: &str, remote_name: &str, new_url: &str) -> String {
    let new = remote_origin(new_url).unwrap_or_else(|| crate::output::bare_url(new_url));
    format!(
        "The sign-in for {origin} was removed from '{remote_name}'. Sign in again: \
         takewhale auth login --server {new}"
    )
}

/// True if both URLs have the same origin (see [`remote_origin`]); either one
/// failing to parse is no match (fail closed). `download` uses it to find the
/// remotes on a typed URL's server.
pub fn host_matches_remote(typed_url: &str, remote_url: &str) -> bool {
    match (remote_origin(typed_url), remote_origin(remote_url)) {
        (Some(a), Some(b)) => a == b,
        _ => false,
    }
}

/// Best-effort warning when a credential was just read from a config.toml
/// that's readable by group/other. Unix-only (real permission bits); on
/// Windows this is a no-op rather than shelling out to `icacls` for a
/// one-line advisory — add real ACL inspection if this ever matters more
/// than a nudge.
#[cfg(unix)]
fn warn_if_config_world_readable(repo_root: &Path) {
    use std::os::unix::fs::PermissionsExt;
    let config_path = repo_root.join(".takewhale").join("config.toml");
    if let Ok(meta) = std::fs::metadata(&config_path)
        && meta.permissions().mode() & 0o077 != 0
    {
        eprintln!(
            "warning: {} is readable by group/other and may contain a remote token or API key — consider `chmod 600` on it",
            config_path.display()
        );
    }
}

#[cfg(not(unix))]
fn warn_if_config_world_readable(_repo_root: &Path) {
    // ponytail: best-effort only, see doc comment above.
}

/// Determine the effective repo namespace (layout v2): env override wins,
/// then the value persisted in config.toml at init/clone time, then a
/// sanitized basename of the repo root as a last-resort fallback for repos
/// whose config predates `repo_namespace` (never written on disk in that
/// case — recomputed identically every time, since repo root doesn't move).
fn resolve_repo_namespace(repo_root: &Path, config: &takewhale_config::Config) -> String {
    if let Ok(ns) = std::env::var("TAKEWHALE_REPO_NAMESPACE")
        && !ns.trim().is_empty()
    {
        return takewhale_storage::sanitize_namespace(&ns);
    }
    if let Some(ns) = &config.repo_namespace
        && !ns.trim().is_empty()
    {
        return takewhale_storage::sanitize_namespace(ns);
    }
    // Canonicalize first: callers may pass `.` (fsck/verify `--path` default)
    // or a `..`-ending path, neither of which has a file name.
    let canonical = dunce::canonicalize(repo_root).unwrap_or_else(|_| repo_root.to_path_buf());
    let basename = canonical
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "repo".to_string());
    takewhale_storage::sanitize_namespace(&basename)
}

/// Resolve this repository's identity (namespace-collision guard, M2).
///
/// Returns the `repo_id` persisted in `config.repo_id`. For configs written
/// before this field existed (`None`), generates a fresh one and writes it
/// back to `config.toml` immediately — "generate-and-write on first open" —
/// so the value is stable across subsequent invocations rather than being
/// silently unowned or regenerated every run (which would make the
/// collision guard useless: a marker adopted with a throwaway id would
/// mismatch on the very next open).
async fn resolve_repo_id(repo_root: &Path, config: &takewhale_config::Config) -> Result<String> {
    if let Some(id) = &config.repo_id
        && !id.trim().is_empty()
    {
        return Ok(id.clone());
    }
    let id = takewhale_storage::generate_repo_id();
    let mut updated = config.clone();
    updated.repo_id = Some(id.clone());
    updated
        .save(repo_root)
        .context("Failed to persist newly generated repo_id to config.toml")?;
    Ok(id)
}

/// The remote a command uses when none is named (#251): the current
/// branch's upstream remote while the config still has it, else `origin`.
/// So after `remote rename origin other`, `push` and `pull` follow the
/// branch to `other`.
pub async fn default_remote(repo_root: &Path) -> String {
    let Ok(config) = takewhale_config::Config::load(repo_root).await else {
        return "origin".to_string();
    };
    let head = RefDatabase::new(repo_root.join(".takewhale"))
        .read("HEAD")
        .await
        .ok();
    head.and_then(|h| h.target)
        .and_then(|t| t.strip_prefix("refs/heads/").map(str::to_string))
        .and_then(|branch| {
            config
                .get_branch_upstream(&branch)
                .map(|(remote, _)| remote.to_string())
        })
        .filter(|remote| config.remotes.contains_key(remote))
        .unwrap_or_else(|| "origin".to_string())
}

/// Create the appropriate storage backend based on repository config.
///
/// Reads `.takewhale/config.toml` to determine backend type (filesystem, S3, Azure, GCS).
/// Falls back to local filesystem if config is missing or uses default storage.
///
/// Layout v2: the returned backend is always wrapped in
/// [`takewhale_storage::NamespacedBackend`] so every key is transparently
/// prefixed `"<repo_namespace>/"` — this is one of exactly two production
/// construction sites (the other is the server's `build_storage_backend`);
/// every backend arm below funnels through the same wrap-before-return path.
///
/// # Arguments
/// * `repo_root` - Root of the takewhale repository (parent of .takewhale/)
///
/// # Returns
/// An `Arc<dyn StorageBackend>` configured per the repository's config.toml
pub async fn create_storage_backend(repo_root: &Path) -> Result<Arc<dyn StorageBackend>> {
    // BUG-003: opening storage creates files (config, layout marker). Only
    // `init` and `clone` build `.takewhale` first; every other caller must
    // already be inside a repository, or a read command would invent one.
    if !repo_root.join(".takewhale").is_dir() {
        anyhow::bail!("Not a takewhale repository: {}", repo_root.display());
    }
    // DC-7/D3: the at-rest key is installed once per process, from the root
    // `find_repo_root()` walks *upward* to. Every local ODB gets its storage
    // from here, so this is the one place that can tell whether the repository
    // about to be opened is the one that key belongs to. It is not: `takewhale
    // clone <url> sub` run inside an encrypted repo would seal `sub`'s objects
    // under the outer repo's key, and `sub` gets no key file of its own.
    // Checked before any I/O — a guard after the first write is not a guard.
    //
    // The unlock comes first: it is deferred to here (see
    // `encryption::install_armed_key`) so commands that never build storage do
    // not pay for a key they never use, which means the scope check has to run
    // after it or it would have nothing installed to compare against.
    crate::encryption::install_armed_key()?;
    takewhale_compression::ensure_key_scope(repo_root)?;

    let takewhale_dir = repo_root.join(".takewhale");

    // `Config::load` already returns the default when config.toml is absent,
    // so an `Err` here means the file EXISTS and could not be read — and that
    // must not be swallowed.
    //
    // It used to be (`.unwrap_or_default()`), and the consequence was silent
    // repository damage rather than a failed command: a default config has no
    // `repo_namespace`, no `repo_id` and `cdc_seed = 0`, so `resolve_repo_id`
    // below would mint a fresh id and PERSIST the whole default config over the
    // real one. The repo lost its chunking seed (changing every future chunk
    // boundary), its storage namespace (pointing writes at a different prefix),
    // and its identity — then reported a namespace collision with itself on the
    // next command. Reachable from any unreadable config; found by making the
    // parser strict, which turned "rare" into "a typo away".
    let config = takewhale_config::Config::load(repo_root).await?;

    let ns = resolve_repo_namespace(repo_root, &config);
    let repo_id = resolve_repo_id(repo_root, &config).await?;
    let inner = create_inner_storage_backend(repo_root, &takewhale_dir, &config).await?;
    let namespaced = takewhale_storage::NamespacedBackend::new(inner, ns)
        .context("Failed to construct namespaced storage backend")?;

    takewhale_storage::check_or_write_layout_marker(
        &namespaced,
        takewhale_config::CURRENT_LAYOUT_VERSION,
        &repo_id,
    )
    .await
    .context("Layout version check failed")?;

    // #274: the key unlocked above may be another project's: its file carries
    // its own matching fingerprint. Ask the stored objects before any command
    // reads them as damaged or seals new ones under a second key. Once per
    // process; a no-op without a key. A store with sealed objects is never
    // empty, so the marker step above only read.
    crate::encryption::ensure_key_opens_store(repo_root, &namespaced).await?;

    Ok(Arc::new(namespaced))
}

async fn create_inner_storage_backend(
    repo_root: &Path,
    takewhale_dir: &Path,
    config: &takewhale_config::Config,
) -> Result<Arc<dyn StorageBackend>> {
    match &config.storage {
        takewhale_config::StorageConfig::FileSystem(fs_config) => {
            let storage_path = if std::path::Path::new(&fs_config.base_path).is_absolute() {
                PathBuf::from(&fs_config.base_path)
            } else if fs_config.base_path == "./data" {
                // Default config value - use .takewhale
                takewhale_dir.to_path_buf()
            } else {
                repo_root.join(&fs_config.base_path)
            };
            let storage = takewhale_storage::LocalBackend::new(&storage_path)
                .await
                .context("Failed to initialize filesystem storage backend")?;
            Ok(Arc::new(storage))
        }
        takewhale_config::StorageConfig::S3(s3_config) => {
            // The CLI reads credentials from the config file only. Without this,
            // empty keys surface later as a signature error from the server.
            let has = |v: &Option<String>| v.as_ref().is_some_and(|s| !s.is_empty());
            if !has(&s3_config.access_key_id) || !has(&s3_config.secret_access_key) {
                anyhow::bail!(
                    "S3 credentials are missing. Set storage.access_key_id and \
                     storage.secret_access_key in .takewhale/config.toml."
                );
            }
            // An `endpoint` means an S3-compatible service (MinIO, B2, Spaces,
            // R2); none means AWS. Both are signed for the configured region.
            let config = takewhale_storage::minio::MinIOConfig::for_s3(
                s3_config.endpoint.as_deref(),
                &s3_config.bucket,
                s3_config.access_key_id.as_deref().unwrap_or(""),
                s3_config.secret_access_key.as_deref().unwrap_or(""),
                &s3_config.prefix,
                &s3_config.region,
            )?;
            let storage = takewhale_storage::MinIOBackend::with_config(config)
                .await
                .context("Failed to initialize S3 storage backend")?;
            Ok(Arc::new(storage))
        }
        takewhale_config::StorageConfig::Azure(azure_config) => {
            // Credential choice is the config enum's job now; this match is
            // total, so a new auth variant is a compile error here rather than
            // a runtime "requires either ..." bail.
            use takewhale_config::AzureAuth;
            let Some(auth) = &azure_config.auth else {
                anyhow::bail!(
                    "Azure backend config is missing its `auth` block (pre-v3 flat format?); \
                        run any takewhale command in the repo to migrate, or see CONFIGURATION.md"
                );
            };
            let storage = match auth {
                AzureAuth::ConnectionString { value } => {
                    takewhale_storage::AzureBackend::with_connection_string_and_prefix(
                        &azure_config.container,
                        value,
                        &azure_config.prefix,
                    )
                    .await
                    .context("Failed to initialize Azure storage backend")?
                }
                AzureAuth::AccountKey {
                    account_name,
                    account_key,
                } => takewhale_storage::AzureBackend::with_account_key_and_prefix(
                    account_name,
                    &azure_config.container,
                    account_key,
                    &azure_config.prefix,
                )
                .await
                .context("Failed to initialize Azure storage backend")?,
                AzureAuth::Sas {
                    account_name,
                    token,
                } => takewhale_storage::AzureBackend::with_sas_token_and_prefix(
                    account_name,
                    &azure_config.container,
                    token,
                    &azure_config.prefix,
                )
                .await
                .context("Failed to initialize Azure storage backend")?,
                AzureAuth::Emulator => {
                    takewhale_storage::AzureBackend::with_connection_string_and_prefix(
                        &azure_config.container,
                        takewhale_config::AZURITE_DEV_CONNECTION_STRING,
                        &azure_config.prefix,
                    )
                    .await
                    .context("Failed to initialize Azure storage backend (emulator)")?
                }
            };
            Ok(Arc::new(storage))
        }
        takewhale_config::StorageConfig::GCS(gcs_config) => {
            let credentials_path = gcs_config.credentials_path.as_deref().unwrap_or("");

            let mut config =
                takewhale_storage::GcsConfig::new(&gcs_config.project_id, &gcs_config.bucket);
            if !gcs_config.prefix.is_empty() {
                config.prefix = Some(gcs_config.prefix.clone());
            }

            let storage = if credentials_path.is_empty() {
                takewhale_storage::GcsBackend::with_default_credentials_and_config(config)
                    .await
                    .context("Failed to initialize GCS storage backend")?
            } else {
                takewhale_storage::GcsBackend::with_config(config, credentials_path)
                    .await
                    .context("Failed to initialize GCS storage backend")?
            };
            Ok(Arc::new(storage))
        }
        takewhale_config::StorageConfig::Multi(_) => {
            anyhow::bail!("Multi-backend storage is not yet implemented");
        }
    }
}

/// Collect the tip OIDs of every local ref (heads, tags, remotes) as a
/// deduplicated list of hex strings suitable for use as the `have` field in a
/// pack-negotiation request.
///
/// This is the *small* shape of have-set negotiation: rather than shipping
/// the full object closure across the wire, we send only ref tips (tens of
/// OIDs even for large repos) and let the server expand the closure locally
/// from its own ODB. Any symbolic refs are resolved to their underlying OID;
/// any refs that fail to read are skipped silently — stale or corrupted
/// local state must not block a fetch.
///
/// Used by `fetch` and `pull` to enable incremental object transfer.
///
/// **BUG-008 correctness note:** every OID emitted here must be present in
/// the local ODB. Clone pre-populates `refs/remotes/origin/<branch>` for
/// **every** advertised branch but only ships objects reachable from the
/// default branch. If we advertise an OID as "have" without verifying the
/// object is actually present, the server will prune its closure and send
/// nothing — leaving the user unable to pull the non-default branch.
///
/// We filter via [`is_held`]: a cache probe plus a single storage-existence
/// check (no content read) while no download is unfinished, so the added
/// cost is O(number_of_refs) cheap I/O. After a cut download (#260) a tip is
/// advertised only when its whole history is here, or the server would leave
/// that history out.
pub async fn collect_local_have(
    refdb: &RefDatabase,
    repo_root: &Path,
    storage: &Arc<dyn StorageBackend>,
    odb: &ObjectDatabase,
) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();

    // Walk every namespace that can plausibly mirror objects on the server:
    // - heads: local branches the user may have pushed
    // - remotes: tracking refs (guaranteed to exist on the server modulo race)
    // - tags: lightweight + annotated tag tips
    for namespace in ["heads", "remotes", "tags"] {
        let ref_names = match refdb.list(namespace).await {
            Ok(names) => names,
            Err(_) => continue,
        };

        for name in ref_names {
            // Prefer `resolve` so symbolic refs (HEAD → refs/heads/main) get
            // followed to their direct OID.
            if let Ok(oid) = refdb.resolve(&name).await {
                let hex = oid.to_hex();
                if !seen.insert(hex.clone()) {
                    continue;
                }
                // Only advertise as "have" if the object really is in our ODB.
                // Skipping silently on `exists()` errors is deliberate: a
                // transient storage hiccup should trigger a full re-download
                // rather than claim to have data we can't read.
                if is_held(repo_root, storage, odb, &oid)
                    .await
                    .unwrap_or(false)
                {
                    out.push(hex);
                }
            }
        }
    }

    out
}

/// End the "not downloaded yet" exemption for every branch whose commit is now
/// held (BUG-006, #260). Call it wherever objects may have arrived. A failure
/// only warns: the download itself succeeded. A failed probe keeps the entry.
pub async fn prune_lazy_refs(
    repo_root: &Path,
    storage: &Arc<dyn StorageBackend>,
    odb: &ObjectDatabase,
) {
    // Probed before the lock: the store may be remote.
    let mut held = Vec::new();
    for (name, oid) in takewhale_versioning::lazy_refs::load(repo_root) {
        if is_held(repo_root, storage, odb, &oid)
            .await
            .unwrap_or(false)
        {
            held.push((name, oid));
        }
    }
    if let Err(e) = takewhale_versioning::lazy_refs::prune(repo_root, held) {
        crate::output::warning(&format!(
            "Could not update the list of branches that are not downloaded: {e}"
        ));
    }
}

/// "Yes" answers of [`is_held`], per repository root. A "no" is never kept:
/// the next download can complete that tip.
fn held_cache() -> &'static std::sync::Mutex<HashSet<(PathBuf, takewhale_versioning::Oid)>> {
    static HELD: std::sync::OnceLock<
        std::sync::Mutex<HashSet<(PathBuf, takewhale_versioning::Oid)>>,
    > = std::sync::OnceLock::new();
    HELD.get_or_init(Default::default)
}

/// Drop the kept "yes" answers for `repo_root` (after a repair moved objects
/// away).
pub fn forget_held(repo_root: &Path) {
    held_cache()
        .lock()
        .unwrap()
        .retain(|(root, _)| root != repo_root);
}

/// #260: whether `tip` (a commit or tag) is held: its object is here and so
/// is everything behind it, or what a partial clone recorded as left on the
/// server. While `.takewhale/incoming` lists no unfinished download, a stored
/// tip is held (one existence probe, as before). Otherwise its history is
/// walked, read-only: see [`walk_held`]. `Err` means storage could not answer;
/// callers take it as "not held".
pub async fn is_held(
    repo_root: &Path,
    storage: &Arc<dyn StorageBackend>,
    odb: &ObjectDatabase,
    tip: &takewhale_versioning::Oid,
) -> Result<bool> {
    let odb = odb.without_fetcher();
    if !odb.exists(tip).await? {
        return Ok(false);
    }
    if takewhale_versioning::lazy_refs::incoming_empty(repo_root) {
        return Ok(true);
    }
    let key = (repo_root.to_path_buf(), *tip);
    if held_cache().lock().unwrap().contains(&key) {
        return Ok(true);
    }
    let held = walk_held(repo_root, storage, &odb, tip).await?;
    if held {
        held_cache().lock().unwrap().insert(key);
    }
    Ok(held)
}

/// What [`walk_held`] found reading one object.
enum Walked {
    Read(Vec<u8>),
    /// A large file (chunked or a sized difference): judged by its pieces.
    Large,
    /// Absent, or its stored bytes are damaged.
    Gone,
}

async fn read_walked(odb: &ObjectDatabase, oid: &takewhale_versioning::Oid) -> Result<Walked> {
    match odb.read_unless_large(oid).await {
        Ok(Some(data)) => Ok(Walked::Read(data)),
        Ok(None) => Ok(Walked::Large),
        Err(e) if !odb.exists(oid).await? || takewhale_versioning::is_damaged_data(&e) => {
            Ok(Walked::Gone)
        }
        Err(e) => Err(e),
    }
}

/// The history walk of [`is_held`]. Never writes, deletes or fetches (the
/// store has no fetcher). Tags are peeled; commits and trees are read and
/// parsed; a file counts by its presence, a chunked file by every piece
/// (`chunk_readable`), a file stored as a `deltas/` difference by its payload
/// and its base, followed the same way. In a partial clone a file recorded as
/// promised counts as here. Anything absent, damaged or unparsable: not held.
/// A commit already known held is not walked again.
async fn walk_held(
    repo_root: &Path,
    storage: &Arc<dyn StorageBackend>,
    odb: &ObjectDatabase,
    tip: &takewhale_versioning::Oid,
) -> Result<bool> {
    use takewhale_versioning::format::deserialize_exact;
    use takewhale_versioning::{Commit, FileMode, ObjectType, Oid, Tag, Tree};

    let known: HashSet<Oid> = held_cache()
        .lock()
        .unwrap()
        .iter()
        .filter(|(root, _)| root == repo_root)
        .map(|(_, oid)| *oid)
        .collect();
    let mut promised: Option<HashSet<Oid>> = None;
    let mut seen: HashSet<Oid> = HashSet::new();
    let (mut commits, mut trees, mut files) = (Vec::new(), Vec::new(), Vec::new());

    // Peel tags (a tag can name a tag). The stored bytes carry no type, so
    // the tip is tried as a commit first (branches, lightweight tags), then
    // as a tag; behind a tag its declared type decides. A wrong guess can
    // only fail a later read: stricter, never looser.
    let mut oid = *tip;
    let mut declared: Option<ObjectType> = None;
    let mut commit: Option<Commit> = None;
    for _ in 0..16 {
        if known.contains(&oid) {
            return Ok(true);
        }
        let data = match read_walked(odb, &oid).await? {
            Walked::Read(data) => data,
            Walked::Large => {
                files.push(oid);
                break;
            }
            Walked::Gone => return Ok(false),
        };
        let tag = match declared {
            None => match deserialize_exact::<Commit>(&data) {
                Ok(c) => {
                    commit = Some(c);
                    break;
                }
                Err(_) => deserialize_exact::<Tag>(&data).ok(),
            },
            Some(ObjectType::Commit) => {
                let Ok(c) = deserialize_exact::<Commit>(&data) else {
                    return Ok(false);
                };
                commit = Some(c);
                break;
            }
            Some(_) => deserialize_exact::<Tag>(&data).ok(),
        };
        if let Some(tag) = tag {
            oid = tag.target;
            match tag.target_type {
                ObjectType::Tag | ObjectType::Commit => declared = Some(tag.target_type),
                ObjectType::Tree => {
                    trees.push(oid);
                    break;
                }
                _ => {
                    files.push(oid);
                    break;
                }
            }
        } else if declared.is_none() && deserialize_exact::<Tree>(&data).is_ok() {
            trees.push(oid);
            break;
        } else {
            return Ok(false);
        }
    }
    // The commit read while peeling is not read again.
    if let Some(c) = commit {
        seen.insert(oid);
        seen.insert(c.tree);
        trees.push(c.tree);
        for parent in c.parents {
            if seen.insert(parent) {
                commits.push(parent);
            }
        }
    }
    if commits.is_empty() && trees.is_empty() && files.is_empty() {
        return Ok(false); // tags nested too deep
    }

    let mut pieces: HashSet<Oid> = HashSet::new();
    loop {
        if let Some(c) = commits.pop() {
            if known.contains(&c) {
                continue;
            }
            let Walked::Read(data) = read_walked(odb, &c).await? else {
                return Ok(false);
            };
            let Ok(commit) = deserialize_exact::<Commit>(&data) else {
                return Ok(false);
            };
            if seen.insert(commit.tree) {
                trees.push(commit.tree);
            }
            for parent in commit.parents {
                if seen.insert(parent) {
                    commits.push(parent);
                }
            }
        } else if let Some(t) = trees.pop() {
            let Walked::Read(data) = read_walked(odb, &t).await? else {
                return Ok(false);
            };
            let Ok(tree) = deserialize_exact::<Tree>(&data) else {
                return Ok(false);
            };
            for entry in tree.entries.values() {
                if !seen.insert(entry.oid) {
                    continue;
                }
                if entry.mode == FileMode::Directory {
                    trees.push(entry.oid);
                } else {
                    files.push(entry.oid);
                }
            }
        } else if let Some(f) = files.pop() {
            if !file_held(repo_root, storage, odb, &f, &mut pieces, &mut promised).await? {
                return Ok(false);
            }
        } else {
            return Ok(true);
        }
    }
}

/// One file of [`walk_held`]; `pieces` holds the pieces already found readable.
async fn file_held(
    repo_root: &Path,
    storage: &Arc<dyn StorageBackend>,
    odb: &ObjectDatabase,
    file: &takewhale_versioning::Oid,
    pieces: &mut HashSet<takewhale_versioning::Oid>,
    promised: &mut Option<HashSet<takewhale_versioning::Oid>>,
) -> Result<bool> {
    let mut oid = *file;
    // A `deltas/` chain is followed to its whole base; 64 hops is past any
    // depth the store writes, so more means a cycle.
    for _ in 0..64 {
        match odb.get_chunk_manifest(&oid).await {
            Ok(Some(manifest)) => {
                for chunk in &manifest.chunks {
                    if !pieces.contains(&chunk.id) {
                        if !odb.chunk_readable(&chunk.id).await? {
                            return Ok(false);
                        }
                        pieces.insert(chunk.id);
                    }
                }
                return Ok(true);
            }
            Ok(None) => {}
            Err(e) if takewhale_versioning::is_damaged_data(&e) => return Ok(false),
            Err(e) => return Err(e),
        }
        let hex = oid.to_hex();
        let meta_key = format!("deltas/{hex}.meta");
        if storage.exists(&meta_key).await? {
            if !storage.exists(&format!("deltas/{hex}")).await? {
                return Ok(false);
            }
            let meta = storage.get(&meta_key).await?;
            let base = std::str::from_utf8(&meta)
                .ok()
                .and_then(|m| m.trim().strip_prefix("base:"))
                .and_then(|rest| rest.split(':').next())
                .and_then(|hex| takewhale_versioning::Oid::from_hex(hex.trim()).ok());
            match base {
                Some(base) => {
                    oid = base;
                    continue;
                }
                None => return Ok(false),
            }
        }
        if odb.exists(&oid).await? {
            return Ok(true);
        }
        let promised =
            promised.get_or_insert_with(|| takewhale_versioning::partial::load_promised(repo_root));
        return Ok(promised.contains(&oid));
    }
    Ok(false)
}

/// #260: record `tip` as a download started and not finished, before any of
/// its objects arrive. Until [`finish_incoming`] clears it, every stored tip is
/// trusted only after a walk of its history.
pub fn mark_incoming(repo_root: &Path, tips: &[takewhale_versioning::Oid]) -> Result<()> {
    if tips.is_empty() {
        return Ok(());
    }
    takewhale_versioning::lazy_refs::update_incoming(repo_root, |list| {
        list.extend(tips.iter().copied());
    })
    .context("Could not record the download that is starting")
}

/// #260: after the download of `done` succeeded, clear it, and test every
/// other unfinished download again: one whose tip is now held is cleared too.
/// One whose tip object is absent (nothing of it to trust) is cleared only
/// while no download runs (`chunks.lock` free, taken exclusive with no wait
/// and held until the list is written): another process may have listed it
/// and not stored its tip yet. So a tip the server moved past does not stay
/// listed. The walks run before either lock is taken. A failure only warns:
/// the download itself succeeded, and a left entry only makes later checks
/// stricter.
pub async fn finish_incoming(
    repo_root: &Path,
    storage: &Arc<dyn StorageBackend>,
    odb: &ObjectDatabase,
    done: &[takewhale_versioning::Oid],
) {
    let probe = odb.without_fetcher();
    let mut cleared: Vec<takewhale_versioning::Oid> = done.to_vec();
    let mut absent = Vec::new();
    for tip in takewhale_versioning::lazy_refs::load_incoming(repo_root) {
        if cleared.contains(&tip) {
            continue;
        }
        if matches!(probe.exists(&tip).await, Ok(false)) {
            absent.push(tip);
        } else if matches!(walk_held(repo_root, storage, &probe, &tip).await, Ok(true)) {
            cleared.push(tip);
        }
    }
    let no_download = if absent.is_empty() {
        None
    } else {
        crate::chunks_lock::exclusive(repo_root, std::time::Duration::ZERO)
            .await
            .ok()
            .flatten()
    };
    if no_download.is_some() {
        // Probed again under the lock: a download cut since the first probe
        // may have stored its tip.
        for tip in absent {
            if matches!(probe.exists(&tip).await, Ok(false)) {
                cleared.push(tip);
            }
        }
    }
    if cleared.is_empty() {
        return;
    }
    if let Err(e) = takewhale_versioning::lazy_refs::update_incoming(repo_root, |list| {
        for tip in &cleared {
            list.remove(tip);
        }
    }) {
        crate::output::warning(&format!(
            "Could not update the list of unfinished downloads: {e}"
        ));
    }
}

/// Write tracking refs for server branches whose objects may not be local, and
/// list those whose commit is absent as "not downloaded", so fsck stays clean.
/// Every writer of a tracking ref that skips the download goes through here.
/// The list is changed once, before the refs, so that no new ref to a missing
/// commit is ever unlisted. Every ref is tried; the first error is returned.
/// A ref left at its old commit (a failed write, or a crash in between) no
/// longer matches its entry: if that commit was not downloaded either, fsck
/// reports it until the next `pull` or `fetch <branch>`.
pub async fn write_tracking_refs(
    refdb: &RefDatabase,
    repo_root: &Path,
    storage: &Arc<dyn StorageBackend>,
    odb: &ObjectDatabase,
    refs: &[(String, takewhale_versioning::Oid)],
) -> Result<()> {
    if refs.is_empty() {
        return Ok(());
    }
    let mut present = Vec::with_capacity(refs.len());
    for (_, oid) in refs {
        present.push(is_held(repo_root, storage, odb, oid).await.unwrap_or(false));
    }
    takewhale_versioning::lazy_refs::update(repo_root, |lazy| {
        for ((name, oid), present) in refs.iter().zip(present) {
            if present {
                lazy.remove(name);
            } else {
                lazy.insert(name.clone(), *oid);
            }
        }
    })
    .context("Could not record the branches that were not downloaded")?;
    let mut first_error = Ok(());
    for (name, oid) in refs {
        let written = refdb
            .write(&takewhale_versioning::Ref::new_direct(name.clone(), *oid))
            .await;
        first_error = first_error.and(written);
    }
    first_error
}

/// Like [`collect_local_have`] but skips the object-presence filter.
///
/// Useful for push paths where the client has just written the objects
/// locally and is trying to tell the server which ones not to send back.
/// Fetch/pull callers must use [`collect_local_have`] to avoid the
/// advertised-but-missing remote-tracking OID problem described there.
#[allow(dead_code)]
pub async fn collect_local_have_unchecked(refdb: &RefDatabase) -> Vec<String> {
    let mut seen: HashSet<String> = HashSet::new();
    let mut out: Vec<String> = Vec::new();
    for namespace in ["heads", "remotes", "tags"] {
        let ref_names = match refdb.list(namespace).await {
            Ok(names) => names,
            Err(_) => continue,
        };
        for name in ref_names {
            if let Ok(oid) = refdb.resolve(&name).await {
                let hex = oid.to_hex();
                if seen.insert(hex.clone()) {
                    out.push(hex);
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_find_repo_root_from() {
        let temp = TempDir::new().unwrap();
        let repo_root = temp.path();

        // Create .takewhale directory
        std::fs::create_dir(repo_root.join(".takewhale")).unwrap();
        // An empty one now counts as damaged (IMP-021), so give it a HEAD.
        std::fs::write(repo_root.join(".takewhale").join("HEAD"), "").unwrap();

        // Create nested directory
        let nested = repo_root.join("src").join("commands");
        std::fs::create_dir_all(&nested).unwrap();

        // Should find root from nested path
        let found = find_repo_root_from(&nested).unwrap();
        assert_eq!(found, repo_root);
    }

    /// BUG-003: opening storage outside a repository must fail and write nothing.
    #[tokio::test]
    async fn create_storage_backend_refuses_a_folder_without_takewhale() {
        let temp = TempDir::new().unwrap();
        let result = create_storage_backend(temp.path()).await;
        assert!(result.is_err(), "storage opened outside a repository");
        assert_eq!(
            std::fs::read_dir(temp.path()).unwrap().count(),
            0,
            "a failed open left files behind"
        );
    }

    /// M6: an S3 config without keys says so, instead of a signature error later.
    #[tokio::test]
    async fn s3_without_credentials_names_the_missing_config() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join(".takewhale");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(
            dir.join("config.toml"),
            "[storage]\nbackend = \"s3\"\nbucket = \"my-bucket\"\nregion = \"us-east-1\"\n",
        )
        .unwrap();
        let err = create_storage_backend(temp.path()).await.err().unwrap();
        assert!(
            format!("{err:#}").contains("S3 credentials are missing"),
            "{err:#}"
        );
    }

    /// Start a fake S3 that answers every request 200 and reports the first
    /// request's Authorization header, so a test can read the signing region.
    async fn fake_s3() -> (String, tokio::sync::oneshot::Receiver<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let (tx, rx) = tokio::sync::oneshot::channel();
        tokio::spawn(async move {
            let mut tx = Some(tx);
            while let Ok((mut sock, _)) = listener.accept().await {
                let mut buf = vec![0u8; 16 * 1024];
                let n = sock.read(&mut buf).await.unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]).into_owned();
                let _ = sock
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                    .await;
                if let Some(tx) = tx.take() {
                    let auth = req
                        .lines()
                        .find(|l| l.to_ascii_lowercase().starts_with("authorization:"))
                        .unwrap_or_default()
                        .to_owned();
                    let _ = tx.send(auth);
                }
            }
        });
        (url, rx)
    }

    /// An S3-compatible endpoint (B2, Spaces, MinIO) is signed with the
    /// configured `region`, not always `us-east-1`; a B2 or Spaces bucket in
    /// another region refuses a us-east-1 signature.
    #[tokio::test]
    async fn s3_compatible_endpoint_signs_with_the_configured_region() {
        let (url, seen) = fake_s3().await;
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join(".takewhale");
        std::fs::create_dir(&dir).unwrap();
        std::fs::write(dir.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        std::fs::write(
            dir.join("config.toml"),
            format!(
                "[storage]\nbackend = \"s3\"\nbucket = \"media\"\nregion = \"eu-central-003\"\n\
                 endpoint = \"{url}\"\naccess_key_id = \"ak\"\nsecret_access_key = \"sk\"\n"
            ),
        )
        .unwrap();
        let built = create_storage_backend(temp.path()).await;
        let auth = tokio::time::timeout(std::time::Duration::from_secs(20), seen)
            .await
            .unwrap_or_else(|_| panic!("no request reached the fake S3: {:?}", built.err()))
            .unwrap();
        assert!(
            auth.contains("/eu-central-003/s3/aws4_request"),
            "signed for the wrong region: {auth}"
        );
    }

    #[test]
    fn test_find_repo_root_from_not_found() {
        let temp = TempDir::new().unwrap();
        // No .takewhale directory
        let result = find_repo_root_from(temp.path());
        assert!(result.is_err());
    }

    /// `fsck`/`verify` pass their `--path` default (`.`) straight through, and
    /// `.`/`..` have no file name. The namespace must still be the directory's
    /// real name, or the command reads an empty `repo/` prefix in the bucket
    /// and reports a healthy repository as missing its objects.
    #[test]
    fn namespace_fallback_uses_real_dir_name_for_dot_paths() {
        if std::env::var_os("TAKEWHALE_REPO_NAMESPACE").is_some() {
            return; // env override wins by design; nothing to check
        }
        let temp = TempDir::new().unwrap();
        let proj = temp.path().join("my-proj");
        std::fs::create_dir_all(proj.join("sub")).unwrap();
        let config = takewhale_config::Config::default();
        let via_dotdot = resolve_repo_namespace(&proj.join("sub").join(".."), &config);
        assert_eq!(via_dotdot, takewhale_storage::sanitize_namespace("my-proj"));
    }

    #[test]
    fn strip_verbatim_drops_only_the_prefix() {
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\C:\a\b.txt")),
            PathBuf::from(r"C:\a\b.txt")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"\\?\UNC\host\share\x")),
            PathBuf::from(r"\\host\share\x")
        );
        assert_eq!(
            strip_verbatim(Path::new(r"C:\a\b.txt")),
            PathBuf::from(r"C:\a\b.txt")
        );
    }

    #[cfg(windows)]
    #[test]
    fn repo_relative_handles_verbatim_and_refuses_outside() {
        let root = Path::new(r"C:\work\repo");
        // The shape `dunce::canonicalize` returns for >260 chars, reserved names.
        assert_eq!(
            repo_relative(root, Path::new(r"\\?\C:\work\repo\r\aux.txt")).unwrap(),
            PathBuf::from("r/aux.txt")
        );
        assert_eq!(
            repo_relative(root, Path::new(r"C:\work\repo\a b\c.txt")).unwrap(),
            PathBuf::from("a b/c.txt")
        );
        let err = repo_relative(root, Path::new(r"\\?\D:\elsewhere\x.txt")).unwrap_err();
        assert!(format!("{err:#}").contains("elsewhere"), "{err:#}");
        // Never falls back to returning an absolute path.
        assert!(repo_relative(root, Path::new(r"C:\work\other\x.txt")).is_err());
        assert!(normalize_path(Path::new(r"D:\elsewhere\x.txt"), root).is_err());
    }

    #[test]
    fn repo_relative_refuses_the_repository_folder_itself() {
        let root = std::env::temp_dir();
        assert!(repo_relative(&root, &root).is_err());
    }

    #[test]
    fn repo_relative_refuses_parent_dirs() {
        let root = std::env::temp_dir();
        assert!(repo_relative(&root, &root.join("a").join("..").join("..").join("x")).is_err());
    }

    #[test]
    fn test_normalize_path_strips_dot_slash() {
        let temp = TempDir::new().unwrap();
        let repo_root = dunce::canonicalize(temp.path()).unwrap();

        // Create a file to test with
        let file_path = repo_root.join("test.ai");
        std::fs::write(&file_path, "test").unwrap();

        // ./test.ai should normalize to test.ai
        let dot_slash = Path::new("./test.ai");
        let result = normalize_path(dot_slash, &repo_root).unwrap();
        assert_eq!(result, PathBuf::from("test.ai"));
    }

    #[test]
    fn test_normalize_path_absolute() {
        let temp = TempDir::new().unwrap();
        let repo_root = dunce::canonicalize(temp.path()).unwrap();

        let file_path = repo_root.join("subdir").join("file.psd");
        std::fs::create_dir_all(file_path.parent().unwrap()).unwrap();
        std::fs::write(&file_path, "test").unwrap();

        let result = normalize_path(&file_path, &repo_root).unwrap();
        assert_eq!(result, PathBuf::from("subdir/file.psd"));
    }

    #[test]
    fn test_normalize_path_backslash() {
        let temp = TempDir::new().unwrap();
        let repo_root = dunce::canonicalize(temp.path()).unwrap();

        // Simulate Windows-style path
        let result = normalize_path(Path::new(".\\test.ai"), &repo_root).unwrap();
        assert_eq!(result, PathBuf::from("test.ai"));
    }

    #[test]
    fn host_matches_remote_exact_match() {
        assert!(host_matches_remote(
            "http://host.example/repo/file.png",
            "http://host.example/repo"
        ));
    }

    #[test]
    fn host_matches_remote_case_insensitive_host() {
        assert!(host_matches_remote(
            "http://Host.Example/repo/file.png",
            "http://host.example/repo"
        ));
    }

    #[test]
    fn host_matches_remote_explicit_matches_default_port_http() {
        assert!(host_matches_remote(
            "http://host.example:80/repo/file.png",
            "http://host.example/repo"
        ));
    }

    #[test]
    fn host_matches_remote_explicit_matches_default_port_https() {
        assert!(host_matches_remote(
            "https://host.example:443/repo/file.png",
            "https://host.example/repo"
        ));
    }

    #[test]
    fn host_matches_remote_different_port_no_match() {
        assert!(!host_matches_remote(
            "http://host.example:8080/repo/file.png",
            "http://host.example/repo"
        ));
    }

    #[test]
    fn host_matches_remote_different_scheme_no_match() {
        assert!(!host_matches_remote(
            "https://host.example/repo/file.png",
            "http://host.example/repo"
        ));
    }

    #[test]
    fn host_matches_remote_ignores_path_and_userinfo() {
        assert!(host_matches_remote(
            "http://user:pass@host.example/some/other/path",
            "http://host.example/completely-different-repo-path"
        ));
    }

    #[test]
    fn host_matches_remote_different_host_no_match() {
        assert!(!host_matches_remote(
            "http://evil.example/repo/file.png",
            "http://host.example/repo"
        ));
    }

    // --- I11: origin normalization + 401-invalidation predicate ---

    #[test]
    fn remote_origin_maps_explicit_default_port_and_bare_url_to_one_key() {
        // https://h:443/x and https://h/y must collapse to the same
        // keychain account key: 443 is https's well-known default, so an
        // explicit :443 and no port at all are the same origin.
        assert_eq!(
            remote_origin("https://h:443/x"),
            remote_origin("https://h/y")
        );
    }

    #[test]
    fn remote_origin_different_port_is_a_different_key() {
        assert_ne!(
            remote_origin("https://h:8443/x"),
            remote_origin("https://h/y")
        );
    }

    #[test]
    fn should_invalidate_keychain_only_for_keychain_source_and_401() {
        let err_401: anyhow::Error =
            takewhale_protocol::http_error::http_error("GET", "/info/refs", 401, "").into();
        let err_500: anyhow::Error =
            takewhale_protocol::http_error::http_error("GET", "/info/refs", 500, "").into();
        // Text alone is not a 401: only the typed error counts.
        let err_text = anyhow::anyhow!("GET /info/refs failed with status: 401 Unauthorized");
        assert!(!should_invalidate_keychain(
            CredentialSource::Keychain,
            &err_text
        ));

        assert!(should_invalidate_keychain(
            CredentialSource::Keychain,
            &err_401
        ));
        assert!(!should_invalidate_keychain(
            CredentialSource::Keychain,
            &err_500
        ));
        assert!(!should_invalidate_keychain(CredentialSource::Env, &err_401));
        assert!(!should_invalidate_keychain(
            CredentialSource::Config,
            &err_401
        ));
        assert!(!should_invalidate_keychain(
            CredentialSource::None,
            &err_401
        ));
    }

    /// The list is saved before the refs are written: a batch that stops half
    /// way leaves no tracking ref to a missing commit unlisted.
    #[tokio::test]
    async fn tracking_refs_are_listed_before_they_are_written() {
        let temp = TempDir::new().unwrap();
        let dir = temp.path().join(".takewhale");
        std::fs::create_dir_all(dir.join("refs/remotes/origin/b/occupied")).unwrap();
        let storage: Arc<dyn StorageBackend> =
            Arc::new(takewhale_storage::LocalBackend::new(&dir).await.unwrap());
        let refdb = RefDatabase::new(&dir);
        let odb = ObjectDatabase::new(storage.clone(), 10);
        let refs: Vec<_> = ["a", "b", "c"]
            .iter()
            .map(|n| {
                (
                    format!("refs/remotes/origin/{n}"),
                    takewhale_versioning::Oid::hash(n.as_bytes()),
                )
            })
            .collect();

        let failed = write_tracking_refs(&refdb, temp.path(), &storage, &odb, &refs).await;

        assert!(failed.is_err(), "ref b cannot be written");
        assert!(
            dir.join("refs/remotes/origin/c").is_file(),
            "c was not tried"
        );
        let listed = takewhale_versioning::lazy_refs::load(temp.path());
        assert_eq!(listed, refs.into_iter().collect());
    }
}
