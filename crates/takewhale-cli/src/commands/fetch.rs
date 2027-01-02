// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Fetch remote changes without merging.
//!
//! The `fetch` command downloads objects and refs from a remote repository
//! without integrating them into the local branches.

use super::super::repo::{collect_local_have, create_storage_backend, find_repo_root};
use crate::output;
use crate::progress::{OperationStats, ProgressTracker};
use anyhow::Result;
use clap::Parser;
use console::style;
use futures::StreamExt;
use serde::Serialize;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use takewhale_versioning::{ObjectDatabase, Ref, RefDatabase};

/// One ref moved by a transfer command (`old` is `None` for a new ref).
/// Shared by `fetch`, `pull` and `push` machine output.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export, export_to = "../../../ui/src/api/generated/"))]
pub struct RefUpdateReport {
    pub name: String,
    pub old: Option<String>,
    pub new: String,
}

/// `fetch --machine` data.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export, export_to = "../../../ui/src/api/generated/"))]
pub struct FetchReport {
    pub remote: String,
    pub branches_updated: usize,
    pub branches_up_to_date: usize,
    pub tags_updated: usize,
    pub pruned: usize,
    #[cfg_attr(test, ts(type = "number"))]
    pub bytes_downloaded: u64,
    pub ref_updates: Vec<RefUpdateReport>,
}

/// Fetch changes from a remote repository
///
/// Downloads objects and refs from a remote repository and updates
/// remote tracking refs (refs/remotes/<remote>/<branch>). Does not
/// modify local branches or working directory.
///
/// By default, fetches only the current branch from the remote.
#[derive(Parser, Debug)]
#[command(after_help = "EXAMPLES:
    # Fetch the current branch from its upstream remote (default; else origin)
    takewhale fetch

    # Fetch from a specific remote
    takewhale fetch upstream

    # Fetch a specific branch
    takewhale fetch origin main

    # Fetch all branches in parallel (up to TAKEWHALE_FETCH_BRANCH_CONCURRENCY=4)
    takewhale fetch --all

SEE ALSO:
    takewhale-pull(1), takewhale-push(1), takewhale-clone(1)")]
pub struct FetchCmd {
    /// Remote name (defaults to the current branch's upstream remote, else origin)
    #[arg(value_name = "REMOTE")]
    pub remote: Option<String>,

    /// Branch to fetch (fetches current branch by default; use --all for all branches)
    #[arg(value_name = "BRANCH")]
    pub branch: Option<String>,

    /// Fetch all branches from the remote
    #[arg(long)]
    pub all: bool,

    /// Prune remote tracking refs that no longer exist on remote
    #[arg(short, long)]
    pub prune: bool,

    /// Quiet mode
    #[arg(short, long)]
    pub quiet: bool,

    /// Verbose mode
    #[arg(short, long)]
    pub verbose: bool,

    /// Run as a step of another command (`branch switch`): the caller owns
    /// the `--machine` envelope, so this one must not print its own.
    #[arg(skip)]
    pub embedded: bool,
}

impl FetchCmd {
    /// Human chatter is silent under `--machine` (stdout is the envelope only).
    fn quiet(&self) -> bool {
        self.quiet || output::machine_mode()
    }

    fn verbose(&self) -> bool {
        self.verbose && !output::machine_mode()
    }

    pub async fn execute(&self) -> Result<()> {
        let result = self.run().await;
        // Whatever happened, a branch whose commit arrived is no longer
        // "not downloaded yet" (BUG-006). Covers early returns and errors.
        if let Ok(root) = find_repo_root()
            && let Ok(storage) = create_storage_backend(&root).await
        {
            let odb = ObjectDatabase::with_smart_compression(Arc::clone(&storage), 1000);
            crate::repo::prune_lazy_refs(&root, &storage, &odb).await;
        }
        result
    }

