// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! File System Check (FSCK) command - Repository integrity verification

use crate::repo::create_storage_backend;
use anyhow::{Context, Result};
use clap::Parser;
use console::style;
use serde::Serialize;
use takewhale_protocol::client::StoredAsDifference;
use takewhale_versioning::fsck::DIFFERENCE_CHAIN_CAP;
use takewhale_versioning::{
    FsckChecker, FsckOptions, FsckRepair, IssueSeverity, ObjectDatabase, QuarantineStatus,
    RefDatabase, RepairOutcome, list_quarantine, sweep_quarantine,
};

use crate::output;

/// Check repository integrity with comprehensive verification
///
/// The fsck command performs a comprehensive integrity check of your Takewhale repository:
/// - Verifies BLAKE3 checksums of all objects
/// - Validates references point to existing commits
/// - Checks commit graph connectivity
/// - Detects missing or corrupted objects
/// - Optionally finds dangling (unreferenced) objects
#[derive(Parser, Debug)]
#[command(after_help = "EXAMPLES:
    # Basic integrity check
    takewhale fsck

    # Full check including dangling objects
    takewhale fsck --full

    # Quick check (objects and refs only)
    takewhale fsck --quick

    # Repair mode (fix repairable issues)
    takewhale fsck --repair

    # Dry-run repair to see what would be fixed
    takewhale fsck --repair --dry-run

FSCK vs VERIFY:
    fsck    - Comprehensive integrity check (full graph analysis)
            - Checks connectivity, finds dangling/unreachable objects
            - Supports repair mode (--repair)
            - Use for thorough repository audits and recovery

    verify  - Fast integrity check (checksums + refs only)
            - Skips connectivity and dangling object checks
            - Use for quick health checks and CI pipelines

SEE ALSO:
    takewhale-verify(1), takewhale-gc(1)")]
pub struct FsckCmd {
    /// Full check including dangling objects (slower)
    #[arg(long)]
    pub full: bool,

    /// Quick check (objects and refs only, no connectivity)
    #[arg(long)]
    pub quick: bool,

    /// Show all objects checked
    #[arg(long)]
    pub all: bool,

    /// Show lost/dangling objects
    #[arg(long)]
    pub lost_found: bool,

    /// Don't check for dangling objects
    #[arg(long)]
    pub no_dangling: bool,

    /// Attempt to repair issues automatically
    #[arg(long)]
    pub repair: bool,

    /// Dry run (show what would be repaired without making changes)
    #[arg(long)]
    pub dry_run: bool,

    /// Delete every copy in .takewhale/quarantine (asks first; runs no check or repair)
    #[arg(long)]
    pub purge_quarantine: bool,

    /// Do not ask for confirmation (with --purge-quarantine)
    #[arg(long)]
    pub yes: bool,

    /// Limit number of objects to check (0 = unlimited)
    #[arg(long, default_value = "0")]
    pub max_objects: u64,

    /// Quiet mode (only errors)
    #[arg(short, long)]
    pub quiet: bool,

    /// Verbose mode (detailed progress)
    #[arg(short, long)]
    pub verbose: bool,

    /// Same as -C/--repository (kept for old scripts)
    #[arg(long, value_name = "PATH", hide = true)]
    pub path: Option<String>,
}

/// `--machine` data for `fsck`. Errors found: `healthy:false` and exit 1
/// (the envelope is still `ok:true` so the issue list is not lost).
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export, export_to = "../../../ui/src/api/generated/"))]
pub struct FsckCliReport {
    /// No issue of severity `error`.
    pub healthy: bool,
    #[cfg_attr(test, ts(type = "number"))]
    pub objects_checked: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub refs_checked: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub corrupted_objects: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub broken_refs: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub missing_objects: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub dangling_objects: u64,
    /// Large files a partial clone has not downloaded yet (#154).
    #[cfg_attr(test, ts(type = "number"))]
    pub promised_objects: u64,
    /// `--repair`: issues actually repaired (`--dry-run`: that would be).
    #[cfg_attr(test, ts(type = "number | null"))]
    pub repaired: Option<u64>,
    /// `--repair`: damaged objects rewritten from a good copy (confirmed by a re-check).
    #[cfg_attr(test, ts(type = "number | null"))]
    pub restored: Option<u64>,
    /// `--repair`: damaged objects moved to `.takewhale/quarantine`.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub quarantined: Option<u64>,
    /// `--repair`: broken refs removed (confirmed by a re-check).
    #[cfg_attr(test, ts(type = "number | null"))]
    pub refs_removed: Option<u64>,
    /// `--repair`: files that can no longer be restored (empty otherwise).
    pub unrestorable_files: Vec<String>,
    /// `--repair`: things that went wrong mid-repair (empty otherwise).
    pub repair_errors: Vec<String>,
    /// Damaged copies held in `.takewhale/quarantine`.
    #[cfg_attr(test, ts(type = "number"))]
    pub quarantine_count: u64,
    /// Total size of those copies.
    #[cfg_attr(test, ts(type = "number"))]
    pub quarantine_bytes: u64,
    pub issues: Vec<FsckIssueReport>,
}

/// `--machine` data for `fsck --purge-quarantine`.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export, export_to = "../../../ui/src/api/generated/"))]
pub struct FsckPurgeReport {
    #[cfg_attr(test, ts(type = "number"))]
    pub deleted_count: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub deleted_bytes: u64,
    /// Files that need a purged copy and so can no longer be restored.
    pub unrestorable_files: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export, export_to = "../../../ui/src/api/generated/"))]
pub struct FsckIssueReport {
    /// `info`, `warning` or `error`.
    pub severity: String,
    pub category: String,
    pub message: String,
    pub oid: Option<String>,
    pub ref_name: Option<String>,
    pub repairable: bool,
    /// `piece` or `object`: what `oid` is a copy of (#263).
    pub role: Option<String>,
}