    async fn run(&self) -> Result<()> {
        let start_time = Instant::now();
        let mut stats = OperationStats::for_operation("fetch");
        let progress = ProgressTracker::new(self.quiet());

        let repo_root = find_repo_root()?;
        let default_remote;
        let remote = match self.remote.as_deref() {
            Some(name) => name,
            None => {
                default_remote = super::super::repo::default_remote(&repo_root).await;
                default_remote.as_str()
            }
        };

        // Find repository root
        let storage_path = repo_root.join(".takewhale");
        let storage = create_storage_backend(&repo_root).await?;
        let refdb = RefDatabase::new(&storage_path);

        // Load config to get remote URL
        let config = takewhale_config::Config::load(&repo_root).await?;
        let remote_url = config
            .resolve_remote_url(remote)
            .map_err(crate::output::remote_missing)?;

        if !self.quiet() {
            println!(
                "{} Fetching from {}...",
                style("📥").cyan().bold(),
                style(remote).yellow()
            );
        }

        if self.verbose() {
            println!("  Remote URL: {}", output::bare_url(&remote_url));
        }

        // Initialize protocol client and ODB. Honour [performance]
        // upload_concurrency from the repo config so users can tune parallel
        // chunk fan-out without setting TAKEWHALE_UPLOAD_CONCURRENCY in the env.
        let fetches_partial =
            takewhale_versioning::partial::load(&repo_root).is_some_and(|p| p.remote == remote);
        let (mut credentials, cred_source) =
            crate::repo::resolve_credentials_tiered(&repo_root, &config, remote, &remote_url);
        let build_client = |creds: takewhale_protocol::Credentials| {
            let mut c =
                takewhale_protocol::ProtocolClient::new(remote_url.clone()).with_credentials(creds);
            if let Some(n) = config.performance.upload_concurrency {
                c = c.with_concurrent_uploads(n);
            }
            if let Some(n) = config.performance.download_concurrency {
                c = c.with_concurrent_downloads(n);
            }
            // #154: fetches from the remote a partial clone came from leave
            // large files there; other remotes send everything.
            let c = c.with_partial(fetches_partial);
            // #182: record what each such fetch leaves out, for fsck.
            if fetches_partial {
                c.with_promised_log(repo_root.clone())
            } else {
                c
            }
        };
        // Arc-wrap for the parallel --all path (pull_streaming/download_chunked_objects take &self).
        let mut client = Arc::new(build_client(credentials.clone()));

        // DC-7: refuse before any object moves when this repository and the
        // remote disagree about encryption. Without it a sealed object arrived
        // and failed deep in the compressor talking about MGEN envelopes, with
        // nothing naming the actual problem. The returned key is push's
        // business only -- read paths have nothing to escrow.
        let _ = crate::encryption::verify_remote_key_compatible(&repo_root, &client).await?;
        let odb = Arc::new(ObjectDatabase::with_smart_compression(
            Arc::clone(&storage),
            1000,
        ));

        // Get remote refs
        let fetch_spinner = progress.spinner("Fetching remote refs...");
        // First authenticated call of this command — a cached keychain
        // credential may have expired; on a 401, invalidate it and retry
        // once with the next tier (I11).
        let mut remote_refs = match client.get_refs().await {
            Ok(r) => r,
            Err(e) if crate::repo::invalidate_on_unauthorized(&remote_url, cred_source, &e) => {
                credentials =
                    crate::repo::resolve_credentials(&repo_root, &config, remote, &remote_url);
                client = Arc::new(build_client(credentials.clone()));
                client.get_refs().await?
            }
            Err(e) => return Err(e),
        };
        crate::repo::remember_credentials(&remote_url, &credentials);
        // --prune goes by these: a refused name is not a deleted one.
        let advertised: Vec<String> = remote_refs.refs.iter().map(|r| r.name.clone()).collect();
        drop_bad_ref_names(&mut remote_refs.refs);
        fetch_spinner.finish_with_message("Remote refs fetched");

        // Compute the full local have-set ONCE for this fetch (moved ahead of
        // the branch-fetch machinery below so tag-fetching can reuse it too).
        // The server expands these OIDs into a full object closure and prunes
        // anything already on the client from the pack walk.
        let local_have = collect_local_have(&refdb, &repo_root, &storage, &odb).await;
        if self.verbose() {
            println!("  Local have-set: {} refs", local_have.len());
        }

        // Tags auto-fetch like git — tag objects are tiny, so there's no
        // --tags flag to opt in. Runs unconditionally (even if no branches
        // need updating below) so a plain `fetch` always picks up new tags.
        // Shared with `clone` (see fetch_tags below). A tag's target commit
        // may not be reachable from any
        // branch we fetch below, so fetch_tags downloads its own object
        // closure for anything missing from the local ODB.
        let tags_updated = fetch_tags(
            &refdb,
            &storage,
            &odb,
            &storage_path,
            &remote_refs.refs,
            &client,
            &local_have,
            self.verbose(),
        )
        .await?;
        if tags_updated > 0 && !self.quiet() {
            println!("  {} Fetched {} tag(s)", style("🏷").cyan(), tags_updated);
        }

        // Filter to branches (refs/heads/*)
        let remote_branches: Vec<_> = remote_refs
            .refs
            .iter()
            .filter(|r| r.name.starts_with("refs/heads/"))
            .collect();

        if self.verbose() {
            println!("  Found {} remote branches", remote_branches.len());
        }

        // Determine which branches to fetch.
        //
        // Default: current branch only — avoids unintentional multi-TB parallel
        // download on a plain `takewhale fetch` in a large media repo.
        // Use --all to explicitly fetch all branches in parallel.
        let branches_to_fetch: Vec<_> = if let Some(branch) = &self.branch {
            let full_ref = takewhale_versioning::normalize_ref_name(branch);
            remote_branches
                .iter()
                .filter(|r| r.name == full_ref)
                .copied()
                .collect()
        } else if self.all {
            remote_branches.clone()
        } else {
            // Default: resolve HEAD symref → current branch ref name.
            let current_ref = refdb
                .read("HEAD")
                .await
                .ok()
                .and_then(|h| h.target)
                .unwrap_or_else(|| "refs/heads/main".to_string());
            remote_branches
                .iter()
                .filter(|r| r.name == current_ref)
                .copied()
                .collect()
        };

        // A plain fetch downloads only the current branch, but records every
        // server branch it has not seen yet, without its objects, as clone
        // does. `branch switch` then downloads one on use. Listed in the
        // "not downloaded" file so fsck reports Info, not a broken ref.
        if self.branch.is_none() && !self.all {
            let mut listed = Vec::new();
            let mut new_branches = Vec::new();
            for r in &remote_branches {
                let name = r.name.strip_prefix("refs/heads/").unwrap_or(&r.name);
                let tracking = format!("refs/remotes/{remote}/{name}");
                let Ok(oid) = takewhale_versioning::Oid::from_hex(&r.oid) else {
                    continue;
                };
                if branches_to_fetch.iter().any(|b| b.name == r.name) {
                    continue;
                }
                // A ref already at the server's commit is rewritten, which
                // repairs one that lost its "not downloaded" mark; one at an
                // older commit is left to `fetch <branch>`.
                let existing = refdb.read(&tracking).await.ok().and_then(|e| e.oid);
                if existing.is_some_and(|e| e != oid) {
                    continue;
                }
                listed.push((tracking, oid));
                if existing.is_none() {
                    new_branches.push(name);
                }
            }
            crate::repo::write_tracking_refs(&refdb, &repo_root, &storage, &odb, &listed).await?;
            if !self.quiet() {
                for name in new_branches {
                    println!("  {} New branch on server: {name}", style("+").green());
                }
            }
        }

        if branches_to_fetch.is_empty() {
            if let Some(branch) = &self.branch {
                anyhow::bail!("Branch '{}' not found on remote", branch);
            } else {
                if !self.quiet() {
                    println!("{} No branches to fetch", style("ℹ").blue());
                }
                if output::machine_mode() && !self.embedded {
                    return output::emit_ok(&FetchReport {
                        remote: remote.to_string(),
                        branches_updated: 0,
                        branches_up_to_date: 0,
                        tags_updated,
                        pruned: 0,
                        bytes_downloaded: 0,
                        ref_updates: Vec::new(),
                    });
                }
                return Ok(());
            }
        }

        // Create refs/remotes/<remote>/ directory if needed
        let remotes_dir = storage_path.join("refs").join("remotes").join(remote);
        std::fs::create_dir_all(&remotes_dir)?;

        // Max parallel branch fetches for --all. Default 4.
        // Set TAKEWHALE_FETCH_BRANCH_CONCURRENCY=1 to force sequential.
        let branch_concurrency: usize = std::env::var("TAKEWHALE_FETCH_BRANCH_CONCURRENCY")
            .ok()
            .and_then(|v| {
                v.parse().ok().or_else(|| {
                    tracing::warn!("TAKEWHALE_FETCH_BRANCH_CONCURRENCY='{}' is not a valid usize, using default 4", v);
                    None
                })
            })
            .unwrap_or(4)
            .max(1);

        let mut branches_updated = 0;
        let mut branches_uptodate = 0;
        let mut ref_updates: Vec<RefUpdateReport> = Vec::new();

        if self.all && branches_to_fetch.len() > 1 && branch_concurrency > 1 {
            // === Parallel --all path ===
            // Phase 1: determine which branches need fetching (sequential — cheap local I/O).
            // Phase 2: fan-out network fetch across branches concurrently.
            // Phase 3: serialize ref writes (ref-write barrier — preserves ODB consistency).
            //
            // Large-file safety: per-branch chunk downloads are bounded by
            // TAKEWHALE_DOWNLOAD_CONCURRENCY; B4 (TAKEWHALE_STREAM_CHUNK_TO_DISK) prevents
            // RAM blowup when fetching multi-GB branches in parallel.

            struct PendingFetch {
                oid_str: String,
                tracking_ref_name: String,
                branch_name: String,
            }

            let mut pending: Vec<PendingFetch> = Vec::new();
            for branch_ref in &branches_to_fetch {
                let branch_name = branch_ref
                    .name
                    .strip_prefix("refs/heads/")
                    .unwrap_or(&branch_ref.name)
                    .to_string();
                let tracking_ref_name = format!("refs/remotes/{}/{}", remote, branch_name);
                let needs_update = !tip_current(
                    &refdb,
                    &repo_root,
                    &storage,
                    &odb,
                    &tracking_ref_name,
                    &branch_ref.oid,
                )
                .await;
                if needs_update {
                    pending.push(PendingFetch {
                        oid_str: branch_ref.oid.clone(),
                        tracking_ref_name,
                        branch_name,
                    });
                } else {
                    branches_uptodate += 1;
                    if self.verbose() {
                        println!("  {} is up to date", branch_name);
                    }
                }
            }

            struct FetchResult {
                tracking_ref_name: String,
                remote_oid: takewhale_versioning::Oid,
                branch_name: String,
                oid_short: String,
            }

            if !self.quiet() && !pending.is_empty() {
                println!(
                    "  Fetching {} branch(es) in parallel (concurrency {})",
                    pending.len(),
                    branch_concurrency
                );
            }

            // Cap per-branch download concurrency so total in-flight stays bounded.
            // Without a divisor, branch_concurrency × TAKEWHALE_DOWNLOAD_CONCURRENCY ×
            // TAKEWHALE_RANGE_PARALLEL = 4 × 32 × 4 = 512 simultaneous TCP requests —
            // same pool-exhaustion shape as the old B2 push bug. At defaults: 4 × 8 × 4 = 128.
            // Single-branch path (branch_concurrency=1): cap = max(32/1,8)=32, identical to today.
            // Override: TAKEWHALE_FETCH_DOWNLOAD_CONCURRENCY.
            let base_dl_concurrency: usize = std::env::var("TAKEWHALE_DOWNLOAD_CONCURRENCY")
                .ok()
                .and_then(|s| {
                    s.parse().ok().or_else(|| {
                        tracing::warn!("TAKEWHALE_DOWNLOAD_CONCURRENCY='{}' is not a valid usize, using default 32", s);
                        None
                    })
                })
                .filter(|n: &usize| *n > 0)
                .unwrap_or(32);
            let download_per_branch: usize = std::env::var("TAKEWHALE_FETCH_DOWNLOAD_CONCURRENCY")
                .ok()
                .and_then(|s| {
                    s.parse::<usize>().ok().or_else(|| {
                        tracing::warn!("TAKEWHALE_FETCH_DOWNLOAD_CONCURRENCY='{}' is not a valid usize, using computed default", s);
                        None
                    })
                })
                .filter(|n| *n > 0)
                .unwrap_or_else(|| (base_dl_concurrency / branch_concurrency).max(8));

            // #260: every tip is listed as unfinished before any of it arrives.
            let wanted: Vec<takewhale_versioning::Oid> = pending
                .iter()
                .map(|p| {
                    takewhale_versioning::Oid::from_hex(&p.oid_str)
                        .map_err(|e| anyhow::anyhow!("Invalid remote OID: {}", e))
                })
                .collect::<Result<_>>()?;
            // Shared `chunks.lock` while chunks are reused and manifests
            // written, taken before the tips are listed: `finish_incoming` in
            // another process clears an absent tip only while it is free.
            let chunks_lock = crate::chunks_lock::shared(&repo_root).await?;
            crate::repo::mark_incoming(&repo_root, &wanted)?;
            let fetched: Vec<anyhow::Result<(FetchResult, Vec<takewhale_versioning::Oid>)>> =
                futures::stream::iter(pending)
                    .map(|p| {
                        let client = Arc::new(client.with_download_cap(download_per_branch));
                        let odb = Arc::clone(&odb);
                        let local_have = local_have.clone();
                        // Box::pin avoids large_futures lint; state machine lives on heap.
                        Box::pin(async move {
                            // One id for marker, request and tracking ref (#260).
                            let remote_oid = takewhale_versioning::Oid::from_hex(&p.oid_str)
                                .map_err(|e| anyhow::anyhow!("Invalid remote OID: {}", e))?;
                            // #253: large files are downloaded after every
                            // branch, in one call, so a piece two branches share
                            // is fetched once.
                            let chunked_oids =
                                client.pull_streaming(&odb, &remote_oid, local_have).await?;
                            let oid_short = crate::output::short_id(&p.oid_str, false).to_owned();
                            Ok::<(FetchResult, Vec<takewhale_versioning::Oid>), anyhow::Error>((
                                FetchResult {
                                    tracking_ref_name: p.tracking_ref_name,
                                    remote_oid,
                                    branch_name: p.branch_name,
                                    oid_short,
                                },
                                chunked_oids,
                            ))
                        })
                    })
                    .buffer_unordered(branch_concurrency)
                    .collect()
                    .await;

            let mut fetch_results: Vec<FetchResult> = Vec::with_capacity(fetched.len());
            let mut all_chunked: Vec<takewhale_versioning::Oid> = Vec::new();
            let mut listed = std::collections::HashSet::new();
            for r in fetched {
                let (f, chunked) = r?;
                all_chunked.extend(chunked.into_iter().filter(|o| listed.insert(*o)));
                fetch_results.push(f);
            }
            if !all_chunked.is_empty() {
                client
                    .download_chunked_objects(&odb, &all_chunked, |_, _, _| {})
                    .await?;
            }
            // Cleared only once every branch arrived: a branch still on its
            // way has no tip yet, and the re-test would clear it as absent.
            drop(chunks_lock);
            crate::repo::finish_incoming(&repo_root, &storage, &odb, &wanted).await;
            for f in fetch_results {
                ref_updates.push(RefUpdateReport {
                    old: refdb
                        .read(&f.tracking_ref_name)
                        .await
                        .ok()
                        .and_then(|r| r.oid)
                        .map(|o| o.to_hex()),
                    name: f.tracking_ref_name.clone(),
                    new: f.remote_oid.to_hex(),
                });
                let tracking_ref = Ref::new_direct(f.tracking_ref_name, f.remote_oid);
                refdb.write(&tracking_ref).await?;
                branches_updated += 1;
                if !self.quiet() {
                    println!(
                        "  {} {} -> {}",
                        style("→").cyan(),
                        f.branch_name,
                        f.oid_short
                    );
                }
            }
        } else {
            // === Sequential path: single branch, or TAKEWHALE_FETCH_BRANCH_CONCURRENCY=1 ===
            for branch_ref in &branches_to_fetch {
                let branch_name = branch_ref
                    .name
                    .strip_prefix("refs/heads/")
                    .unwrap_or(&branch_ref.name);
                let tracking_ref_name = format!("refs/remotes/{}/{}", remote, branch_name);

                // Check if tracking ref is already up to date.
                //
                // BUG-008: a matching tracking-ref OID is NOT sufficient — clone
                // pre-populates tracking refs for every advertised branch but
                // only ships objects reachable from the default branch, so
                // `refs/remotes/origin/feat-*` can point at commits that are
                // not yet in the local ODB. Without this check, a subsequent
                // `fetch origin feat-x` would short-circuit on the matching
                // OID and never download the missing objects, leaving the
                // user unable to check out the branch.
                //
                // We use `ObjectDatabase::exists()` (cache-first + storage
                // existence probe) so this adds one cheap I/O per branch
                // without ever loading object content into memory.
                // #260: and only if everything behind that commit is here.
                let needs_update = !tip_current(
                    &refdb,
                    &repo_root,
                    &storage,
                    &odb,
                    &tracking_ref_name,
                    &branch_ref.oid,
                )
                .await;

                if !needs_update {
                    branches_uptodate += 1;
                    if self.verbose() {
                        println!("  {} is up to date", branch_name);
                    }
                    continue;
                }

                if self.verbose() {
                    println!("  Fetching {}...", branch_name);
                }

                let download_pb = progress.spinner(&format!("Fetching {}...", branch_name));
                // Shared `chunks.lock` while chunks are reused and manifests written.
                let chunks_lock = crate::chunks_lock::shared(&repo_root).await?;
                // One id for marker, request and tracking ref (#260).
                let remote_oid = takewhale_versioning::Oid::from_hex(&branch_ref.oid)
                    .map_err(|e| anyhow::anyhow!("Invalid remote OID: {}", e))?;
                crate::repo::mark_incoming(&repo_root, &[remote_oid])?;
                let chunked_oids = client
                    .pull_streaming(&odb, &remote_oid, local_have.clone())
                    .await?;
                download_pb.finish_with_message(format!("Fetched {}", branch_name));

                if !chunked_oids.is_empty() {
                    // Same bar as `pull`: bytes, speed, time left.
                    let chunk_pb = progress.download_bar("Downloading large files", 0);
                    let bar = chunk_pb.clone();
                    let (chunks_downloaded, chunk_bytes) = client
                        .download_chunked_objects(&odb, &chunked_oids, move |done, total, msg| {
                            if bar.length() != Some(total) {
                                bar.set_length(total);
                                bar.reset_eta();
                            }
                            bar.set_position(done);
                            bar.set_message(msg.to_string());
                        })
                        .await?;
                    chunk_pb.finish_with_message(format!("Downloaded {chunks_downloaded} chunks"));
                    // RP-2: fetch keeps its own OperationStats, so it must
                    // credit the same figure pull and clone do — otherwise the
                    // one command whose whole job is transferring data is the
                    // one reporting none.
                    stats.bytes_downloaded += chunk_bytes;
                    if self.verbose() {
                        println!("    Downloaded {} chunks", chunks_downloaded);
                    }
                }

                drop(chunks_lock);
                crate::repo::finish_incoming(&repo_root, &storage, &odb, &[remote_oid]).await;

                ref_updates.push(RefUpdateReport {
                    old: refdb
                        .read(&tracking_ref_name)
                        .await
                        .ok()
                        .and_then(|r| r.oid)
                        .map(|o| o.to_hex()),
                    name: tracking_ref_name.clone(),
                    new: remote_oid.to_hex(),
                });
                let tracking_ref = Ref::new_direct(tracking_ref_name.clone(), remote_oid);
                refdb.write(&tracking_ref).await?;

                branches_updated += 1;

                if !self.quiet() {
                    println!(
                        "  {} {} -> {}",
                        style("→").cyan(),
                        branch_name,
                        crate::output::short_id(&branch_ref.oid, false)
                    );
                }
            }
        }

        // Prune stale tracking refs if requested.
        // Always compare against ALL remote branches (not just branches_to_fetch),
        // so pruning works correctly when only fetching a subset of branches.
        let mut pruned = 0;
        if self.prune {
            let stale_count = self
                .prune_stale_refs(&refdb, &repo_root, remote, &advertised)
                .await?;
            pruned = stale_count;
            if stale_count > 0 && !self.quiet() {
                println!(
                    "{} Pruned {} stale tracking refs",
                    style("🗑").yellow(),
                    stale_count
                );
            }
        }

        // Summary
        stats.duration_ms = start_time.elapsed().as_millis() as u64;
        if !self.quiet() {
            if branches_updated > 0 {
                println!(
                    "\n{} Fetched {} branches ({} already up to date)",
                    style("✅").green().bold(),
                    branches_updated,
                    branches_uptodate
                );
            } else {
                println!("\n{} All branches up to date", style("✓").green());
            }
            println!("{} {}", style("📊").cyan(), stats.summary());
        }

        // Save stats for later retrieval by stats command
        if let Err(e) = stats.save(&storage_path) {
            tracing::warn!("Failed to save operation stats: {}", e);
        }

        if output::machine_mode() && !self.embedded {
            return output::emit_ok(&FetchReport {
                remote: remote.to_string(),
                branches_updated,
                branches_up_to_date: branches_uptodate,
                tags_updated,
                pruned,
                bytes_downloaded: stats.bytes_downloaded,
                ref_updates,
            });
        }
        Ok(())
    }