/// Emit the machine report for `fsck` / `verify`; exits 1 when unhealthy.
pub(super) fn emit_integrity(
    report: &takewhale_versioning::FsckReport,
    repair: Option<&RepairOutcome>,
    quarantine: &QuarantineStatus,
) -> Result<()> {
    let lost_files =
        repair.is_some_and(|o| !o.unrestorable_files.is_empty() || !o.errors.is_empty());
    let healthy = !report.has_errors() && !lost_files;
    output::emit_ok(&FsckCliReport {
        healthy,
        objects_checked: report.objects_checked,
        refs_checked: report.refs_checked,
        corrupted_objects: report.corrupted_objects,
        broken_refs: report.broken_refs,
        missing_objects: report.missing_objects,
        dangling_objects: report.dangling_objects,
        promised_objects: report.promised_objects,
        repaired: repair.map(RepairOutcome::repaired),
        restored: repair.map(|o| o.restored.len() as u64),
        quarantined: repair.map(|o| o.quarantined.len() as u64),
        refs_removed: repair.map(|o| o.refs_removed.len() as u64),
        unrestorable_files: repair.map_or_else(Vec::new, |o| o.unrestorable_files.clone()),
        repair_errors: repair.map_or_else(Vec::new, |o| o.errors.clone()),
        quarantine_count: quarantine.count,
        quarantine_bytes: quarantine.bytes,
        issues: report
            .issues
            .iter()
            .map(|i| FsckIssueReport {
                severity: format!("{:?}", i.severity).to_lowercase(),
                category: format!("{:?}", i.category),
                message: i.message.clone(),
                oid: i.oid.map(|o| o.to_hex()),
                ref_name: i.ref_name.clone(),
                repairable: i.repairable,
                role: i.role.map(|r| format!("{r:?}").to_lowercase()),
            })
            .collect(),
    })?;
    if !healthy {
        std::process::exit(1);
    }
    Ok(())
}

/// One plain line, on stdout, or stderr in `--machine` (stdout is one JSON line).
fn note(msg: &str) {
    if output::machine_mode() {
        eprintln!("{msg}");
    } else {
        println!("  {msg}");
    }
}

fn describe_remote_error(remote: &str, e: &anyhow::Error) -> String {
    let text = crate::output::scrub(&format!("{e:#}"));
    let lower = text.to_lowercase();
    // Only the printed status counts: a port or an object id in the URL can
    // hold "401" or "403".
    if ["401 unauthorized", "403 forbidden"]
        .iter()
        .any(|k| lower.contains(k))
    {
        format!("The server for '{remote}' refused the login (authentication failed).")
    } else if [
        "connect",
        "error sending request",
        "dns",
        "timed out",
        "refused",
    ]
    .iter()
    .any(|k| lower.contains(k))
    {
        let first = text.lines().next().unwrap_or("");
        format!("The server for '{remote}' could not be reached: {first}")
    } else {
        format!("The server for '{remote}' returned an error: {text}")
    }
}

/// #265: name the files that need a missing or damaged object or piece,
/// from any commit, and give `takewhale add --verify` for those in the
/// working folder: it stores them again if they are the saved versions.
async fn print_verify_hint(
    repair: &FsckRepair,
    repo_path: &std::path::Path,
    report: &takewhale_versioning::FsckReport,
) {
    let oids: Vec<_> = report
        .issues_by_severity(IssueSeverity::Error)
        .iter()
        .filter(|i| {
            matches!(
                i.category,
                takewhale_versioning::IssueCategory::MissingObject
                    | takewhale_versioning::IssueCategory::ChecksumMismatch
            )
        })
        .filter_map(|i| i.oid.map(|o| (o, i.pack.is_none())))
        .collect();
    let all: Vec<_> = oids.iter().map(|(o, _)| *o).collect();
    let Ok(found) = repair.paths_referencing(&all).await else {
        return;
    };
    // #262: a damaged pack entry is mended by `fsck --repair` (the pack as a
    // whole); `add --verify` would leave the pack damaged, so only ids with
    // another issue suggest it.
    let verify: std::collections::HashSet<_> =
        oids.iter().filter(|(_, v)| *v).map(|(o, _)| *o).collect();
    let mut paths = std::collections::BTreeSet::new();
    let mut verify_paths = std::collections::BTreeSet::new();
    for (oid, files) in found {
        for f in files {
            if verify.contains(&oid) {
                verify_paths.insert(f.path.clone());
            }
            paths.insert(f.path);
        }
    }
    if paths.is_empty() {
        return;
    }
    println!();
    println!("Files that need the missing or damaged data:");
    for p in &paths {
        println!("    {p}");
    }
    let here: Vec<String> = verify_paths
        .iter()
        .filter(|p| repo_path.join(p).is_file())
        .map(|p| shell_word(p))
        .collect();
    if !here.is_empty() {
        // A path like `-x` would read as an option: `--` ends them.
        let end = if here.iter().any(|p| p.starts_with('-')) {
            "-- "
        } else {
            ""
        };
        println!(
            "{} If the files in the working folder are those versions, store them again with: {}",
            style("💡").yellow(),
            style(format!("takewhale add --verify {end}{}", here.join(" "))).cyan()
        );
    }
}

/// `p` as one word a POSIX shell reads back unchanged: as is when it holds
/// only safe characters, else in single quotes (a `'` written `'\''`).
fn shell_word(p: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "-_./+,:@%=".contains(c);
    if !p.is_empty() && p.chars().all(safe) {
        p.to_string()
    } else {
        format!("'{}'", p.replace('\'', "'\\''"))
    }
}

/// A ref that repair removed (its commit was missing) comes back when the
/// remote delivered that commit: the saved value under quarantine/refs is the
/// pointer. The saved copy goes with it.
async fn restore_removed_refs(
    refdb: &RefDatabase,
    odb: &takewhale_versioning::ObjectDatabase,
    done: &mut RepairOutcome,
) {
    for (name, saved) in done.saved_refs.clone() {
        if !done.refs_removed.contains(&name) {
            continue;
        }
        let Ok(text) = tokio::fs::read_to_string(&saved).await else {
            continue;
        };
        let Ok(oid) = takewhale_versioning::Oid::from_hex(text.trim()) else {
            continue;
        };
        // A real read that parses as a commit, not just "the file exists".
        let readable = match odb.read(&oid).await {
            Ok(bytes) => takewhale_versioning::format::deserialize_exact::<
                takewhale_versioning::Commit,
            >(&bytes)
            .is_ok(),
            Err(_) => false,
        };
        if !readable {
            continue;
        }
        let r = takewhale_versioning::Ref::new_direct(name.clone(), oid);
        if refdb.write(&r).await.is_ok() {
            let _ = tokio::fs::remove_file(&saved).await;
            done.refs_removed.retain(|n| n != &name);
            done.restored
                .push((takewhale_versioning::fsck::Role::Object, oid));
            note(&format!("Restored reference {name} from the remote."));
        }
    }
}

/// #264: the piece `id`, which the server holds only as a difference over
/// `base_id`, rebuilt in memory and stored in full. Down the server's chain
/// to a base that reads here or that the server holds whole (at most
/// [`DIFFERENCE_CHAIN_CAP`] differences, none twice), then up again, one
/// difference at a time, each result checked against its id. Only `id` is
/// stored; the bases stay in memory. Holds at most one base, one difference
/// and one result at a time.
async fn rebuild_from_differences(
    client: &takewhale_protocol::ProtocolClient,
    odb: &ObjectDatabase,
    repair: &FsckRepair,
    id: takewhale_versioning::Oid,
    base_id: takewhale_versioning::Oid,
) -> Result<bool> {
    let mut hops = vec![id];
    let mut next = base_id;
    let mut data = loop {
        if hops.contains(&next) {
            anyhow::bail!("the server's differences lead back to piece {next}");
        }
        if let Ok(d) = odb.get_chunk(&next).await
            && takewhale_versioning::Oid::hash(&d) == next
        {
            break d;
        }
        match client.download_chunk(&next).await {
            Ok(wire) => break odb.decode_wire_chunk(&next, wire).await?,
            Err(e) => {
                let Some(held) = e.downcast_ref::<StoredAsDifference>() else {
                    return Err(e.context(format!("base {next} could not be fetched")));
                };
                if hops.len() >= DIFFERENCE_CHAIN_CAP {
                    anyhow::bail!(
                        "the server's chain of differences is longer than {DIFFERENCE_CHAIN_CAP}"
                    );
                }
                hops.push(next);
                next = held.base_id;
            }
        }
    };
    for hop in hops.iter().rev() {
        let payload = client.download_chunk_delta(hop).await?;
        data = odb.rebuild_chunk(hop, data, payload).await?;
    }
    repair.accept_rebuilt_piece(&id, data).await
}