    /// Prune remote tracking refs that no longer exist on remote
    async fn prune_stale_refs(
        &self,
        refdb: &RefDatabase,
        repo_root: &std::path::Path,
        remote: &str,
        advertised: &[String],
    ) -> Result<usize> {
        let mut pruned = 0;

        // List all local tracking refs for this remote
        let tracking_refs = refdb.list(&format!("remotes/{}", remote)).await?;

        // Find refs that don't exist on remote
        for tracking_ref in tracking_refs {
            let branch_name = tracking_ref
                .strip_prefix(&format!("refs/remotes/{}/", remote))
                .unwrap_or(&tracking_ref);
            let remote_ref_name = format!("refs/heads/{}", branch_name);

            let exists_on_remote = advertised.contains(&remote_ref_name);

            if !exists_on_remote {
                if self.verbose() {
                    println!("  Pruning stale ref: {}", tracking_ref);
                }
                refdb.delete(&tracking_ref).await?;
                if let Err(e) = takewhale_versioning::lazy_refs::forget(repo_root, &tracking_ref) {
                    tracing::warn!("lazy-refs not updated: {e}");
                }
                pruned += 1;
            }
        }

        Ok(pruned)
    }
}

/// Whether the tracking ref `tracking` already names the server's `server_oid`
/// and that tip is held: its commit and everything behind it are here
/// (BUG-008, #260). A clone records every server branch without its objects,
/// and a cut download can leave a tip stored without its history.
async fn tip_current(
    refdb: &RefDatabase,
    repo_root: &Path,
    storage: &Arc<dyn takewhale_storage::StorageBackend>,
    odb: &ObjectDatabase,
    tracking: &str,
    server_oid: &str,
) -> bool {
    let Ok(existing) = refdb.read(tracking).await else {
        return false;
    };
    if existing.oid.map(|o| o.to_hex()).as_deref() != Some(server_oid) {
        return false;
    }
    match takewhale_versioning::Oid::from_hex(server_oid) {
        Ok(oid) => crate::repo::is_held(repo_root, storage, odb, &oid)
            .await
            .unwrap_or(false),
        Err(_) => false,
    }
}