/// Try to fetch what no local source could restore. Every failure is one
/// plain line and falls through to quarantine; nothing here may hang (the
/// client's own connect, read and pull-deadline timeouts apply).
async fn restore_from_remote(
    repo_path: &std::path::Path,
    takewhale_dir: &std::path::Path,
    storage: &std::sync::Arc<dyn takewhale_storage::StorageBackend>,
    repair: &FsckRepair,
    done: &mut RepairOutcome,
) {
    let config = match takewhale_config::Config::load(repo_path).await {
        Ok(c) => c,
        Err(e) => {
            note(&format!(
                "The repository config could not be read, so no remote was tried: {e}"
            ));
            return;
        }
    };
    // A partial clone's own remote, then the branch's (else `origin`).
    let recorded = takewhale_versioning::partial::load(repo_path).map(|p| p.remote);
    let branch = crate::repo::default_remote(repo_path).await;
    let named = recorded
        .into_iter()
        .chain([branch])
        .find(|n| config.remotes.contains_key(n));
    let name = if let Some(name) = named {
        name
    } else if config.remotes.len() == 1 {
        config.remotes.keys().next().cloned().unwrap_or_default()
    } else if config.remotes.is_empty() {
        note("No remote is configured, so nothing could be fetched.");
        return;
    } else {
        note("Several remotes are configured and none is called origin, so none was tried.");
        return;
    };
    let url = match config.resolve_remote_url(&name) {
        Ok(u) => u,
        Err(e) => {
            note(&format!("The URL of remote '{name}' is unusable: {e}"));
            return;
        }
    };
    let (mut credentials, source) =
        crate::repo::resolve_credentials_tiered(repo_path, &config, &name, &url);
    let build = |c| takewhale_protocol::ProtocolClient::new(url.clone()).with_credentials(c);
    let mut client = build(credentials.clone());
    // #269: the first call may meet an expired keychain sign-in. As fetch and
    // pull do, that one is dropped and the next tier tried once (I11: an env
    // or config secret is the user's own and is never retried or erased).
    let refs = match client.get_refs().await {
        Ok(r) => r.refs,
        Err(e) if crate::repo::invalidate_on_unauthorized(&url, source, &e) => {
            credentials = crate::repo::resolve_credentials(repo_path, &config, &name, &url);
            client = build(credentials.clone());
            match client.get_refs().await {
                Ok(r) => r.refs,
                Err(e) => {
                    note(&describe_remote_error(&name, &e));
                    return;
                }
            }
        }
        Err(e) => {
            note(&describe_remote_error(&name, &e));
            return;
        }
    };
    crate::repo::remember_credentials(&url, &credentials);
    if let Err(e) = crate::encryption::verify_remote_key_compatible(repo_path, &client).await {
        note(&format!("Remote '{name}' cannot be used: {e}"));
        return;
    }

    // Current branch first, then the rest.
    let current = RefDatabase::new(takewhale_dir)
        .read("HEAD")
        .await
        .ok()
        .and_then(|h| h.target);
    // The server's id for each branch: the download asks for that id and
    // records it as unfinished until it arrives whole (#260).
    let mut branches: Vec<(String, takewhale_versioning::Oid)> = refs
        .iter()
        .filter(|r| r.name.starts_with("refs/heads/"))
        .filter_map(|r| {
            let oid = takewhale_versioning::Oid::from_hex(&r.oid).ok()?;
            Some((r.name.clone(), oid))
        })
        .collect();
    branches.sort_by_key(|(b, _)| Some(b) != current.as_ref());

    let Some(odb) = repair.odb() else { return };
    let refdb = RefDatabase::new(takewhale_dir);
    // Shared `chunks.lock` while chunks are reused and manifests written.
    let _chunks_lock = match crate::chunks_lock::shared(repo_path).await {
        Ok(lock) => lock,
        Err(e) => {
            note(&format!("{e:#}"));
            return;
        }
    };
    // Then a quarantined piece was perhaps never asked for.
    let mut download_failed = false;
    // The ids the server was asked for (#263): only of those can it be said
    // that it did not have a good copy.
    let mut asked: std::collections::HashSet<takewhale_versioning::Oid> =
        std::collections::HashSet::new();
    for (_, tip) in branches {
        if let Err(e) = crate::repo::mark_incoming(repo_path, &[tip]) {
            note(&format!("{e:#}"));
            download_failed = true;
            break;
        }
        match client.pull_streaming(&odb, &tip, vec![]).await {
            Ok(chunked) if !chunked.is_empty() => {
                if let Err(e) = client
                    .download_chunked_objects(&odb, &chunked, |_, _, _| {})
                    .await
                {
                    note(&describe_remote_error(&name, &e));
                    download_failed = true;
                    break;
                }
            }
            Ok(_) => {}
            Err(e) => {
                note(&describe_remote_error(&name, &e));
                download_failed = true;
                break;
            }
        }
        crate::repo::finish_incoming(repo_path, storage, &odb, &[tip]).await;
        // A file the branch needs came with it, if the server had it.
        asked.extend(done.lost.iter().map(|(_, oid, _)| *oid));
        // A quarantined version, folder or manifest names no file: it was
        // asked for when the branch reaches it. The walk keeps ids it could
        // not read, so one the server did not send is found too.
        let unasked: Vec<takewhale_versioning::Oid> = done
            .quarantined
            .iter()
            .map(|(_, oid)| *oid)
            .filter(|oid| !asked.contains(oid))
            .collect();
        if !unasked.is_empty()
            && let Ok(reached) =
                takewhale_versioning::walk_reachable(&odb, [tip], &Default::default()).await
        {
            asked.extend(unasked.into_iter().filter(|oid| reached.contains(oid)));
        }
        repair.mark_healed(done).await;
        restore_removed_refs(&refdb, &odb, done).await;
        if done.lost_oids().is_empty() && done.refs_removed.is_empty() {
            return;
        }
    }
    // A difference kept in place gets its missing base, or is replaced by the
    // piece itself, if the server has it. A file difference asks for its
    // base by id (#263).
    let mut unfetched = Vec::new();
    for target in done.kept.clone() {
        let oid = target.1;
        let bases = repair.wanted_objects(&target).await;
        if !bases.is_empty() {
            asked.extend(bases.iter().copied().chain([oid]));
            if let Err(e) = client.fetch_missing_objects(&odb, &bases).await {
                let why = describe_remote_error(&name, &e);
                note(&format!("Objects could not be fetched: {why}"));
                unfetched.push(oid);
                unfetched.extend(bases);
            }
            continue;
        }
        for id in repair.wanted_pieces(&target).await {
            if repair.reads_back(&target).await {
                break;
            }
            asked.extend([oid, id]);
            let wire = match client.download_chunk(&id).await {
                Ok(wire) => wire,
                Err(e) => {
                    // #264: held there only as a difference.
                    if let Some(held) = e.downcast_ref::<StoredAsDifference>() {
                        let rebuilt =
                            rebuild_from_differences(&client, &odb, repair, held.id, held.base_id);
                        match rebuilt.await {
                            Ok(true) => {}
                            Ok(false) => done
                                .errors
                                .push(format!("{id}: rebuilt but could not be stored")),
                            Err(e) => {
                                note(&format!(
                                    "Piece {id} could not be rebuilt from the server's differences: {e:#}"
                                ));
                                unfetched.extend([oid, id]);
                            }
                        }
                        continue;
                    }
                    let absent = e
                        .downcast_ref::<takewhale_protocol::http_error::HttpError>()
                        .is_some_and(|h| h.status == 404);
                    if !absent {
                        let why = describe_remote_error(&name, &e);
                        note(&format!("Piece {id} could not be fetched: {why}"));
                        unfetched.extend([oid, id]);
                    }
                    continue;
                }
            };
            if let Err(e) = repair.accept_piece(&id, &wire).await {
                done.errors
                    .push(format!("{id}: could not be stored: {e:#}"));
            }
        }
    }
    repair.mark_healed(done).await;
    let mut without = done.lost_oids();
    without.retain(|o| asked.contains(o) && !unfetched.contains(o));
    if !without.is_empty() && !download_failed {
        note(&format!(
            "The server for '{name}' did not have a good copy of {} object(s).",
            without.len()
        ));
    }
}

impl FsckCmd {
    fn quiet(&self) -> bool {
        self.quiet || output::machine_mode()
    }

    pub async fn execute(&self) -> Result<()> {
        // Determine repository path
        let repo_path = match self.path.as_deref() {
            Some(p) => crate::repo::find_repo_root_from(std::path::Path::new(p))?,
            None => crate::repo::find_repo_root()?,
        };
        let takewhale_dir = repo_path.join(".takewhale");

        if self.purge_quarantine {
            return self.purge_quarantine(&repo_path, &takewhale_dir).await;
        }

        if !self.quiet() {
            println!(
                "{} Checking repository integrity at {}",
                style("🔍").cyan().bold(),
                style(&takewhale_dir.display()).dim()
            );
        }

        // Create storage backend
        let storage = create_storage_backend(&repo_path)
            .await
            .context("Failed to open repository. Is this a Takewhale repository?")?;

        // Create RefDatabase for accurate ref listing
        let refdb = RefDatabase::new(&takewhale_dir);

        // Create FSCK checker with RefDatabase. The repo root (not
        // `.takewhale`) is what dangling detection needs: it protects staged,
        // stashed, mid-operation and reflog-referenced objects, which `gc`
        // protects too and `--repair` would otherwise delete.
        let checker =
            FsckChecker::new_with_refdb(storage.clone(), Some(refdb)).with_repo_root(&repo_path);

        // BUG-006: a branch whose commit is now here is no longer "not
        // downloaded yet". #260: a download left unfinished is cleared only
        // by a walk from its own tip (the check below starts from refs and
        // never sees a cut tip). A dry run changes nothing.
        if !self.dry_run {
            crate::repo::finish_incoming(&repo_path, &storage, &checker.odb(), &[]).await;
            crate::repo::prune_lazy_refs(&repo_path, &storage, &checker.odb()).await;
        }

        // Configure options
        let options = self.build_options();

        if self.verbose && !output::machine_mode() {
            println!("{} Configuration:", style("⚙").dim());
            println!("  • Check objects: {}", options.check_objects);
            println!("  • Check references: {}", options.check_refs);
            println!("  • Check connectivity: {}", options.check_connectivity);
            println!("  • Check dangling: {}", options.check_dangling);
            if options.max_objects > 0 {
                println!("  • Max objects: {}", options.max_objects);
            }
            println!();
        }

        // Run integrity check
        let report = checker
            .check(options)
            .await
            .context("Failed to complete integrity check")?;

        // Display results
        if !output::machine_mode() {
            self.display_report(&report)?;
        }

        // Repair if requested
        let mut report = report;
        let mut outcome = None;
        if self.repair && !report.repairable_issues().is_empty() {
            if !self.quiet() {
                println!();
                println!(
                    "{} Attempting to repair {} issue(s)...",
                    style("🔧").yellow().bold(),
                    report.repairable_issues().len()
                );
            }

            // Reuse the checker's ODB: restoring an object re-stores content,
            // so it must compress exactly the way the reader expects.
            let repair = FsckRepair::new(storage.clone())
                .with_odb(checker.odb())
                .with_refdb(RefDatabase::new(&takewhale_dir))
                .with_repo_root(&repo_path);
            let mut done = repair
                .repair(&report, self.dry_run)
                .await
                .context("Repair failed")?;
            if !done.quarantined.is_empty() {
                crate::repo::forget_held(&repo_path);
            }

            // Last source before giving up: the remote.
            if !self.dry_run
                && (!done.unrestorable_files.is_empty()
                    || !done.quarantined.is_empty()
                    || !done.kept.is_empty()
                    || !done.refs_removed.is_empty())
            {
                restore_from_remote(&repo_path, &takewhale_dir, &storage, &repair, &mut done).await;
            } else if self.dry_run && !done.unrestorable_files.is_empty() && !output::machine_mode()
            {
                println!("(A configured remote would be tried before these are given up.)");
            }
            // #262: a damaged pack that waited for what the remote sent is
            // mended now, in the same run.
            let waiting = report
                .repairable_issues()
                .iter()
                .filter_map(|i| i.pack.as_deref())
                .any(|k| !done.packs_mended.iter().any(|m| m == k));
            if !self.dry_run && waiting {
                let again = FsckChecker::new_with_refdb(
                    storage.clone(),
                    Some(RefDatabase::new(&takewhale_dir)),
                )
                .with_repo_root(&repo_path)
                .check(self.build_options())
                .await
                .context("Failed to re-check after the remote")?;
                let later = repair
                    .repair(&again, false)
                    .await
                    .context("Repair failed")?;
                done.absorb(later);
            }

            // Never claim a repair the repository does not bear out: check
            // again with a cold checker and report only what that confirms.
            // The exit code and issue list then describe the repository as
            // it is now, not as it was before the repair.
            if !self.dry_run {
                let fresh = FsckChecker::new_with_refdb(
                    storage.clone(),
                    Some(RefDatabase::new(&takewhale_dir)),
                )
                .with_repo_root(&repo_path);
                // In full: what `--max-objects` skipped must not pass for repaired.
                let mut options = self.build_options();
                options.max_objects = 0;
                let recheck = fresh
                    .check(options)
                    .await
                    .context("Failed to re-check after repair")?;
                done.confirm_against(&recheck);
                report = recheck;
            }

            if !self.quiet() {
                self.print_repair(&done);
                if !self.dry_run {
                    println!();
                    println!("{} After repair:", style("🔍").cyan().bold());
                    self.display_report(&report)?;
                }
            }
            outcome = Some(done);
        }

        // The one automatic deletion: a quarantined copy whose object has
        // verified healthy again. A dry run only counts.
        let sweep_odb = FsckChecker::new_with_refdb(storage.clone(), None).odb();
        // Never in a dry run, and not after a check that could not read
        // something (an InvalidFormat issue): then nothing is "known good".
        let can_delete = !self.dry_run
            && !report
                .issues
                .iter()
                .any(|i| i.category == takewhale_versioning::IssueCategory::InvalidFormat);
        let quarantine = sweep_quarantine(
            &sweep_odb,
            Some(&RefDatabase::new(&takewhale_dir)),
            &repo_path,
            can_delete,
        )
        .await
        .context("Failed to read the quarantine folder")?;

        if output::machine_mode() {
            return emit_integrity(&report, outcome.as_ref(), &quarantine);
        }
        if !self.quiet() {
            if quarantine.removed > 0 {
                println!(
                    "Removed {} quarantined copy(ies) whose object is healthy again.",
                    quarantine.removed
                );
            }
            if quarantine.count > 0 {
                println!(
                    "Quarantine: {} damaged cop(ies), {} bytes, in .takewhale/quarantine                      (takewhale fsck --purge-quarantine deletes them).",
                    quarantine.count, quarantine.bytes
                );
            }
        }

        if report.has_errors() && !self.quiet() {
            let paths = FsckRepair::new(storage.clone())
                .with_odb(checker.odb())
                .with_refdb(RefDatabase::new(&takewhale_dir));
            print_verify_hint(&paths, &repo_path, &report).await;
        }

        // Exit with error if critical issues found, or a file is lost
        let unrestorable = outcome
            .as_ref()
            .is_some_and(|o| !o.unrestorable_files.is_empty() || !o.errors.is_empty());
        if report.has_errors() || unrestorable {
            if !self.quiet() {
                println!();
                println!(
                    "{} Repository has critical integrity issues!",
                    style("⚠").red().bold()
                );
            }
            anyhow::bail!(
                "Integrity check failed with {} error(s)",
                report.issues_by_severity(IssueSeverity::Error).len()
            );
        }

        Ok(())
    }