/// A server's branch and tag names become files under `.takewhale/refs`: one
/// that is no ref name is left out with a warning, and the rest goes on.
pub(crate) fn drop_bad_ref_names(refs: &mut Vec<takewhale_protocol::RefInfo>) {
    refs.retain(|r| {
        if !r.name.starts_with("refs/heads/") && !r.name.starts_with("refs/tags/") {
            return true;
        }
        match takewhale_versioning::check_ref_name(&r.name) {
            Ok(()) => true,
            Err(e) => {
                let why = crate::output::scrub(&e.to_string());
                crate::output::warning(&format!("Skipped a name from the server: {why}"));
                false
            }
        }
    });
}

/// Write the tag refs (`refs/tags/*`) advertised by the remote into the local
/// ref database. An annotated tag is an object the ref points at, so it arrives
/// with it; `refs/tag-meta/*` from older clients is ignored.
///
/// Shared by `clone` and `fetch` — tags auto-fetch like git (tag objects are
/// tiny), so there is no `--tags` flag. Idempotent: re-running with an
/// unchanged remote just rewrites the same OIDs/content.
///
/// A tag's target commit isn't necessarily reachable from any branch we
/// fetch elsewhere (e.g. a tag on an unmerged or deleted branch), so it is
/// fetched here via its own `want` request whenever it is missing from the
/// local ODB, reusing the same pack machinery `clone`/branch-fetch use.
///
/// Returns the number of `refs/tags/*` refs written.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn fetch_tags(
    refdb: &RefDatabase,
    storage: &Arc<dyn takewhale_storage::StorageBackend>,
    odb: &ObjectDatabase,
    storage_path: &Path,
    remote_refs: &[takewhale_protocol::RefInfo],
    client: &takewhale_protocol::ProtocolClient,
    local_have: &[String],
    verbose: bool,
) -> Result<usize> {
    let repo_root = storage_path.parent().unwrap_or(storage_path);
    // Shared `chunks.lock` while tag objects and their chunks are written.
    let _chunks_lock = crate::chunks_lock::shared(repo_root).await?;
    let mut tag_count = 0;

    for ref_info in remote_refs {
        if ref_info.name.starts_with("refs/tags/")
            && let Ok(tag_oid) = takewhale_versioning::Oid::from_hex(&ref_info.oid)
        {
            // #260: a tag whose target arrived without its history is fetched.
            if !crate::repo::is_held(repo_root, storage, odb, &tag_oid)
                .await
                .unwrap_or(false)
            {
                crate::repo::mark_incoming(repo_root, &[tag_oid])?;
                // #154: a partial clone keeps large files out of tags too.
                let filter = client
                    .is_partial()
                    .then_some(takewhale_protocol::FILTER_LARGE);
                match client
                    .download_pack_streaming_filtered(
                        odb,
                        vec![ref_info.oid.clone()],
                        local_have.to_vec(),
                        filter,
                    )
                    .await
                {
                    Ok(chunked) if !chunked.is_empty() && filter.is_none() => {
                        if let Err(e) = client
                            .download_chunked_objects(odb, &chunked, |_, _, _| {})
                            .await
                        {
                            tracing::warn!(
                                "Failed to download chunked objects for tag {}: {}",
                                ref_info.name,
                                e
                            );
                            continue;
                        }
                    }
                    Ok(_) => {}
                    Err(e) => {
                        tracing::warn!("Failed to fetch objects for tag {}: {}", ref_info.name, e);
                        continue;
                    }
                }
                crate::repo::finish_incoming(repo_root, storage, odb, &[tag_oid]).await;
            }
            let tag_ref = Ref::new_direct(ref_info.name.clone(), tag_oid);
            refdb.write(&tag_ref).await?;
            tag_count += 1;
            if verbose {
                println!(
                    "  Created tag ref: {} -> {}",
                    ref_info.name,
                    crate::output::short_id(&ref_info.oid, false)
                );
            }
        }
    }

    Ok(tag_count)
}