    /// `--purge-quarantine`: delete every quarantined copy, after asking.
    /// Runs no check and no repair.
    async fn purge_quarantine(
        &self,
        repo_path: &std::path::Path,
        takewhale_dir: &std::path::Path,
    ) -> Result<()> {
        let storage = create_storage_backend(repo_path)
            .await
            .context("Failed to open repository. Is this a Takewhale repository?")?;
        let checker = FsckChecker::new_with_refdb(storage.clone(), None);

        // Copies whose object is healthy again are not "lost": drop them first
        // (never in a dry run).
        sweep_quarantine(
            &checker.odb(),
            Some(&RefDatabase::new(takewhale_dir)),
            repo_path,
            !self.dry_run,
        )
        .await?;
        let entries = list_quarantine(repo_path).await?;
        let bytes: u64 = entries.iter().map(|e| e.bytes).sum();

        if entries.is_empty() {
            if output::machine_mode() {
                return output::emit_ok(&FsckPurgeReport {
                    deleted_count: 0,
                    deleted_bytes: 0,
                    unrestorable_files: Vec::new(),
                });
            }
            println!("The quarantine is empty. Nothing to delete.");
            return Ok(());
        }

        // Name the files before the evidence goes (#262: a pack names its ids).
        let oids: Vec<_> = entries
            .iter()
            .flat_map(|e| e.oid.into_iter().chain(e.ids.iter().copied()))
            .collect();
        let repair = FsckRepair::new(storage)
            .with_odb(checker.odb())
            .with_refdb(RefDatabase::new(takewhale_dir));
        let mut lost: Vec<String> = repair
            .paths_referencing(&oids)
            .await?
            .into_values()
            .flatten()
            .map(|f| f.path)
            .collect();
        lost.sort();
        lost.dedup();

        if self.dry_run {
            if output::machine_mode() {
                return output::emit_ok(&FsckPurgeReport {
                    deleted_count: 0,
                    deleted_bytes: 0,
                    unrestorable_files: lost,
                });
            }
            println!(
                "[DRY RUN] Would delete {} quarantined cop(ies), {} bytes. Nothing was deleted.",
                entries.len(),
                bytes
            );
            if !lost.is_empty() {
                println!(
                    "{} file(s) have saved versions that could no longer be restored:",
                    lost.len()
                );
                for f in &lost {
                    println!("    {f}");
                }
            }
            return Ok(());
        }

        if !self.yes {
            output::ensure_interactive("fsck --purge-quarantine confirmation (pass --yes)")?;
            if !output::can_prompt() {
                anyhow::bail!(
                    "not a terminal; pass --yes to delete {} quarantined cop(ies)",
                    entries.len()
                );
            }
            let confirmed = dialoguer::Confirm::new()
                .with_prompt(format!(
                    "Delete {} quarantined cop(ies) ({} bytes)? This cannot be undone.",
                    entries.len(),
                    bytes
                ))
                .default(false)
                .interact()?;
            if !confirmed {
                anyhow::bail!("cancelled; nothing was deleted");
            }
        }

        for e in &entries {
            tokio::fs::remove_file(&e.path)
                .await
                .with_context(|| format!("deleting {}", e.path.display()))?;
            if let Some(ids) = &e.ids_file {
                let _ = tokio::fs::remove_file(ids).await;
            }
        }
        // Only the listed (and confirmed) files were deleted. Folders go only
        // if now empty, deepest first; anything else in there stays.
        let mut dirs: Vec<std::path::PathBuf> = entries
            .iter()
            .filter_map(|e| e.path.parent().map(|p| p.to_path_buf()))
            .collect();
        dirs.sort();
        dirs.dedup();
        dirs.sort_by_key(|d| std::cmp::Reverse(d.components().count()));
        let root = takewhale_dir.join("quarantine");
        for d in dirs {
            let mut cur = d.as_path();
            while cur.starts_with(&root) && cur != root {
                if tokio::fs::remove_dir(cur).await.is_err() {
                    break;
                }
                match cur.parent() {
                    Some(p) => cur = p,
                    None => break,
                }
            }
        }
        let _ = tokio::fs::remove_dir(&root).await;

        if output::machine_mode() {
            return output::emit_ok(&FsckPurgeReport {
                deleted_count: entries.len() as u64,
                deleted_bytes: bytes,
                unrestorable_files: lost,
            });
        }
        println!(
            "Deleted {} quarantined cop(ies), {} bytes.",
            entries.len(),
            bytes
        );
        if !lost.is_empty() {
            println!(
                "{} file(s) have saved versions that can no longer be restored:",
                lost.len()
            );
            for f in &lost {
                println!("    {f}");
            }
        }
        Ok(())
    }

    /// Plain-words account of a repair run (`--dry-run`: the plan).
    fn print_repair(&self, o: &RepairOutcome) {
        let (restored, quarantined, removed, flattened) = if o.dry_run {
            (
                "Would restore",
                "Would quarantine",
                "Would remove",
                "Would flatten",
            )
        } else {
            ("Restored", "Quarantined", "Removed", "Flattened")
        };
        println!();
        if o.dry_run {
            println!(
                "{} [DRY RUN] Nothing was changed.",
                style("ℹ").blue().bold()
            );
        }
        if !o.restored.is_empty() {
            println!(
                "  • {restored} {} damaged object(s) from files in the working folder",
                o.restored.len()
            );
        }
        if !o.quarantined.is_empty() {
            println!(
                "  • {quarantined} {} damaged object(s) in .takewhale/quarantine (nothing is deleted)",
                o.quarantined.len()
            );
        }
        if !o.refs_removed.is_empty() {
            println!("  • {removed} {} broken reference(s)", o.refs_removed.len());
        }
        if !o.flattened.is_empty() {
            println!(
                "  • {flattened} {} over-deep delta chain(s)",
                o.flattened.len()
            );
        }
        for e in &o.errors {
            println!("{} {e}", style("✖").red().bold());
        }
        if !o.kept.is_empty() {
            println!(
                "{} Left {} piece(s) in place: they rest on damaged or missing data.",
                style("•").dim(),
                o.kept.len()
            );
        }
        if !o.unrestorable_files.is_empty() {
            println!(
                "{} {} file(s) have saved versions that {} no longer be restored:",
                style("✖").red().bold(),
                o.unrestorable_files.len(),
                if o.dry_run { "could" } else { "can" }
            );
            for f in &o.unrestorable_files {
                println!("    {f}");
            }
        } else if o.restored.is_empty()
            && o.quarantined.is_empty()
            && o.refs_removed.is_empty()
            && o.flattened.is_empty()
        {
            println!(
                "{} Nothing could be repaired. See the warnings above for why each issue was skipped.",
                style("✖").red().bold()
            );
        }
    }

    fn build_options(&self) -> FsckOptions {
        if self.quick {
            FsckOptions::quick()
        } else if self.full {
            let mut opts = FsckOptions::full();
            opts.verbose = self.verbose;
            if self.max_objects > 0 {
                opts.max_objects = self.max_objects;
            }
            opts
        } else {
            let mut opts = FsckOptions {
                verbose: self.verbose,
                check_dangling: self.lost_found || (!self.no_dangling && self.full),
                ..FsckOptions::default()
            };
            if self.max_objects > 0 {
                opts.max_objects = self.max_objects;
            }
            opts
        }
    }

    fn display_report(&self, report: &takewhale_versioning::FsckReport) -> Result<()> {
        if !self.quiet() {
            println!();
            println!("{} Statistics:", style("📊").cyan().bold());
            println!("  • Objects checked: {}", report.objects_checked);
            println!("  • References checked: {}", report.refs_checked);
            if report.promised_objects > 0 {
                println!(
                    "  • Large files not downloaded yet (partial clone): {}",
                    report.promised_objects
                );
            }
            println!();
        }

        // Display issues by severity
        let errors = report.issues_by_severity(IssueSeverity::Error);
        let warnings = report.issues_by_severity(IssueSeverity::Warning);
        let info = report.issues_by_severity(IssueSeverity::Info);

        if !errors.is_empty() {
            println!("{} Errors found:", style("❌").red().bold());
            for issue in &errors {
                println!("  • {}", style(&issue.message).red());
                if self.verbose {
                    if let Some(oid) = issue.oid {
                        println!("    OID: {}", style(oid.to_string()).dim());
                    }
                    if let Some(ref_name) = &issue.ref_name {
                        println!("    Ref: {}", style(ref_name).dim());
                    }
                    if issue.repairable {
                        println!("    {}", style("(Repairable with --repair)").yellow());
                    }
                }
            }
            println!();
        }

        if !warnings.is_empty() && !self.quiet() {
            println!("{} Warnings:", style("⚠").yellow().bold());
            for issue in &warnings {
                println!("  • {}", style(&issue.message).yellow());
                if self.verbose {
                    if let Some(oid) = issue.oid {
                        println!("    OID: {}", style(oid.to_string()).dim());
                    }
                    if let Some(ref_name) = &issue.ref_name {
                        println!("    Ref: {}", style(ref_name).dim());
                    }
                }
            }
            println!();
        }

        // Always worth a line: the run did not read everything.
        let cut_short = |i: &&takewhale_versioning::FsckIssue| {
            i.category == takewhale_versioning::IssueCategory::LimitReached
        };
        if !self.quiet() {
            for issue in info.iter().copied().filter(cut_short) {
                println!("{} {}", style("ℹ").blue().bold(), issue.message);
                println!();
            }
        }

        // Branches a clone left on the server on purpose: always worth a line.
        let not_downloaded: Vec<_> = info
            .iter()
            .copied()
            .filter(|i| i.category == takewhale_versioning::IssueCategory::NotDownloaded)
            .collect();
        if !not_downloaded.is_empty() && !self.quiet() {
            for issue in &not_downloaded {
                println!("{} {}", style("ℹ").blue().bold(), issue.message);
            }
            println!();
        }

        let info: Vec<_> = info
            .into_iter()
            .filter(|i| i.category != takewhale_versioning::IssueCategory::NotDownloaded)
            .filter(|i| !cut_short(i))
            .collect();
        if !info.is_empty() && (self.verbose || self.lost_found) {
            println!("{} Information:", style("ℹ").blue().bold());
            for issue in &info {
                println!("  • {}", style(&issue.message).dim());
                if self.all
                    && self.verbose
                    && let Some(oid) = issue.oid
                {
                    println!("    OID: {}", style(oid.to_string()).dim());
                }
            }
            println!();
        }

        // Summary
        if !self.quiet() {
            if report.total_issues() == 0 {
                println!(
                    "{} Repository integrity: {}",
                    style("✅").green().bold(),
                    style("PERFECT").green().bold()
                );
            } else if !report.has_errors() {
                let mut parts = Vec::new();
                if !warnings.is_empty() {
                    parts.push(format!("{} warning(s)", warnings.len()));
                }
                if !info.is_empty() {
                    parts.push(format!("{} info", info.len()));
                }
                if !not_downloaded.is_empty() {
                    parts.push(format!(
                        "{} branch(es) still on the server",
                        not_downloaded.len()
                    ));
                }
                let detail = if parts.is_empty() {
                    String::new()
                } else {
                    format!(" ({})", parts.join(", "))
                };
                println!(
                    "{} Repository integrity: {}{}",
                    style("✓").green(),
                    style("OK").green(),
                    detail
                );
            } else {
                println!(
                    "{} Repository integrity: {} ({} error(s), {} warning(s))",
                    style("✗").red().bold(),
                    style("FAILED").red().bold(),
                    errors.len(),
                    warnings.len()
                );

                if !report.repairable_issues().is_empty() {
                    println!();
                    println!(
                        "{} {} issue(s) can be repaired with: {}",
                        style("💡").yellow(),
                        report.repairable_issues().len(),
                        style("takewhale fsck --repair").cyan()
                    );
                }
            }
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_status_means_a_refused_login() {
        let text = |e: anyhow::Error| describe_remote_error("origin", &e);

        let port =
            anyhow::anyhow!("error sending request for url (http://127.0.0.1:40123/r/info/refs)");
        assert!(text(port).contains("could not be reached"));

        let oid = anyhow::anyhow!("GET /objects/ab403cd failed: 500 Internal Server Error");
        assert!(text(oid).contains("returned an error"));

        for status in [401, 403] {
            let e = takewhale_protocol::http_error::http_error("GET", "/info/refs", status, "");
            assert!(text(anyhow::Error::new(e)).contains("refused the login"));
        }
    }

    /// #269: `fsck --repair` asks a stub server for its refs with an expired
    /// keychain sign-in. Returns the sign-in headers of its `info/refs`
    /// requests and what the keychain then holds for that server. The mock
    /// keychain needs an OS store to start from, which Linux CI lacks.
    #[cfg(any(windows, target_os = "macos"))]
    #[allow(clippy::await_holding_lock)] // the env lock is held for the whole run
    async fn repair_with_a_stale_keychain_login(
        reject: &'static str,
    ) -> (Vec<String>, Option<String>) {
        use crate::commands::download::full_url_download_tests::{Restore, repo, server};
        use crate::commands::utils::test_support::REPO_ENV_LOCK;

        takewhale_protocol::ensure_crypto_provider();
        let _guard = REPO_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _keyring = Restore::of("TAKEWHALE_NO_KEYRING");
        let _token = Restore::of("TAKEWHALE_TOKEN");
        let _key = Restore::of("TAKEWHALE_API_KEY");
        let _repo_var = Restore::of("TAKEWHALE_REPO");
        takewhale_test_utils::remove_var("TAKEWHALE_NO_KEYRING");
        // Start the OS store first, so that it cannot replace the mock.
        keyring::Entry::store_status().as_ref().unwrap();
        keyring_core::set_default_store(keyring_core::mock::Store::new().unwrap());

        let (base, seen) = server(reject).await;
        let entry = || keyring::Entry::new("takewhale", &base).unwrap();
        entry().set_password("bearer:old").unwrap();
        // No config token: the keychain tier answers first.
        let tmp = repo(&[("origin", format!("{base}/r"), None)]).await;
        let takewhale_dir = tmp.path().join(".takewhale");
        let storage: std::sync::Arc<dyn takewhale_storage::StorageBackend> = std::sync::Arc::new(
            takewhale_storage::LocalBackend::new(takewhale_dir.join("objects"))
                .await
                .unwrap(),
        );
        let repair = FsckRepair::new(storage.clone());
        let mut done = RepairOutcome::default();
        restore_from_remote(tmp.path(), &takewhale_dir, &storage, &repair, &mut done).await;

        let asked = seen
            .lock()
            .unwrap()
            .iter()
            .filter(|(path, _)| path.ends_with("/info/refs"))
            .map(|(_, auth)| auth.clone())
            .collect();
        (asked, entry().get_password().ok())
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[tokio::test]
    async fn repair_signs_in_again_once_after_a_stale_keychain_login() {
        let (asked, saved) = repair_with_a_stale_keychain_login("Bearer old").await;
        assert_eq!(
            asked,
            ["Bearer old", ""],
            "one retry, without the old login"
        );
        assert_eq!(saved, None, "the refused login is dropped");
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[tokio::test]
    async fn repair_stops_after_two_tries_when_the_second_login_is_refused_too() {
        let (asked, saved) = repair_with_a_stale_keychain_login("*").await;
        assert_eq!(asked, ["Bearer old", ""], "never a third try");
        assert_eq!(saved, None, "the refused login is dropped");
    }

    #[test]
    fn hint_paths_read_back_as_one_word() {
        assert_eq!(shell_word("dir/big.bin"), "dir/big.bin");
        assert_eq!(shell_word("-x.bin"), "-x.bin");
        assert_eq!(shell_word("a b.bin"), "'a b.bin'");
        assert_eq!(shell_word("$HOME.bin"), "'$HOME.bin'");
        assert_eq!(shell_word("it's \"x\".bin"), "'it'\\''s \"x\".bin'");
        assert_eq!(shell_word("`x`"), "'`x`'");
    }
}
