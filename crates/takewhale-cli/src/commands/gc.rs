// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

use crate::commands::rebase_state::RebaseState;
use crate::progress::ProgressTracker;
use crate::repo::create_storage_backend;
use anyhow::Result;
use clap::Parser;
use console::style;
use dialoguer::Confirm;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;
use takewhale_storage::StorageBackend;
use takewhale_versioning::{
    BranchManager, Commit, FileMode, Index, ObjectType, Oid, RefDatabase, RefType, Reflog,
    ReflogEntry, Tag, Tree, gc_grace_period, scan_state_oids,
};
use tracing::{debug, info, warn};

/// A state file and the test that its text is well formed.
type StateCheck<'a> = (&'a str, &'a dyn Fn(&str) -> bool);

// In machine mode stdout carries only the envelope, so every human `println!`
// in this module (including auto-gc triggered from other commands) goes quiet.
macro_rules! println {
    ($($t:tt)*) => {
        if !crate::output::machine_mode() {
            std::println!($($t)*)
        }
    };
}

/// Default horizon (in days) for protecting reflog-referenced commits from
/// gc. Entries older than this are no longer roots, matching git's
/// `gc.reflogExpire` behavior. `0` disables reflog roots entirely (old
/// behavior). Override via `TAKEWHALE_GC_REFLOG_HORIZON_DAYS`.
const DEFAULT_GC_REFLOG_HORIZON_DAYS: i64 = 90;

fn gc_reflog_horizon_days() -> i64 {
    std::env::var("TAKEWHALE_GC_REFLOG_HORIZON_DAYS")
        .ok()
        .and_then(|v| {
            v.parse::<i64>().ok().or_else(|| {
                tracing::warn!(
                    "TAKEWHALE_GC_REFLOG_HORIZON_DAYS='{}' is not a valid i64, using default {}",
                    v,
                    DEFAULT_GC_REFLOG_HORIZON_DAYS
                );
                None
            })
        })
        .unwrap_or(DEFAULT_GC_REFLOG_HORIZON_DAYS)
}

/// Clean up repository and optimize storage
#[derive(Parser, Debug)]
pub struct GcCmd {
    /// Skip pruning unreachable objects (by default, gc prunes)
    #[arg(long)]
    pub no_prune: bool,

    /// Auto gc threshold (run only if thresholds exceeded)
    #[arg(long)]
    pub auto: bool,

    /// Show what would be done without deleting
    #[arg(long)]
    pub dry_run: bool,

    /// Skip confirmation prompts (auto-confirm deletions)
    #[arg(long, short)]
    pub yes: bool,

    /// Quiet mode (minimal output)
    #[arg(short, long)]
    pub quiet: bool,

    /// Verbose mode (detailed output)
    #[arg(short, long)]
    pub verbose: bool,

    /// Repack loose objects into pack files
    #[arg(long)]
    pub repack: bool,

    /// Maximum objects per pack file (0 = unlimited)
    #[arg(long, default_value = "0")]
    pub max_pack_size: usize,
}

/// Reusable GC options struct.
///
/// Mirrors the CLI flags in `GcCmd` so that other code paths (e.g. auto-gc
/// triggered after `commit` / `pull` / `clone`) can invoke gc without going
/// through clap.
#[derive(Debug, Clone, Default)]
pub struct GcOptions {
    pub no_prune: bool,
    pub auto: bool,
    pub dry_run: bool,
    pub yes: bool,
    pub quiet: bool,
    pub verbose: bool,
    pub repack: bool,
    pub max_pack_size: usize,
}

impl From<&GcCmd> for GcOptions {
    fn from(cmd: &GcCmd) -> Self {
        Self {
            no_prune: cmd.no_prune,
            auto: cmd.auto,
            dry_run: cmd.dry_run,
            yes: cmd.yes,
            quiet: cmd.quiet,
            verbose: cmd.verbose,
            repack: cmd.repack,
            max_pack_size: cmd.max_pack_size,
        }
    }
}

/// Auto-gc threshold: minimum reclaimable bytes before auto-mode proceeds.
/// Below this, auto-gc exits silently (the work isn't worth the IO).
const AUTO_GC_MIN_RECLAIM_BYTES: u64 = 50 * 1024 * 1024; // 50 MiB

/// Auto-gc threshold: minimum orphan object count before auto-mode proceeds.
/// Catches "many small orphans" cases that don't trip the byte threshold.
const AUTO_GC_MIN_ORPHAN_COUNT: usize = 100;

/// Statistics collected during GC operation
#[derive(Debug, Default)]
struct GcStats {
    /// Total objects scanned
    objects_scanned: u64,

    /// Reachable objects found
    reachable_objects: u64,

    /// Unreachable objects found
    unreachable_objects: u64,

    /// Objects deleted
    objects_deleted: u64,

    /// Space reclaimed in bytes
    bytes_reclaimed: u64,

    /// Orphan manifests deleted
    manifests_deleted: u64,

    /// Orphan chunks deleted
    chunks_deleted: u64,

    /// Chunk bytes reclaimed
    chunk_bytes_reclaimed: u64,

    /// Orphan blob-level deltas deleted
    blob_deltas_deleted: u64,

    /// Orphan blob-level delta bytes reclaimed
    blob_delta_bytes_reclaimed: u64,

    /// Orphan chunk-level deltas deleted
    chunk_deltas_deleted: u64,

    /// Orphan chunk-level delta bytes reclaimed
    chunk_delta_bytes_reclaimed: u64,

    /// Objects packed by `--repack`
    packed_objects: u64,
    /// Of those, stored as differences from a newer version (ZP)
    stored_as_differences: u64,
    /// Size of the pack written by `--repack`
    pack_bytes: u64,
    /// Bytes saved by packing
    pack_bytes_saved: u64,
    /// Loose objects deleted after packing
    loose_objects_removed: u64,
    /// The chunk delete was skipped: writers held `chunks.lock` past the wait
    chunk_sweep_skipped: bool,
    /// Chunk keys this run's sweep deleted
    deleted_chunk_keys: Vec<String>,

    /// `--repack`: large files stored as differences from a newer version
    large_stored_as_differences: u64,
    /// Bytes the differences take (delta + meta) that are not yet netted
    /// against freed bytes (carried in `.takewhale/gc/zp-freeable`)
    large_zp_bytes: u64,
    /// Times a difference was encoded (kept or not)
    large_encode_calls: u64,
    /// Chunk keys conversions made unused and no sweep has deleted yet, with
    /// their stored sizes (this run's and earlier runs')
    large_freeable: HashMap<String, u64>,
    /// Of `large_freeable`, what this run's sweep deleted, minus the differences' bytes
    large_bytes_freed: u64,
    /// Large files kept as they are, by reason (state after this run)
    large_kept_remote: u64,
    large_kept_depth: u64,
    large_kept_gain: u64,
    /// Time taken for operation
    duration_secs: f64,

    /// Errors encountered
    errors: Vec<String>,
}

/// The words for the large-file figures. The GUI (`MaintenanceView.vue`)
/// shows the same text; `gui_uses_the_same_words` fails if they drift.
pub(crate) mod words {
    pub const STORED: &str = "Large files stored as differences";
    pub const FREED: &str = "Freed from large files";
    pub const KEPT_REMOTE: &str = "Large files kept: not on every remote";
    pub const KEPT_DEPTH: &str = "Large files kept: chain too long";
    pub const KEPT_GAIN: &str = "Large files kept: no space saved";
    pub const SKIPPED: &str = "Chunk clean-up skipped: writers are busy";
    pub const SKIPPED_HELP: &str = "The next clean-up tries again.";
    /// Shown when files were converted but nothing was freed yet.
    pub const GRACE_HINT: &str = "Freed after the grace period.";
}

impl GcStats {
    /// Note a chunk a conversion made unused. One entry per key: a chunk freed,
    /// re-used by a writer and freed again must not be credited twice.
    fn note_freeable(&mut self, key: String, bytes: u64) {
        self.large_freeable.insert(key, bytes);
    }

    /// Bytes freed on large files: the stored size of the chunks the
    /// conversions made unused **and** the sweep actually deleted, minus what
    /// the differences take. Never negative.
    fn credit_large_freed(&mut self, deleted_chunk_keys: &[String]) {
        let deleted: HashSet<&String> = deleted_chunk_keys.iter().collect();
        let freed: u64 = self
            .large_freeable
            .iter()
            .filter(|(key, _)| deleted.contains(key))
            .map(|(_, bytes)| bytes)
            .sum();
        // The differences' own bytes are netted once, against what is freed.
        let netted = freed.min(self.large_zp_bytes);
        self.large_bytes_freed = freed - netted;
        self.large_zp_bytes -= netted;
        self.large_freeable.retain(|key, _| !deleted.contains(key));
    }

    /// Format bytes into human-readable units
    fn format_bytes(bytes: u64) -> String {
        const KB: u64 = 1024;
        const MB: u64 = KB * 1024;
        const GB: u64 = MB * 1024;

        if bytes >= GB {
            format!("{:.2} GB", bytes as f64 / GB as f64)
        } else if bytes >= MB {
            format!("{:.2} MB", bytes as f64 / MB as f64)
        } else if bytes >= KB {
            format!("{:.2} KB", bytes as f64 / KB as f64)
        } else {
            format!("{} bytes", bytes)
        }
    }

    /// Print statistics summary
    fn print_summary(&self, quiet: bool, verbose: bool, dry_run: bool) {
        if quiet {
            return;
        }

        // #216: by default one line; the full table (and the phases above it) with -v.
        if !verbose {
            let removed = self.objects_deleted
                + self.manifests_deleted
                + self.chunks_deleted
                + self.blob_deltas_deleted
                + self.chunk_deltas_deleted;
            let freed = self.bytes_reclaimed
                + self.chunk_bytes_reclaimed
                + self.blob_delta_bytes_reclaimed
                + self.chunk_delta_bytes_reclaimed;
            // In a dry run the counts are what would go, so say so.
            let (rm, fr) = if dry_run {
                ("would remove", "would free")
            } else {
                ("removed", "freed")
            };
            crate::output::success(&format!(
                "gc: checked {} objects, {rm} {}, {fr} {} ({:.2}s)",
                self.objects_scanned,
                removed,
                Self::format_bytes(freed),
                self.duration_secs
            ));
        } else {
            self.print_table();
        }
        self.print_large_and_errors();
    }

    /// The full statistics table (`gc -v`).
    fn print_table(&self) {
        println!("\n{}", style("=== GC Statistics ===").bold().cyan());
        println!(
            "{:<25} {}",
            "Objects scanned:",
            style(self.objects_scanned).yellow()
        );
        println!(
            "{:<25} {}",
            "Reachable objects:",
            style(self.reachable_objects).green()
        );
        println!(
            "{:<25} {}",
            "Unreachable objects:",
            style(self.unreachable_objects).red()
        );
        println!(
            "{:<25} {}",
            "Objects deleted:",
            style(self.objects_deleted).red().bold()
        );
        println!(
            "{:<25} {}",
            "Space reclaimed:",
            style(Self::format_bytes(self.bytes_reclaimed))
                .yellow()
                .bold()
        );

        if self.manifests_deleted > 0 || self.chunks_deleted > 0 {
            println!(
                "{:<25} {}",
                "Manifests deleted:",
                style(self.manifests_deleted).red()
            );
            println!(
                "{:<25} {}",
                "Chunks deleted:",
                style(self.chunks_deleted).red()
            );
            println!(
                "{:<25} {}",
                "Chunk space reclaimed:",
                style(Self::format_bytes(self.chunk_bytes_reclaimed))
                    .yellow()
                    .bold()
            );
        }

        if self.blob_deltas_deleted > 0 {
            println!(
                "{:<25} {}",
                "Blob deltas deleted:",
                style(self.blob_deltas_deleted).red()
            );
            println!(
                "{:<25} {}",
                "Blob delta reclaimed:",
                style(Self::format_bytes(self.blob_delta_bytes_reclaimed))
                    .yellow()
                    .bold()
            );
        }

        if self.chunk_deltas_deleted > 0 {
            println!(
                "{:<25} {}",
                "Chunk deltas deleted:",
                style(self.chunk_deltas_deleted).red()
            );
            println!(
                "{:<25} {}",
                "Chunk delta reclaimed:",
                style(Self::format_bytes(self.chunk_delta_bytes_reclaimed))
                    .yellow()
                    .bold()
            );
        }

        println!("{:<25} {:.2}s", "Time taken:", self.duration_secs);
    }

    /// Large-file results and errors: shown with or without -v.
    fn print_large_and_errors(&self) {
        for (label, n) in [
            (words::STORED, self.large_stored_as_differences),
            (words::KEPT_REMOTE, self.large_kept_remote),
            (words::KEPT_DEPTH, self.large_kept_depth),
            (words::KEPT_GAIN, self.large_kept_gain),
        ] {
            if n > 0 {
                println!("{label}: {}", style(n).yellow());
            }
        }
        // The run that frees the chunks may be a later one that converted nothing.
        if self.large_stored_as_differences > 0 || self.large_bytes_freed > 0 {
            println!(
                "{}: {}",
                words::FREED,
                style(Self::format_bytes(self.large_bytes_freed))
                    .yellow()
                    .bold()
            );
        }
        if self.large_stored_as_differences > 0
            && self.large_bytes_freed == 0
            && !self.chunk_sweep_skipped
        {
            println!("{}", words::GRACE_HINT);
        }
        if self.chunk_sweep_skipped {
            println!(
                "{} {}",
                style(format!("{}.", words::SKIPPED)).yellow(),
                words::SKIPPED_HELP
            );
        }

        if !self.errors.is_empty() {
            println!(
                "\n{}",
                style(format!("⚠ {} errors encountered", self.errors.len())).yellow()
            );
        }
    }
}

/// gc deletes only what it has proven unused, so a file it cannot read stops it.
fn damaged(file: &str, why: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!(
        "cannot read {file}: {why}; aborting gc without deleting anything. \
         Repair it or restore it from a copy, then run gc again. Deleting it also \
         works, but the next gc then removes what only it kept."
    )
}

/// An object that reads but is not what its place says: nothing below it is known.
fn unparsed(oid: &Oid, what: &str, why: impl std::fmt::Display) -> anyhow::Error {
    anyhow::anyhow!(
        "cannot read object {oid} as {what}: {why}; aborting gc without deleting anything. \
         Run `takewhale fsck --full`."
    )
}

/// The text of a state file; `None` only when the file is absent.
fn read_state(path: &Path, shown: &str) -> Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(damaged(shown, e)),
    }
}

/// An absent folder is fine; one that cannot be looked at is not.
fn ensure_listable(dir: &Path, shown: &str) -> Result<()> {
    match std::fs::metadata(dir) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(damaged(shown, e)),
        _ => Ok(()),
    }
}

/// Garbage collector for unreferenced objects
struct GarbageCollector {
    storage: Arc<dyn StorageBackend>,
    odb: takewhale_versioning::ObjectDatabase,
    refdb: RefDatabase,
    /// The repository's `.takewhale` folder
    root: std::path::PathBuf,
    branch_mgr: BranchManager,
    reflog: Reflog,
    /// `Some` while walking from the refs: a version or tree missing there
    /// stops gc, unless it is one of these (branches a clone did not download).
    /// `None` for the other roots, which may name versions already collected.
    may_be_absent: std::sync::Mutex<Option<HashSet<Oid>>>,
    /// Every key in storage, listed once for the duration of one [`Self::scan`]
    /// (the scan runs inside every 100th commit via auto-gc, and listing the
    /// store seven times made it cost O(repo) times seven). `None` outside a
    /// scan, so every other caller lists fresh.
    snapshot: std::sync::Mutex<Option<Arc<Vec<String>>>>,
}

/// Everything one gc scan decided was reclaimable.
struct Scan {
    objects_scanned: u64,
    unreachable: Vec<(Oid, u64)>,
    orphan_manifests: Vec<String>,
    orphan_chunks: Vec<(String, u64)>,
    orphan_blob_deltas: Vec<(String, String, u64)>,
    orphan_chunk_deltas: Vec<(String, String, u64)>,
}

mod chunked;

impl GarbageCollector {
    /// The read-only scan: which loose objects, manifests, chunks and deltas
    /// are unreachable and past the grace period.
    async fn scan(&self, reachable: &mut HashSet<Oid>) -> Result<Scan> {
        *self.snapshot.lock().unwrap() = Some(Arc::new(self.storage.list_objects("").await?));
        let scan = self.scan_snapshotted(reachable).await;
        *self.snapshot.lock().unwrap() = None;
        scan
    }

    async fn scan_snapshotted(&self, reachable: &mut HashSet<Oid>) -> Result<Scan> {
        let objects_scanned = self.list_object_keys().await?.len() as u64;
        let unreachable = self.find_unreachable_objects(reachable).await?;
        let (orphan_manifests, orphan_chunks, live_chunk_ids) =
            self.find_orphan_chunks_and_manifests(reachable).await?;
        let orphan_blob_deltas = self.find_orphan_blob_deltas(reachable).await?;
        let orphan_chunk_deltas = self.find_orphan_chunk_deltas(&live_chunk_ids).await?;
        Ok(Scan {
            objects_scanned,
            unreachable,
            orphan_manifests,
            orphan_chunks,
            orphan_blob_deltas,
            orphan_chunk_deltas,
        })
    }
}

impl GarbageCollector {
    fn new(storage: Arc<dyn StorageBackend>, root_path: &Path) -> Self {
        // Create ODB for reading objects (including from pack files)
        let odb =
            takewhale_versioning::ObjectDatabase::with_smart_compression(storage.clone(), 1000);

        Self {
            storage: storage.clone(),
            odb,
            refdb: RefDatabase::new(root_path),
            root: root_path.to_path_buf(),
            branch_mgr: BranchManager::new(root_path),
            reflog: Reflog::new(root_path),
            may_be_absent: Default::default(),
            snapshot: std::sync::Mutex::new(None),
        }
    }

    /// `storage.list_objects(prefix)`, served from the scan snapshot when one
    /// is active.
    async fn keys(&self, prefix: &str) -> Result<Vec<String>> {
        let snap = self.snapshot.lock().unwrap().clone();
        match snap {
            Some(all) => Ok(all
                .iter()
                .filter(|k| k.starts_with(prefix))
                .cloned()
                .collect()),
            None => Ok(self.storage.list_objects(prefix).await?),
        }
    }

    /// Size of `key`, stat only. Unknown reads as 0, as before.
    async fn size_of(&self, key: &str) -> u64 {
        self.storage.head(key).await.ok().flatten().unwrap_or(0)
    }

    /// Every ref tip: HEAD, branches and tags. A tag may name a Tag object;
    /// `next_newer_versions` peels it.
    async fn collect_tips(&self) -> Result<Vec<Oid>> {
        let mut tips = Vec::new();
        if let Ok(head) = self.refdb.read("HEAD").await {
            if let Some(oid) = head.oid {
                tips.push(oid);
            } else if head.ref_type == RefType::Symbolic
                && let Ok(oid) = self.refdb.resolve("HEAD").await
            {
                tips.push(oid);
            }
        }
        for branch in self.branch_mgr.list().await? {
            tips.push(branch.oid);
        }
        for tag_name in self.branch_mgr.list_tags().await? {
            if let Ok(tag_ref) = self.refdb.read(&format!("refs/tags/{}", tag_name)).await
                && let Some(oid) = tag_ref.oid
            {
                tips.push(oid);
            }
        }
        Ok(tips)
    }

    /// The names under `refs/<namespace>`. A folder that cannot be listed stops
    /// gc; only an absent one holds nothing.
    async fn ref_names(&self, namespace: &str) -> Result<Vec<String>> {
        let shown = format!(".takewhale/refs/{namespace}");
        ensure_listable(&self.root.join("refs").join(namespace), &shown)?;
        self.refdb
            .list(namespace)
            .await
            .map_err(|e| damaged(&shown, e))
    }

    /// The object `name` points at, following symbolic refs. `None` only when a
    /// ref on the way is absent (an unborn branch, a dangling remote HEAD).
    async fn ref_root(&self, name: &str) -> Result<Option<Oid>> {
        let mut current = name.to_string();
        for _ in 0..10 {
            let read = self.refdb.read_if_exists(&current).await;
            let Some(r) = read.map_err(|e| damaged(&format!(".takewhale/{current}"), e))? else {
                return Ok(None);
            };
            match (r.oid, r.target) {
                (Some(oid), _) => return Ok(Some(oid)),
                (None, Some(target)) => current = target,
                (None, None) => break,
            }
        }
        Err(damaged(
            &format!(".takewhale/{name}"),
            "it leads to no version",
        ))
    }

    /// [`Self::ref_root`] for every ref in `namespace`.
    async fn ref_roots(&self, namespace: &str) -> Result<Vec<Oid>> {
        let mut oids = Vec::new();
        for name in self.ref_names(namespace).await? {
            match self.ref_root(&name).await {
                Ok(oid) => oids.extend(oid),
                // A temporary file left by a ref write that crashed is not a ref.
                Err(_) if name.ends_with(".mgtmp") => {}
                Err(e) => return Err(e),
            }
        }
        Ok(oids)
    }

    /// Build reachability graph from all branch refs AND current index
    async fn build_reachability_set(&self, repo_root: &Path) -> Result<HashSet<Oid>> {
        info!("Building reachability graph from refs");
        let mut reachable = HashSet::new();
        let lazy = takewhale_versioning::lazy_refs::load(repo_root);
        *self.may_be_absent.lock().unwrap() = Some(lazy.into_values().collect());

        // HEAD (detached, or through the branch it names)
        if let Some(oid) = self.ref_root("HEAD").await? {
            self.traverse_commit_chain(&oid, &mut reachable).await?;
        }

        // Traverse from all branch refs
        let branches = self.ref_roots("heads").await?;
        debug!("Found {} branches to traverse", branches.len());
        for oid in branches {
            self.traverse_commit_chain(&oid, &mut reachable).await?;
        }

        // Get all tags
        let tags = self.ref_roots("tags").await?;
        debug!("Found {} tags to traverse", tags.len());

        for mut oid in tags {
            // A lightweight tag names the commit itself; an annotated tag names
            // a Tag object, which is walked THROUGH to its target. The id must
            // not be marked before the walk, or the walk takes it as done.
            let mut kind = ObjectType::Commit;
            loop {
                let data = self.read_for_walk(&oid).await?;
                let Some(tag) = data.and_then(|data| Tag::deserialize(&data).ok()) else {
                    break;
                };
                reachable.insert(oid);
                (oid, kind) = (tag.target, tag.target_type);
                if kind != ObjectType::Tag {
                    break;
                }
            }
            match kind {
                ObjectType::Tree => self.traverse_tree(&oid, &mut reachable).await?,
                ObjectType::Blob => {
                    reachable.insert(oid);
                }
                _ => self.traverse_commit_chain(&oid, &mut reachable).await?,
            }
        }

        // Remote-tracking branches (VC-1): a commit fetched but not merged into
        // any local branch has no other root.
        let remotes = self.ref_roots("remotes").await?;
        for oid in &remotes {
            self.traverse_commit_chain(oid, &mut reachable).await?;
        }
        if !remotes.is_empty() {
            debug!("Protected {} remote-tracking ref(s) from gc", remotes.len());
        }

        // The roots below may name versions an earlier gc already collected.
        *self.may_be_absent.lock().unwrap() = None;

        // Protect reflog-referenced commits from gc, so `reflog`-based
        // recovery of a branch reset/rebase/etc. keeps working. Only
        // entries newer than the horizon are roots (matches git's
        // gc.reflogExpire); a horizon of 0 disables this entirely.
        let horizon_days = gc_reflog_horizon_days();
        if horizon_days != 0 {
            let cutoff = (horizon_days > 0)
                .then(|| chrono::Utc::now() - chrono::Duration::days(horizon_days));
            let zero_oid = Oid::from_bytes([0u8; 32]);

            ensure_listable(&self.root.join("logs"), ".takewhale/logs")?;
            ensure_listable(&self.root.join("logs/refs"), ".takewhale/logs/refs")?;
            let reflog_refs = self
                .reflog
                .list_refs()
                .await
                .map_err(|e| damaged(".takewhale/logs", e))?;
            let mut reflog_roots = 0usize;
            for ref_name in reflog_refs {
                let shown = format!(".takewhale/logs/{ref_name}");
                let text = read_state(&self.root.join("logs").join(&ref_name), &shown)?;
                for line in text.unwrap_or_default().lines() {
                    let (named, scanned) = match ReflogEntry::from_line(line) {
                        Ok(entry) => {
                            if cutoff.is_some_and(|c| entry.committer.timestamp < c) {
                                continue;
                            }
                            (vec![entry.old_oid, entry.new_oid], false)
                        }
                        // A damaged entry, or a later line of a long message:
                        // keep every id still readable in it.
                        Err(_) => (scan_state_oids(line), true),
                    };
                    for oid in named {
                        if oid == zero_oid {
                            continue;
                        }
                        // Skip oids the ODB no longer has (pruned by a
                        // prior gc) without erroring. A failed check is not
                        // "absent": it aborts, or the root's objects would go.
                        if !self.odb.exists(&oid).await.map_err(|e| {
                            anyhow::anyhow!(
                                "cannot check reflog root {oid}: {e}; aborting gc without deleting anything"
                            )
                        })? {
                            continue;
                        }
                        if !reachable.contains(&oid) {
                            reflog_roots += 1;
                        }
                        // An id found in free text (a message can name a file's
                        // id) is kept, and walked only if it is a version:
                        // anything else is no damage and must not stop gc.
                        if scanned && !self.reads_as_version(&oid).await? {
                            reachable.insert(oid);
                            continue;
                        }
                        self.traverse_commit_chain(&oid, &mut reachable).await?;
                    }
                }
            }
            if reflog_roots > 0 {
                debug!(
                    "Protected {} reflog-referenced commits from gc",
                    reflog_roots
                );
            }
        }

        // Stashes (WT-6). Stash entries live only in `.takewhale/STASH_LIST`
        // and are never refs, so nothing rooted them — `gc` after a
        // `stash push` deleted the stashed tree and blobs, and the later
        // `stash pop` failed with "object not found".
        let stash_roots = self.stash_roots(repo_root)?;
        for oid in &stash_roots {
            self.traverse_commit_chain(oid, &mut reachable).await?;
        }
        if !stash_roots.is_empty() {
            debug!(
                "Protected {} stash entry/entries from gc",
                stash_roots.len()
            );
        }

        // In-progress operation state. auto-gc fires after `add` and `commit`
        // (add.rs / commit.rs), and a rebase commits on every applied step —
        // so a gc could land mid-rebase and collect `commits_remaining`, i.e.
        // the user's own not-yet-replayed commits, which no ref points at
        // once the branch has moved. Same exposure for cherry-pick, revert,
        // merge and bisect state.
        let op_roots = self.in_progress_roots(repo_root)?;
        for oid in &op_roots {
            self.traverse_commit_chain(oid, &mut reachable).await?;
        }
        if !op_roots.is_empty() {
            debug!(
                "Protected {} in-progress operation commit(s) from gc",
                op_roots.len()
            );
        }

        // Protect currently-staged index entries from gc.
        // Without this, running gc between `add` and `commit` would delete
        // the staged objects, corrupting the next commit.
        let index = Index::load(repo_root).map_err(|e| damaged(".takewhale/index", e))?;
        for entry in index.entries() {
            reachable.insert(entry.oid);
        }
        if !index.is_empty() {
            debug!("Protected {} staged index entries from gc", index.len());
        }

        info!(
            "Reachability analysis complete: {} objects reachable",
            reachable.len()
        );
        Ok(reachable)
    }

    /// Commit OIDs referenced by stash entries (`.takewhale/STASH_LIST`).
    fn stash_roots(&self, repo_root: &Path) -> Result<Vec<Oid>> {
        let shown = ".takewhale/STASH_LIST";
        let Some(text) = read_state(&repo_root.join(shown), shown)? else {
            return Ok(Vec::new());
        };
        serde_json::from_str::<Vec<serde_json::Value>>(&text)
            .ok()
            .and_then(|entries| {
                entries
                    .iter()
                    .map(|e| Oid::from_hex(e.get("commit_oid")?.as_str()?).ok())
                    .collect()
            })
            .ok_or_else(|| damaged(shown, "it is not a complete stash list"))
    }

    /// Commit OIDs held by in-progress operation state files: rebase,
    /// cherry-pick, revert, bisect and merge (`MERGE_HEAD`/`ORIG_HEAD`). A user
    /// can still `--continue` or `--abort` back to them, but no ref points at
    /// them while the operation is mid-flight.
    fn in_progress_roots(&self, repo_root: &Path) -> Result<Vec<Oid>> {
        let mut oids = Vec::new();

        // Every id found is a root, so a new field stays protected; the check
        // only tells a whole file from a damaged one.
        let json = |t: &str| serde_json::from_str::<serde_json::Value>(t).is_ok();
        let is_oid = |l: &str| Oid::from_hex(l.trim()).is_ok();
        let revert = |t: &str| {
            let lines: Vec<&str> = t.lines().collect();
            lines.len() >= 3 && is_oid(lines[0]) && lines[2..].iter().all(|l| is_oid(l))
        };
        let rebase = |t: &str| serde_json::from_str::<RebaseState>(t).is_ok();
        let states: [StateCheck<'_>; 6] = [
            (".takewhale/rebase-apply/state.json", &rebase),
            (".takewhale/CHERRY_PICK_STATE", &json),
            (".takewhale/BISECT_STATE", &json),
            (".takewhale/REVERT_STATE", &revert),
            (".takewhale/MERGE_HEAD", &is_oid),
            (".takewhale/ORIG_HEAD", &is_oid),
        ];
        for (shown, whole) in states {
            let Some(text) = read_state(&repo_root.join(shown), shown)? else {
                continue;
            };
            if !whole(&text) {
                return Err(damaged(shown, "it is incomplete or not in its format"));
            }
            oids.extend(scan_state_oids(&text));
        }
        oids.sort_by_key(|o| o.to_hex());
        oids.dedup();
        Ok(oids)
    }

    /// Read an object the reachability walk must descend into.
    ///
    /// `None` only when the object is genuinely absent (a stale root, or a
    /// lazily-fetched clone that never had it); the walk skips it as before.
    /// An object that is present but cannot be read right now (a transient
    /// backend error) is an error: skipping it would leave everything below
    /// it looking unreachable, and gc would delete it.
    async fn read_for_walk(&self, oid: &Oid) -> Result<Option<Vec<u8>>> {
        let read_err = match self.odb.read(oid).await {
            Ok(data) => return Ok(Some(data)),
            Err(e) => e,
        };
        match self.odb.exists(oid).await {
            Ok(false) => {
                debug!("Object {} not found; nothing below it to protect", oid);
                Ok(None)
            }
            Ok(true) => Err(anyhow::anyhow!(
                "cannot read reachable object {oid}: {read_err}; aborting gc without deleting anything"
            )),
            Err(e) => Err(anyhow::anyhow!(
                "cannot read reachable object {oid}: {read_err} (existence check also failed: {e}); aborting gc without deleting anything"
            )),
        }
    }

    /// A version or tree the walk did not find.
    fn absent(&self, oid: &Oid) -> Result<()> {
        match &*self.may_be_absent.lock().unwrap() {
            Some(lazy) if !lazy.contains(oid) => Err(anyhow::anyhow!(
                "object {oid}, which a branch or tag needs, is missing; aborting gc without deleting anything. \
                 Run `takewhale fsck --full`, then restore it from a remote or a copy."
            )),
            _ => Ok(()),
        }
    }

    /// Whether `oid` reads as a version. A large object is a file, never a
    /// version, and is not loaded. A failed read is an error: a version named
    /// only here must not lose its files.
    async fn reads_as_version(&self, oid: &Oid) -> Result<bool> {
        Ok(self.odb.read_unless_large(oid).await?.is_some_and(|data| {
            takewhale_versioning::format::deserialize_exact::<Commit>(&data).is_ok()
        }))
    }

    /// Traverse commit → tree → blob chains
    fn traverse_commit_chain<'a>(
        &'a self,
        start_oid: &'a Oid,
        reachable: &'a mut HashSet<Oid>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + 'a>> {
        Box::pin(async move {
            // Avoid re-traversing
            if reachable.contains(start_oid) {
                return Ok(());
            }

            reachable.insert(*start_oid);

            // Try to read commit (will check both loose objects and pack files)
            let Some(data) = self.read_for_walk(start_oid).await? else {
                return self.absent(start_oid);
            };

            let commit = takewhale_versioning::format::deserialize_exact::<Commit>(&data)
                .map_err(|e| unparsed(start_oid, "a version", e))?;

            // Traverse tree to mark tree + all blobs as reachable
            self.traverse_tree(&commit.tree, reachable).await?;

            // Traverse parent commits
            for parent in &commit.parents {
                self.traverse_commit_chain(parent, reachable).await?;
            }

            Ok(())
        })
    }

    /// Traverse tree to mark all blobs and subtrees as reachable
    fn traverse_tree<'a>(
        &'a self,
        tree_oid: &'a Oid,
        reachable: &'a mut HashSet<Oid>,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + 'a>> {
        Box::pin(async move {
            // Avoid re-traversing
            if reachable.contains(tree_oid) {
                return Ok(());
            }

            // Mark this tree as reachable
            reachable.insert(*tree_oid);

            // Read tree object (will check both loose objects and pack files)
            let Some(data) = self.read_for_walk(tree_oid).await? else {
                return self.absent(tree_oid);
            };

            let tree = takewhale_versioning::format::deserialize_exact::<Tree>(&data)
                .map_err(|e| unparsed(tree_oid, "a file list", e))?;

            // Mark all entries as reachable and traverse subtrees
            for entry in tree.entries.values() {
                if entry.mode == FileMode::Directory {
                    // Recursively traverse subtrees
                    self.traverse_tree(&entry.oid, reachable).await?;
                } else {
                    // Mark blob as reachable
                    reachable.insert(entry.oid);
                }
            }

            Ok(())
        })
    }

    /// Every loose object (oid, storage key). No sizes: `head()` is a stat
    /// per object, and only objects gc may delete need one (BUG-040).
    async fn list_object_keys(&self) -> Result<Vec<(Oid, String)>> {
        debug!("Enumerating all objects in storage");
        let mut objects = Vec::new();

        // LocalBackend returns hex OIDs directly (no "objects/" prefix)
        for key in self.keys("").await? {
            let hex = key.replace('/', "");
            if hex.len() == 64
                && let Ok(oid) = Oid::from_hex(&hex)
            {
                // Key carried so the grace-period check below can ask the
                // backend for this object's age; it cannot be rederived
                // from the oid without duplicating backend layout rules.
                objects.push((oid, key));
            }
        }

        debug!("Found {} objects in storage", objects.len());
        Ok(objects)
    }

    /// Identify unreferenced objects.
    ///
    /// Objects the grace period keeps become extra roots: everything they
    /// name is added to `reachable`, so a writer that dedups against an old
    /// unreachable object (a fresh tree naming an old blob, a fresh commit
    /// naming an old tree) does not lose it. The later manifest, chunk and
    /// delta passes read the same `reachable`, so a chunked blob named by a
    /// young tree keeps its manifest and chunks too.
    async fn find_unreachable_objects(
        &self,
        reachable: &mut HashSet<Oid>,
    ) -> Result<Vec<(Oid, u64)>> {
        let mut candidates: Vec<(Oid, u64, String)> = Vec::new();
        for (oid, key) in self.list_object_keys().await? {
            if !reachable.contains(&oid) {
                let size = self.size_of(&key).await;
                candidates.push((oid, size, key));
            }
        }

        let old: Vec<(Oid, u64, String)> = self
            .past_grace(candidates.clone(), |(_, _, key)| key, "object")
            .await;
        let mut kept: Vec<Oid> = Vec::new();
        if old.len() < candidates.len() {
            let old_oids: HashSet<Oid> = old.iter().map(|(oid, _, _)| *oid).collect();
            for (oid, size, _) in &candidates {
                if !old_oids.contains(oid) {
                    kept.push(*oid);
                    self.walk_grace_kept(oid, *size, reachable).await?;
                }
            }
        }
        self.add_blob_delta_bases(reachable, &kept).await?;

        let unreachable: Vec<(Oid, u64)> = old
            .into_iter()
            .filter(|(oid, _, _)| !reachable.contains(oid))
            .map(|(oid, size, _)| (oid, size))
            .collect();

        info!("Found {} unreachable objects", unreachable.len());
        Ok(unreachable)
    }

    /// Add the base of every live blob-level delta to `reachable`, following
    /// each chain to its end (#41). A blob stored as `deltas/<oid>` is
    /// unreadable without its base, and the base is named only by
    /// `deltas/<oid>.meta` (`base:<oid>[:depth:<n>]`), so once the version
    /// that introduced it is unreachable no ref keeps it alive. Same rule as
    /// `reachable_chunk_ids`: any unreadable `.meta` aborts gc rather than
    /// risk deleting a base it could not account for.
    ///
    /// Chains start at every reachable delta, at `kept` (loose objects the
    /// grace period keeps), and at unreachable deltas the grace period keeps:
    /// a concurrent `add` writes its delta before any ref names it, and the
    /// delta is useless without its base. `kept` themselves are not added to
    /// `reachable`, which also drives bitmap pruning; recent deltas are, so
    /// the blob-delta pass does not age-check them a second time.
    async fn add_blob_delta_bases(&self, reachable: &mut HashSet<Oid>, kept: &[Oid]) -> Result<()> {
        // One listing tells which objects are deltas; only those have a
        // `.meta` to follow. Keyed on `.meta` so a delta whose sidecar is not
        // written yet is skipped, not misread.
        let delta_ids: HashSet<Oid> = self
            .keys("deltas/")
            .await?
            .iter()
            .filter_map(|k| k.strip_prefix("deltas/")?.strip_suffix(".meta"))
            .filter_map(|hex| Oid::from_hex(hex).ok())
            .collect();
        if delta_ids.is_empty() {
            return Ok(());
        }
        let unreachable_deltas: Vec<(Oid, String)> = delta_ids
            .iter()
            .filter(|oid| !reachable.contains(*oid))
            .map(|oid| (*oid, format!("deltas/{}", oid.to_hex())))
            .collect();
        let old_deltas: HashSet<Oid> = self
            .past_grace(unreachable_deltas.clone(), |(_, key)| key, "blob delta")
            .await
            .into_iter()
            .map(|(oid, _)| oid)
            .collect();
        for (oid, _) in &unreachable_deltas {
            if !old_deltas.contains(oid) {
                reachable.insert(*oid);
            }
        }
        // `reachable.insert` doubles as the cycle guard.
        let mut stack: Vec<Oid> = reachable.intersection(&delta_ids).copied().collect();
        stack.extend(kept.iter().filter(|oid| delta_ids.contains(oid)));
        while let Some(oid) = stack.pop() {
            let meta = self
                .storage
                .get(&format!("deltas/{}.meta", oid.to_hex()))
                .await
                .map_err(|e| {
                    anyhow::anyhow!(
                        "cannot read delta metadata of live object {oid}: {e}; aborting gc without deleting anything"
                    )
                })?;
            let base = std::str::from_utf8(&meta)
                .ok()
                .and_then(|s| s.trim().strip_prefix("base:"))
                .map(|rest| rest.split(":depth:").next().unwrap_or(rest).trim())
                .and_then(|hex| Oid::from_hex(hex).ok())
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "unparseable delta metadata for live object {oid}; aborting gc without deleting anything"
                    )
                })?;
            if reachable.insert(base) && delta_ids.contains(&base) {
                stack.push(base);
            }
        }
        Ok(())
    }

    /// Add everything a grace-kept object names to `reachable` (#37).
    ///
    /// The store does not record an object's type, and postcard ignores
    /// trailing bytes, so one successful parse proves nothing: try every
    /// shape and keep the union. A blob that happens to parse only adds
    /// unknown oids, which keeps more, never less.
    async fn walk_grace_kept(
        &self,
        oid: &Oid,
        size: u64,
        reachable: &mut HashSet<Oid>,
    ) -> Result<()> {
        // ponytail: commits, trees and tags are small, but loose blobs can be
        // hundreds of MB, and reading one just to learn it is a blob is
        // waste. Objects above this stored size are treated as leaves. A tree
        // that big would hold millions of entries; raise the cap if one exists.
        const MAX_WALK_BYTES: u64 = 64 * 1024 * 1024;
        if size > MAX_WALK_BYTES {
            return Ok(());
        }
        let Some(data) = self.read_for_walk(oid).await? else {
            return Ok(());
        };
        if let Ok(commit) = takewhale_versioning::format::deserialize_exact::<Commit>(&data) {
            self.traverse_tree(&commit.tree, reachable).await?;
            for parent in &commit.parents {
                self.traverse_commit_chain(parent, reachable).await?;
            }
        }
        if let Ok(tree) = takewhale_versioning::format::deserialize_exact::<Tree>(&data) {
            for entry in tree.entries.values() {
                if entry.mode == FileMode::Directory {
                    self.traverse_tree(&entry.oid, reachable).await?;
                } else {
                    reachable.insert(entry.oid);
                }
            }
        }
        if let Ok(tag) = Tag::deserialize(&data) {
            reachable.insert(tag.target);
            match tag.target_type {
                ObjectType::Commit => self.traverse_commit_chain(&tag.target, reachable).await?,
                ObjectType::Tree => self.traverse_tree(&tag.target, reachable).await?,
                ObjectType::Blob | ObjectType::Tag => {}
            }
        }
        Ok(())
    }

    /// VC-2: prune grace period. Keeps only the candidates whose age is
    /// proven to be at least `gc_grace_period()`; everything else is spared.
    ///
    /// Rooting is inherently racy against a concurrent writer. A push or an
    /// `add` writes chunks, deltas and manifests before the ref that reaches
    /// them, so in that window they are orphans and look collectible. The
    /// victim cannot recover: push dedups unconditionally and never
    /// re-verifies, so the loss only surfaces later as a terminal 404 on
    /// clone. Every delete list goes through here, not only loose objects.
    ///
    /// Unknown age (`modified_at` returns `None` or fails) is NOT old: the
    /// object is kept and counted in a warning. A future mtime (clock skew) is
    /// kept too. `TAKEWHALE_GC_GRACE_SECS=0` skips the check entirely.
    ///
    /// Age is queried only for candidates, never for the whole corpus: this
    /// scan runs on every add and commit via auto-gc, and statting everything
    /// is what pegged the CPU before (see `list_all_objects`).
    async fn past_grace<T>(
        &self,
        candidates: Vec<T>,
        key: impl Fn(&T) -> &str,
        what: &str,
    ) -> Vec<T> {
        let grace = gc_grace_period();
        if grace.is_zero() {
            return candidates;
        }
        let now = std::time::SystemTime::now();
        let mut protected = 0usize;
        let mut unknown_age = 0usize;
        let mut old = Vec::with_capacity(candidates.len());

        for c in candidates {
            match self.storage.modified_at(key(&c)).await {
                Ok(Some(mtime)) => match now.duration_since(mtime) {
                    Ok(age) if age >= grace => old.push(c),
                    Ok(age) => {
                        protected += 1;
                        debug!(
                            "gc: protecting {} (age {}s < grace {}s)",
                            key(&c),
                            age.as_secs(),
                            grace.as_secs()
                        );
                    }
                    Err(_) => {
                        protected += 1;
                        debug!("gc: protecting {} (mtime in the future)", key(&c));
                    }
                },
                Ok(None) => unknown_age += 1,
                Err(e) => {
                    unknown_age += 1;
                    debug!("gc: mtime lookup failed for {}: {}", key(&c), e);
                }
            }
        }

        if protected > 0 {
            info!(
                "Protected {} recently-written {}(s) from collection (grace {}s)",
                protected,
                what,
                grace.as_secs()
            );
        }
        if unknown_age > 0 {
            warn!(
                "Kept {} unreachable {}(s) whose age could not be read: the {}s prune \
                 grace period cannot prove them old. Set TAKEWHALE_GC_GRACE_SECS=0 to \
                 collect them anyway (unsafe with concurrent writers).",
                unknown_age,
                what,
                grace.as_secs()
            );
        }
        old
    }

    /// Every commit or tag a ref names right now.
    async fn ref_tips(&self) -> Result<HashSet<Oid>> {
        let mut tips: HashSet<Oid> = self.ref_root("HEAD").await?.into_iter().collect();
        for namespace in ["heads", "tags", "remotes"] {
            tips.extend(self.ref_roots(namespace).await?);
        }
        Ok(tips)
    }

    /// The scan can be out of date by the time of the delete: the answer to the
    /// prompt takes minutes, and a branch or tag on an old version renews no
    /// ages. If asked, or if a ref names something it did not before, keep on
    /// the lists only what is unreachable both times.
    async fn drop_reachable_since_scan(
        &self,
        repo_root: &Path,
        seen_tips: &HashSet<Oid>,
        asked: bool,
        reachable: &mut HashSet<Oid>,
        unreachable: &mut Vec<(Oid, u64)>,
        blob_deltas: &mut Vec<(String, String, u64)>,
    ) -> Result<()> {
        if !asked && self.ref_tips().await?.is_subset(seen_tips) {
            return Ok(());
        }
        *reachable = self.build_reachability_set(repo_root).await?;
        let again: HashSet<Oid> = self
            .find_unreachable_objects(reachable)
            .await?
            .into_iter()
            .map(|(oid, _)| oid)
            .collect();
        unreachable.retain(|(oid, _)| again.contains(oid));
        let again: HashSet<String> = self
            .find_orphan_blob_deltas(reachable)
            .await?
            .into_iter()
            .map(|(key, _, _)| key)
            .collect();
        blob_deltas.retain(|(key, _, _)| again.contains(key));
        Ok(())
    }

    /// The age again, right before a delete: the scan can be minutes old, and
    /// a write that reused the object since then has renewed its age.
    async fn still_old(&self, key: &str) -> bool {
        !self.past_grace(vec![key], |k| k, "object").await.is_empty()
    }

    /// Delete unreachable objects with safety checks
    async fn delete_objects(
        &self,
        objects: &[(Oid, u64)],
        dry_run: bool,
        verbose: bool,
    ) -> Result<GcStats> {
        let mut stats = GcStats::default();

        if objects.is_empty() {
            return Ok(stats);
        }

        let progress = if !dry_run && !verbose {
            let tracker = ProgressTracker::new(false);
            Some(tracker.object_bar("Deleting objects", objects.len() as u64))
        } else {
            None
        };

        for (oid, size) in objects {
            // Use hex OID directly - LocalBackend adds "objects/" and sharding
            let key = oid.to_hex();

            if dry_run {
                if verbose {
                    println!("[DRY RUN] Would delete: {} ({} bytes)", oid, size);
                }
                stats.objects_deleted += 1;
                stats.bytes_reclaimed += size;
            } else if self.still_old(&key).await {
                match self.storage.delete(&key).await {
                    Ok(_) => {
                        if verbose {
                            println!("Deleted: {} ({} bytes)", oid, size);
                        }
                        stats.objects_deleted += 1;
                        stats.bytes_reclaimed += size;
                    }
                    Err(e) => {
                        let err_msg = format!("Failed to delete {}: {}", oid, e);
                        warn!("{}", err_msg);
                        stats.errors.push(err_msg);
                    }
                }
            }

            if let Some(ref pb) = progress {
                pb.inc(1);
            }
        }

        if let Some(pb) = progress {
            pb.finish_with_message("Deletion complete");
        }

        Ok(stats)
    }

    /// List all manifest keys in storage
    ///
    /// Manifests are stored as `manifests/{blob_oid_hex}` keys.
    /// Returns (blob_oid, storage_key) pairs.
    async fn list_all_manifests(&self) -> Result<Vec<(Oid, String)>> {
        let all_keys = self.keys("").await?;
        let mut manifests = Vec::new();

        for key in all_keys {
            if let Some(hex) = key.strip_prefix("manifests/")
                && hex.len() == 64
                && let Ok(oid) = Oid::from_hex(hex)
            {
                manifests.push((oid, key));
            }
        }

        debug!("Found {} manifests in storage", manifests.len());
        Ok(manifests)
    }

    /// List all chunk keys in storage
    ///
    /// Chunks are stored as `chunks/{chunk_hash_hex}` keys.
    /// Returns (storage_key, size) pairs.
    async fn list_all_chunks(&self) -> Result<Vec<String>> {
        let chunks = self.keys("chunks/").await?;

        debug!("Found {} chunks in storage", chunks.len());
        Ok(chunks)
    }

    /// Chunk IDs that reachable data needs: every chunk named by a reachable
    /// manifest, plus every base along each one's chunk-delta `.meta` chain.
    /// A base is named only by its delta's `.meta`, so once the version that
    /// introduced it is unreachable no manifest keeps it alive. Any read
    /// failure aborts: a chunk we could not account for would be deleted.
    async fn reachable_chunk_ids(&self, manifest_oids: &[Oid]) -> Result<HashSet<Oid>> {
        let mut ids: HashSet<Oid> = HashSet::new();
        for oid in manifest_oids {
            // Through the ODB, never `storage.get`: on a keyed repo the manifest
            // is sealed, and a raw read would fail to parse — leaving every
            // chunk it references looking unreachable, i.e. deletable.
            // Never skip an unreadable or vanished manifest: its chunks would
            // look unreachable and be deleted.
            match self.odb.get_chunk_manifest(oid).await {
                Ok(Some(manifest)) => ids.extend(manifest.chunks.iter().map(|c| c.id)),
                Ok(None) => {
                    return Err(anyhow::anyhow!(
                        "reachable chunk manifest {oid} vanished between listing and read; aborting gc without deleting anything"
                    ));
                }
                Err(e) => {
                    return Err(anyhow::anyhow!(
                        "cannot read reachable chunk manifest {oid}: {e}; aborting gc without deleting anything"
                    ));
                }
            }
        }

        // One listing tells which chunks are stored as deltas; only those
        // have a `.meta` to follow. `ids.insert` doubles as the cycle guard.
        let delta_ids: HashSet<String> = self
            .keys("chunk-deltas/")
            .await?
            .iter()
            .filter_map(|k| k.strip_prefix("chunk-deltas/")?.strip_suffix(".meta"))
            .map(str::to_owned)
            .collect();
        let mut stack: Vec<Oid> = ids.iter().copied().collect();
        while let Some(id) = stack.pop() {
            let hex = id.to_hex();
            if !delta_ids.contains(&hex) {
                continue;
            }
            let base = self
                .storage
                .get(&format!("chunk-deltas/{hex}.meta"))
                .await
                .ok()
                .and_then(|b| {
                    let s = String::from_utf8(b).ok()?;
                    Oid::from_hex(s.trim().strip_prefix("base:")?.trim()).ok()
                })
                .ok_or_else(|| {
                    anyhow::anyhow!(
                        "cannot read base of reachable chunk-delta {hex}; aborting gc without deleting anything"
                    )
                })?;
            if ids.insert(base) {
                stack.push(base);
            }
        }
        Ok(ids)
    }

    /// Find orphaned manifests and chunks using the reachability set.
    ///
    /// Algorithm:
    /// 1. List all manifests → those whose blob OID is NOT reachable are orphan
    /// 2. Orphans younger than the grace period are kept, and stay LIVE
    /// 3. Read all live manifests → collect referenced chunk IDs (+ delta bases)
    /// 4. List all chunks → any chunk NOT live and past grace is orphan
    ///
    /// Step 2 matters for dedup: a push writing a new manifest can reuse an
    /// old orphan chunk instead of uploading it. Only the new manifest is
    /// young, so the chunk is protected only by being live through it.
    ///
    /// Returns (orphan_manifest_keys, orphan_chunk_keys_with_sizes,
    /// live_chunk_ids); the live set feeds `find_orphan_chunk_deltas`.
    async fn find_orphan_chunks_and_manifests(
        &self,
        reachable: &HashSet<Oid>,
    ) -> Result<(Vec<String>, Vec<(String, u64)>, HashSet<Oid>)> {
        // Step 1: Classify manifests as reachable or orphan
        let all_manifests = self.list_all_manifests().await?;
        let mut orphan_manifests = Vec::new();
        let mut live_manifest_oids = Vec::new();

        for (oid, key) in all_manifests {
            if reachable.contains(&oid) {
                live_manifest_oids.push(oid);
            } else {
                orphan_manifests.push((oid, key));
            }
        }

        debug!(
            "Manifests: {} reachable, {} orphaned",
            live_manifest_oids.len(),
            orphan_manifests.len()
        );

        // Step 2: grace. Kept orphans are live for chunk accounting.
        let orphan_count = orphan_manifests.len();
        let old_orphans = self
            .past_grace(orphan_manifests.clone(), |(_, key)| key, "manifest")
            .await;
        if old_orphans.len() < orphan_count {
            let old: HashSet<Oid> = old_orphans.iter().map(|(oid, _)| *oid).collect();
            live_manifest_oids.extend(
                orphan_manifests
                    .iter()
                    .map(|(oid, _)| *oid)
                    .filter(|oid| !old.contains(oid)),
            );
        }
        let orphan_manifest_keys: Vec<String> =
            old_orphans.into_iter().map(|(_, key)| key).collect();

        // Step 3: Collect chunk IDs live data needs (manifest chunks plus
        // their chunk-delta bases).
        let live_chunk_ids = self.reachable_chunk_ids(&live_manifest_oids).await?;
        let live_chunk_keys: HashSet<String> = live_chunk_ids
            .iter()
            .map(|id| format!("chunks/{}", id.to_hex()))
            .collect();

        debug!("Found {} live chunk references", live_chunk_keys.len());

        // Step 4: Find orphan chunks
        let mut orphan_chunks: Vec<(String, u64)> = Vec::new();
        for key in self.list_all_chunks().await? {
            if !live_chunk_keys.contains(&key) {
                let size = self.size_of(&key).await;
                orphan_chunks.push((key, size));
            }
        }
        let orphan_chunks = self
            .past_grace(orphan_chunks, |(key, _)| key, "chunk")
            .await;

        debug!("Found {} orphan chunks", orphan_chunks.len());

        Ok((orphan_manifest_keys, orphan_chunks, live_chunk_ids))
    }

    /// List all blob-level delta keys in storage
    ///
    /// Blob deltas are stored as `deltas/{oid_hex}` with metadata at `deltas/{oid_hex}.meta`.
    /// Returns (oid, delta_key, meta_key, total_size) tuples.
    async fn list_all_blob_deltas(&self) -> Result<Vec<(Oid, String, String)>> {
        let all_keys = self.keys("deltas/").await?;
        let mut deltas = Vec::new();

        for key in &all_keys {
            // Match `deltas/{64-char hex}` but not `.meta` files
            if let Some(hex) = key.strip_prefix("deltas/")
                && hex.len() == 64
                && !hex.contains('.')
                && let Ok(oid) = Oid::from_hex(hex)
            {
                let meta_key = format!("deltas/{}.meta", hex);
                deltas.push((oid, key.clone(), meta_key));
            }
        }

        debug!("Found {} blob-level deltas in storage", deltas.len());
        Ok(deltas)
    }

    /// List all chunk-level delta keys in storage
    ///
    /// Chunk deltas are stored as `chunk-deltas/{chunk_hex}` with metadata at
    /// `chunk-deltas/{chunk_hex}.meta`.
    /// Returns (delta_key, meta_key, meta_exists) tuples.
    async fn list_all_chunk_delta_keys(&self) -> Result<Vec<(String, String, bool)>> {
        let all_keys = self.keys("chunk-deltas/").await?;
        let key_set: HashSet<&str> = all_keys.iter().map(String::as_str).collect();
        let mut chunk_deltas = Vec::new();

        for key in &all_keys {
            if let Some(hex) = key.strip_prefix("chunk-deltas/")
                && hex.len() == 64
                && !hex.contains('.')
            {
                let meta_key = format!("chunk-deltas/{}.meta", hex);
                let has_meta = key_set.contains(meta_key.as_str());
                chunk_deltas.push((key.clone(), meta_key, has_meta));
            }
        }

        debug!("Found {} chunk-level deltas in storage", chunk_deltas.len());
        Ok(chunk_deltas)
    }

    /// Find orphaned blob-level deltas.
    ///
    /// A blob delta is orphaned if its OID is not in the reachability set.
    async fn find_orphan_blob_deltas(
        &self,
        reachable: &HashSet<Oid>,
    ) -> Result<Vec<(String, String, u64)>> {
        let mut orphans: Vec<(String, String, u64)> = Vec::new();
        for (oid, delta_key, meta_key) in self.list_all_blob_deltas().await? {
            // A payload with no `.meta` can never be read, reachable or not.
            if !reachable.contains(&oid)
                || matches!(self.storage.exists(&meta_key).await, Ok(false))
            {
                let size = self.size_of(&delta_key).await + self.size_of(&meta_key).await;
                orphans.push((delta_key, meta_key, size));
            }
        }
        let orphans = self
            .past_grace(orphans, |(key, _, _)| key, "blob delta")
            .await;

        info!("Found {} orphan blob-level deltas", orphans.len());
        Ok(orphans)
    }

    /// Find orphaned chunk-level deltas.
    ///
    /// A chunk delta is orphaned if its chunk ID is not live: not referenced
    /// by a reachable or grace-protected manifest, nor a delta base of one.
    /// `live_chunk_ids` comes from `find_orphan_chunks_and_manifests`, so both
    /// passes judge chunks against the same set.
    ///
    /// A payload with no `.meta` is orphaned too, live or not: writers put
    /// the payload first and `.meta` last, and every reader routes through
    /// `.meta`, so a payload still without one past the grace period is the
    /// leftover of a killed write that nothing can ever read.
    async fn find_orphan_chunk_deltas(
        &self,
        live_chunk_ids: &HashSet<Oid>,
    ) -> Result<Vec<(String, String, u64)>> {
        let reachable_chunk_ids: HashSet<String> =
            live_chunk_ids.iter().map(|id| id.to_hex()).collect();

        // Find chunk-deltas whose chunk ID is NOT in reachable set
        let mut orphans: Vec<(String, String, u64)> = Vec::new();
        for (key, meta_key, has_meta) in self.list_all_chunk_delta_keys().await? {
            // Extract chunk ID hex from "chunk-deltas/{hex}"
            let orphan = !has_meta
                || match key.strip_prefix("chunk-deltas/") {
                    Some(hex) => !reachable_chunk_ids.contains(hex),
                    None => true, // Unknown format, treat as orphan
                };
            if orphan {
                let size = self.size_of(&key).await + self.size_of(&meta_key).await;
                orphans.push((key, meta_key, size));
            }
        }
        let orphans = self
            .past_grace(orphans, |(key, _, _)| key, "chunk delta")
            .await;

        info!("Found {} orphan chunk-level deltas", orphans.len());
        Ok(orphans)
    }

    /// Delete orphaned delta files (both blob-level and chunk-level)
    async fn delete_deltas(
        &self,
        orphan_deltas: &[(String, String, u64)],
        dry_run: bool,
        verbose: bool,
    ) -> Result<(u64, u64)> {
        let mut deleted = 0u64;
        let mut bytes_reclaimed = 0u64;

        for (delta_key, meta_key, size) in orphan_deltas {
            if dry_run {
                if verbose {
                    println!(
                        "[DRY RUN] Would delete delta: {} ({} bytes)",
                        delta_key, size
                    );
                }
                deleted += 1;
                bytes_reclaimed += size;
            } else if self.still_old(delta_key).await {
                // `.meta` first: alone it would pass for a stored difference,
                // while a payload alone is never read and the next gc takes it.
                if let Err(e) = self.storage.delete(meta_key).await
                    // Not every delta has one.
                    && !matches!(self.storage.exists(meta_key).await, Ok(false))
                {
                    warn!("Failed to delete delta meta {}: {}", meta_key, e);
                    continue;
                }
                if let Err(e) = self.storage.delete(delta_key).await {
                    warn!("Failed to delete delta {}: {}", delta_key, e);
                }
                if verbose {
                    println!("Deleted delta: {} ({} bytes)", delta_key, size);
                }
                deleted += 1;
                bytes_reclaimed += size;
            }
        }

        Ok((deleted, bytes_reclaimed))
    }

    /// Bitmap maintenance (M3, #2b): regenerate the reachability bitmap for
    /// every current branch tip, and prune bitmaps belonging to commits no
    /// longer in `reachable`.
    ///
    /// Bitmaps are derived data (see `takewhale_versioning::bitmap`) — a
    /// regeneration or prune failure here is never fatal to `gc`; callers
    /// log and continue. The `bitmaps/` namespace is never touched by the
    /// orphan sweeps above (they only match `chunks/`, `manifests/`,
    /// `deltas/`, `chunk-deltas/` prefixes), so this is the one place gc
    /// actively manages it.
    ///
    /// Returns (regenerated_count, pruned_count).
    async fn regenerate_and_prune_bitmaps(
        &self,
        reachable: &HashSet<Oid>,
    ) -> Result<(usize, usize)> {
        let mut regenerated = 0usize;

        let branches = self.branch_mgr.list().await?;
        for branch in &branches {
            match takewhale_versioning::ReachabilityBitmap::generate(&self.odb, branch.oid).await {
                Ok(bitmap) => match bitmap.serialize() {
                    Ok(bytes) => {
                        let key = takewhale_versioning::bitmap_key(&branch.oid);
                        match self.storage.put(&key, &bytes).await {
                            Err(e) => {
                                warn!(
                                    "Failed to persist bitmap for branch '{}': {}",
                                    branch.name, e
                                );
                            }
                            _ => {
                                regenerated += 1;
                            }
                        }
                    }
                    Err(e) => warn!(
                        "Failed to serialize bitmap for branch '{}': {}",
                        branch.name, e
                    ),
                },
                Err(e) => warn!(
                    "Failed to regenerate bitmap for branch '{}': {}",
                    branch.name, e
                ),
            }
        }

        let mut pruned = 0usize;
        let all_bitmap_keys = self.storage.list_objects("bitmaps").await?;
        for key in all_bitmap_keys {
            let Some(hex) = key
                .strip_prefix("bitmaps/")
                .and_then(|s| s.strip_suffix(".bitmap"))
            else {
                continue;
            };
            let Ok(oid) = Oid::from_hex(hex) else {
                continue;
            };
            if !reachable.contains(&oid) {
                match self.storage.delete(&key).await {
                    Err(e) => {
                        warn!("Failed to prune orphaned bitmap {}: {}", key, e);
                    }
                    _ => {
                        pruned += 1;
                    }
                }
            }
        }

        Ok((regenerated, pruned))
    }

    /// Delete orphan manifests, then orphan chunks, under the exclusive
    /// `chunks.lock`. The scan's orphan list is a snapshot: a writer may have
    /// since written a manifest that reuses one of those chunks (it checked
    /// the chunk existed, skipped the upload, and wrote the manifest later).
    /// With the lock held no writer is mid-flight, so the manifests are
    /// listed again and every chunk any of them names is dropped from the
    /// list. If writers hold the lock past `wait`, nothing is deleted (the
    /// next gc retries). Orphan manifests are checked against the roots again
    /// under the lock.
    async fn sweep_chunks(
        &self,
        repo_root: &Path,
        orphan_manifests: &[String],
        orphan_chunks: &[(String, u64)],
        wait: std::time::Duration,
        verbose: bool,
    ) -> Result<GcStats> {
        let Some(_guard) = crate::chunks_lock::exclusive(repo_root, wait).await? else {
            warn!(
                "chunks.lock is held by a writer; skipping the chunk and manifest delete (the next gc retries)"
            );
            return Ok(GcStats {
                chunk_sweep_skipped: true,
                ..Default::default()
            });
        };
        // The scan is a snapshot. A writer whose `write_chunked` found the
        // manifest already there wrote nothing and only staged its oid; look
        // at the roots again with no writer mid-flight.
        let orphan_manifests: Vec<String> = if orphan_manifests.is_empty() {
            Vec::new()
        } else {
            let reachable = self.build_reachability_set(repo_root).await?;
            orphan_manifests
                .iter()
                .filter(|key| {
                    !key.strip_prefix("manifests/")
                        .and_then(|h| Oid::from_hex(h).ok())
                        .is_some_and(|oid| reachable.contains(&oid))
                })
                .cloned()
                .collect()
        };
        // Their age again: a writer that reused one since the scan renewed it.
        let orphan_manifests = self
            .past_grace(orphan_manifests, |key| key, "manifest")
            .await;
        let orphan_manifests = &orphan_manifests[..];
        let doomed: HashSet<&String> = orphan_manifests.iter().collect();
        let still_named: Vec<Oid> = self
            .list_all_manifests()
            .await?
            .into_iter()
            .filter(|(_, key)| !doomed.contains(key))
            .map(|(oid, _)| oid)
            .collect();
        let live: HashSet<String> = if orphan_chunks.is_empty() {
            HashSet::new()
        } else {
            self.reachable_chunk_ids(&still_named)
                .await?
                .iter()
                .map(|id| format!("chunks/{}", id.to_hex()))
                .collect()
        };
        let doomed_chunks: Vec<(String, u64)> = orphan_chunks
            .iter()
            .filter(|(key, _)| !live.contains(key))
            .cloned()
            .collect();
        self.delete_chunks_and_manifests(orphan_manifests, &doomed_chunks, false, verbose)
            .await
    }

    /// Loose chunks that no manifest names (chunk-delta bases included).
    async fn dead_chunk_ids(&self) -> Result<HashSet<Oid>> {
        let manifests: Vec<Oid> = self
            .list_all_manifests()
            .await?
            .into_iter()
            .map(|(oid, _)| oid)
            .collect();
        let live = self.reachable_chunk_ids(&manifests).await?;
        Ok(self
            .list_all_chunks()
            .await?
            .iter()
            .filter_map(|key| {
                key.strip_prefix("chunks/")
                    .and_then(|h| Oid::from_hex(h).ok())
            })
            .filter(|id| !live.contains(id))
            .collect())
    }

    /// Delete orphan chunk deltas under the exclusive `chunks.lock`, after
    /// listing the manifests again: a writer may have deduped to a chunk whose
    /// delta (`chunk_exists` counts a delta `.meta`) the scan called orphan.
    /// A live chunk's payload is deleted only if its `.meta` is still absent
    /// when checked again under the lock. `None` when writers held the lock past `wait` (nothing deleted);
    /// otherwise `(deleted, bytes)`.
    async fn sweep_chunk_deltas(
        &self,
        repo_root: &Path,
        orphans: &[(String, String, u64)],
        wait: std::time::Duration,
        verbose: bool,
    ) -> Result<Option<(u64, u64)>> {
        let Some(_guard) = crate::chunks_lock::exclusive(repo_root, wait).await? else {
            warn!("chunks.lock is held by a writer; skipping the chunk delta delete");
            return Ok(None);
        };
        let manifests: Vec<Oid> = self
            .list_all_manifests()
            .await?
            .into_iter()
            .map(|(oid, _)| oid)
            .collect();
        let live: HashSet<String> = self
            .reachable_chunk_ids(&manifests)
            .await?
            .iter()
            .map(|id| id.to_hex())
            .collect();
        // Keep a live-id payload unless its `.meta` is absent right now (a
        // killed writer's leftover); on a check error assume `.meta` exists.
        let mut doomed: Vec<(String, String, u64)> = Vec::new();
        for o @ (key, meta_key, _) in orphans {
            let dead = key
                .strip_prefix("chunk-deltas/")
                .is_none_or(|hex| !live.contains(hex))
                || !self.storage.exists(meta_key).await.unwrap_or(true);
            if dead {
                doomed.push(o.clone());
            }
        }
        Ok(Some(self.delete_deltas(&doomed, false, verbose).await?))
    }

    /// Delete orphaned manifests and chunks
    async fn delete_chunks_and_manifests(
        &self,
        orphan_manifests: &[String],
        orphan_chunks: &[(String, u64)],
        dry_run: bool,
        verbose: bool,
    ) -> Result<GcStats> {
        let mut stats = GcStats::default();
        let total_items = orphan_manifests.len() + orphan_chunks.len();

        if total_items == 0 {
            return Ok(stats);
        }

        let progress = if !dry_run && !verbose {
            let tracker = ProgressTracker::new(false);
            Some(tracker.object_bar("Cleaning chunks/manifests", total_items as u64))
        } else {
            None
        };

        // Delete orphan manifests
        for key in orphan_manifests {
            if dry_run {
                if verbose {
                    println!("[DRY RUN] Would delete manifest: {}", key);
                }
                stats.manifests_deleted += 1;
            } else {
                match self.storage.delete(key).await {
                    Ok(_) => {
                        if verbose {
                            println!("Deleted manifest: {}", key);
                        }
                        stats.manifests_deleted += 1;
                    }
                    Err(e) => {
                        let err_msg = format!("Failed to delete manifest {}: {}", key, e);
                        warn!("{}", err_msg);
                        stats.errors.push(err_msg);
                    }
                }
            }

            if let Some(ref pb) = progress {
                pb.inc(1);
            }
        }

        // Delete orphan chunks
        for (key, size) in orphan_chunks {
            if dry_run {
                if verbose {
                    println!("[DRY RUN] Would delete chunk: {} ({} bytes)", key, size);
                }
                stats.chunks_deleted += 1;
                stats.chunk_bytes_reclaimed += size;
            } else {
                match self.storage.delete(key).await {
                    Ok(_) => {
                        if verbose {
                            println!("Deleted chunk: {} ({} bytes)", key, size);
                        }
                        stats.chunks_deleted += 1;
                        stats.chunk_bytes_reclaimed += size;
                        stats.deleted_chunk_keys.push(key.clone());
                    }
                    Err(e) => {
                        let err_msg = format!("Failed to delete chunk {}: {}", key, e);
                        warn!("{}", err_msg);
                        stats.errors.push(err_msg);
                    }
                }
            }

            if let Some(ref pb) = progress {
                pb.inc(1);
            }
        }

        if let Some(pb) = progress {
            pb.finish_with_message("Chunk cleanup complete");
        }

        Ok(stats)
    }
}

impl GcCmd {
    pub async fn execute(&self) -> Result<()> {
        if crate::output::machine_mode() {
            let opts = GcOptions::from(self);
            let s = run_gc_stats(&opts).await?;
            crate::output::emit_ok(&GcReport {
                dry_run: opts.dry_run,
                objects_scanned: s.objects_scanned,
                reachable_objects: s.reachable_objects,
                unreachable_objects: s.unreachable_objects,
                objects_deleted: s.objects_deleted,
                bytes_reclaimed: s.bytes_reclaimed,
                manifests_deleted: s.manifests_deleted,
                chunks_deleted: s.chunks_deleted,
                chunk_bytes_reclaimed: s.chunk_bytes_reclaimed,
                deltas_deleted: s.blob_deltas_deleted + s.chunk_deltas_deleted,
                delta_bytes_reclaimed: s.blob_delta_bytes_reclaimed + s.chunk_delta_bytes_reclaimed,
                packed_objects: s.packed_objects,
                stored_as_differences: s.stored_as_differences,
                pack_bytes: s.pack_bytes,
                pack_bytes_saved: s.pack_bytes_saved,
                loose_objects_removed: s.loose_objects_removed,
                large_stored_as_differences: s.large_stored_as_differences,
                large_bytes_freed: s.large_bytes_freed,
                large_kept_remote: s.large_kept_remote,
                large_kept_depth: s.large_kept_depth,
                large_kept_gain: s.large_kept_gain,
                chunk_sweep_skipped: s.chunk_sweep_skipped,
                duration_secs: s.duration_secs,
                errors: s.errors.clone(),
            })?;
            if !s.errors.is_empty() {
                std::process::exit(1);
            }
            return Ok(());
        }
        run_gc(&GcOptions::from(self)).await
    }
}

/// `--machine` data for `gc`. Errors during the run: the report still prints
/// (`errors` non-empty) and the process exits 1. A gc that needs confirmation
/// (more than 100 unreachable objects) fails `needs_input` unless `--yes`.
#[derive(Debug, Clone, serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export, export_to = "../../../ui/src/api/generated/"))]
pub struct GcReport {
    /// `--dry-run`: the `*_deleted` / `*_reclaimed` figures are what would be.
    pub dry_run: bool,
    #[cfg_attr(test, ts(type = "number"))]
    pub objects_scanned: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub reachable_objects: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub unreachable_objects: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub objects_deleted: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub bytes_reclaimed: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub manifests_deleted: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub chunks_deleted: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub chunk_bytes_reclaimed: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub deltas_deleted: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub delta_bytes_reclaimed: u64,
    /// `--repack`: objects in the new pack (0 on a preview). This includes
    /// objects carried over from old packs that were rewritten, so it can be
    /// larger than the number of loose objects.
    #[cfg_attr(test, ts(type = "number"))]
    pub packed_objects: u64,
    /// `--repack`: of `packed_objects`, those stored as differences from a newer version.
    #[cfg_attr(test, ts(type = "number"))]
    pub stored_as_differences: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub pack_bytes: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub pack_bytes_saved: u64,
    #[cfg_attr(test, ts(type = "number"))]
    pub loose_objects_removed: u64,
    /// `--repack`: large files stored as differences from a newer version.
    #[cfg_attr(test, ts(type = "number"))]
    pub large_stored_as_differences: u64,
    /// Bytes freed from large files: only what the sweep really deleted.
    #[cfg_attr(test, ts(type = "number"))]
    pub large_bytes_freed: u64,
    /// Large files kept because a remote does not have them yet.
    #[cfg_attr(test, ts(type = "number"))]
    pub large_kept_remote: u64,
    /// Large files kept because the chain would be too long.
    #[cfg_attr(test, ts(type = "number"))]
    pub large_kept_depth: u64,
    /// Large files kept because the difference saves no space.
    #[cfg_attr(test, ts(type = "number"))]
    pub large_kept_gain: u64,
    /// Writers held the chunk lock: nothing was deleted from chunks.
    pub chunk_sweep_skipped: bool,
    pub duration_secs: f64,
    pub errors: Vec<String>,
}

/// Run garbage collection with the given options.
///
/// Public so other commands (auto-gc after commit/pull/clone) can invoke it
/// without going through the clap CLI parser.
pub async fn run_gc(opts: &GcOptions) -> Result<()> {
    let stats = run_gc_stats(opts).await?;
    if !stats.errors.is_empty() {
        anyhow::bail!("{} errors occurred during GC", stats.errors.len());
    }
    Ok(())
}

async fn run_gc_stats(opts: &GcOptions) -> Result<GcStats> {
    let start = Instant::now();

    // Determine repository root (canonicalize to match index paths)
    let found = crate::repo::find_repo_root()?;
    let repo_root = dunce::canonicalize(&found).unwrap_or(found);

    // One gc per repository (#134). Auto-gc never waits: the gc holding the lock does the work.
    let wait = if opts.auto {
        std::time::Duration::ZERO
    } else {
        crate::chunks_lock::GC_WAIT
    };
    let Some(_gc_lock) = crate::chunks_lock::gc(&repo_root, wait).await? else {
        if opts.auto {
            debug!("auto-gc: another gc is running; skipped");
            return Ok(GcStats::default());
        }
        return Err(crate::output::CodedError::new(
            "gc_running",
            "Another clean-up (gc) is running on this repository. Wait for it to finish, then try again.",
        )
        .into());
    };

    if opts.dry_run && !opts.quiet {
        println!(
            "{} Running in dry-run mode (no changes will be made)",
            style("ℹ").blue()
        );
    }

    // Load storage backend
    let storage_path = repo_root.join(".takewhale");
    let storage = create_storage_backend(&repo_root).await?;

    let gc = GarbageCollector::new(storage.clone(), &storage_path);
    let mut stats = GcStats::default();

    // Large files: old versions become differences from a newer one. Before
    // the scan, so the scan sees the manifests already gone; the sweep below
    // frees their chunks. Only on an explicit `--repack`, never in auto-gc.
    if !opts.dry_run {
        chunked::load_pending(&repo_root, &mut stats);
    }
    if opts.repack && !opts.dry_run && !opts.auto {
        // The step below rewrites manifests: a damaged ref or state file must
        // stop the run before it, not after.
        gc.build_reachability_set(&repo_root).await?;
        gc.chunked_differences_step(&repo_root, opts, &mut stats)
            .await;
    }

    // Step 1: Build reachability graph
    if opts.verbose && !opts.quiet {
        println!(
            "{} Building reachability graph from refs + index...",
            style("→").cyan()
        );
    }
    // Before the walk: a ref made during it counts as new.
    let tips = gc.ref_tips().await?;
    let mut reachable = gc.build_reachability_set(&repo_root).await?;
    // Steps 2-3: list all objects and identify everything unreachable
    if opts.verbose && !opts.quiet {
        println!("{} Scanning object database...", style("→").cyan());
        println!("{} Identifying unreachable objects...", style("→").cyan());
    }
    let Scan {
        objects_scanned,
        mut unreachable,
        orphan_manifests,
        orphan_chunks,
        mut orphan_blob_deltas,
        orphan_chunk_deltas,
    } = gc.scan(&mut reachable).await?;
    stats.objects_scanned = objects_scanned;
    stats.unreachable_objects = unreachable.len() as u64;
    // Kept = scanned minus unreachable, so it can never exceed "scanned" (IMP-077).
    stats.reachable_objects = objects_scanned.saturating_sub(stats.unreachable_objects);

    // Even if no unreachable loose objects, still check chunks/manifests
    let has_unreachable_objects = !unreachable.is_empty();

    // Calculate total size to reclaim
    let total_size: u64 = unreachable.iter().map(|(_, size)| size).sum();
    let chunk_total_size: u64 = orphan_chunks.iter().map(|(_, size)| size).sum();
    let blob_delta_total_size: u64 = orphan_blob_deltas.iter().map(|(_, _, s)| s).sum();
    let chunk_delta_total_size: u64 = orphan_chunk_deltas.iter().map(|(_, _, s)| s).sum();

    // Auto-mode threshold check: if reclaimable work is below threshold, exit
    // silently. Avoids paying delete-IO costs for trivial gains every commit.
    if opts.auto {
        let total_orphan_count = unreachable.len()
            + orphan_manifests.len()
            + orphan_chunks.len()
            + orphan_blob_deltas.len()
            + orphan_chunk_deltas.len();
        let total_orphan_bytes =
            total_size + chunk_total_size + blob_delta_total_size + chunk_delta_total_size;

        let exceeds_byte_threshold = total_orphan_bytes >= AUTO_GC_MIN_RECLAIM_BYTES;
        let exceeds_count_threshold = total_orphan_count >= AUTO_GC_MIN_ORPHAN_COUNT;

        if !exceeds_byte_threshold && !exceeds_count_threshold {
            if opts.verbose && !opts.quiet {
                println!(
                    "{} auto-gc: {} orphans / {} below thresholds (>= {} or >= {} objects); skipping",
                    style("ℹ").blue(),
                    total_orphan_count,
                    GcStats::format_bytes(total_orphan_bytes),
                    GcStats::format_bytes(AUTO_GC_MIN_RECLAIM_BYTES),
                    AUTO_GC_MIN_ORPHAN_COUNT,
                );
            }
            return Ok(stats);
        }

        if !opts.quiet {
            println!(
                "{} auto-gc: reclaiming {} orphans ({})",
                style("→").cyan(),
                total_orphan_count,
                GcStats::format_bytes(total_orphan_bytes)
            );
        }
    }

    // Skip pruning if --no-prune flag is set
    if opts.no_prune {
        if !opts.quiet {
            println!(
                "{} Found {} unreachable objects ({}) - skipping prune (--no-prune)",
                style("ℹ").blue(),
                unreachable.len(),
                GcStats::format_bytes(total_size)
            );
        }
        stats.unreachable_objects = unreachable.len() as u64;
        stats.duration_secs = start.elapsed().as_secs_f64();
        stats.print_summary(opts.quiet, opts.verbose, opts.dry_run);
        return Ok(stats);
    }

    let mut asked = false;
    // Confirmation required if >100 objects and not --yes flag.
    // Auto mode skips the prompt — it runs unattended.
    if !opts.dry_run && unreachable.len() > 100 && !opts.yes && !opts.auto {
        crate::output::ensure_interactive("gc confirmation")?;
        if !crate::output::can_prompt() {
            anyhow::bail!("not a terminal; pass --yes to delete without asking");
        }
        let confirmed = Confirm::new()
            .with_prompt(format!(
                "Delete {} unreachable objects ({})? This action cannot be undone.",
                unreachable.len(),
                GcStats::format_bytes(total_size)
            ))
            .default(false)
            .interact()?;

        if !confirmed {
            println!("{} GC cancelled by user", style("✗").red());
            return Ok(stats);
        }
        asked = true;
    }
    if !opts.dry_run {
        gc.drop_reachable_since_scan(
            &repo_root,
            &tips,
            asked,
            &mut reachable,
            &mut unreachable,
            &mut orphan_blob_deltas,
        )
        .await?;
    }

    if has_unreachable_objects {
        if opts.dry_run {
            println!(
                "\n{} Would delete {} objects ({} total)",
                style("ℹ").blue(),
                unreachable.len(),
                GcStats::format_bytes(total_size)
            );

            if opts.verbose {
                println!("\nObjects to be deleted:");
                for (oid, size) in &unreachable {
                    println!("  {} ({} bytes)", oid, size);
                }
            }

            stats.objects_deleted = unreachable.len() as u64;
            stats.bytes_reclaimed = total_size;
        } else {
            // Step 4: Delete objects
            if opts.verbose && !opts.quiet {
                println!("{} Deleting unreachable objects...", style("→").cyan());
            }
            let delete_stats = gc.delete_objects(&unreachable, false, opts.verbose).await?;
            stats.objects_deleted = delete_stats.objects_deleted;
            stats.bytes_reclaimed = delete_stats.bytes_reclaimed;
            stats.errors = delete_stats.errors;

            if !opts.quiet {
                println!(
                    "{} Deleted {} objects, reclaimed {}",
                    style("✓").green(),
                    stats.objects_deleted,
                    GcStats::format_bytes(stats.bytes_reclaimed)
                );
            }
        }
    }

    // Step 5: Chunk & manifest garbage collection
    if opts.verbose && !opts.quiet {
        println!(
            "\n{} Scanning for orphaned chunks and manifests...",
            style("→").cyan()
        );
    }

    if orphan_manifests.is_empty() && orphan_chunks.is_empty() {
        if opts.verbose && !opts.quiet {
            println!(
                "{} No orphaned chunks or manifests found.",
                style("✓").green()
            );
        }
    } else {
        if !opts.quiet {
            println!(
                "{} Found {} orphan manifests and {} orphan chunks ({})",
                style("ℹ").blue(),
                orphan_manifests.len(),
                orphan_chunks.len(),
                GcStats::format_bytes(chunk_total_size)
            );
        }

        if opts.dry_run {
            if opts.verbose {
                for key in &orphan_manifests {
                    println!("  [DRY RUN] Would delete manifest: {}", key);
                }
                for (key, size) in &orphan_chunks {
                    println!("  [DRY RUN] Would delete chunk: {} ({} bytes)", key, size);
                }
            }
            stats.manifests_deleted = orphan_manifests.len() as u64;
            stats.chunks_deleted = orphan_chunks.len() as u64;
            stats.chunk_bytes_reclaimed = chunk_total_size;
        } else {
            let chunk_stats = gc
                .sweep_chunks(
                    &repo_root,
                    &orphan_manifests,
                    &orphan_chunks,
                    crate::chunks_lock::SWEEP_WAIT,
                    opts.verbose,
                )
                .await?;
            stats.chunk_sweep_skipped = chunk_stats.chunk_sweep_skipped;
            stats.credit_large_freed(&chunk_stats.deleted_chunk_keys);
            if let Err(e) = chunked::save_pending(&repo_root, &stats) {
                stats
                    .errors
                    .push(format!("Could not save the freeable list: {e:#}"));
            }

            stats.manifests_deleted = chunk_stats.manifests_deleted;
            stats.chunks_deleted = chunk_stats.chunks_deleted;
            stats.chunk_bytes_reclaimed = chunk_stats.chunk_bytes_reclaimed;
            stats.errors.extend(chunk_stats.errors);

            if !opts.quiet {
                println!(
                    "{} Deleted {} manifests + {} chunks, reclaimed {}",
                    style("✓").green(),
                    stats.manifests_deleted,
                    stats.chunks_deleted,
                    GcStats::format_bytes(stats.chunk_bytes_reclaimed)
                );
            }
        }
    }

    // Step 6: Blob-level delta garbage collection (deltas/ namespace)
    if opts.verbose && !opts.quiet {
        println!(
            "\n{} Scanning for orphaned blob-level deltas...",
            style("→").cyan()
        );
    }

    if !orphan_blob_deltas.is_empty() {
        if !opts.quiet {
            println!(
                "{} Found {} orphan blob deltas ({})",
                style("ℹ").blue(),
                orphan_blob_deltas.len(),
                GcStats::format_bytes(blob_delta_total_size)
            );
        }

        if !opts.no_prune {
            let (del, reclaimed) = gc
                .delete_deltas(&orphan_blob_deltas, opts.dry_run, opts.verbose)
                .await?;
            stats.blob_deltas_deleted = del;
            stats.blob_delta_bytes_reclaimed = reclaimed;
        }
    }

    // Step 7: Chunk-level delta garbage collection (chunk-deltas/ namespace)
    if opts.verbose && !opts.quiet {
        println!(
            "{} Scanning for orphaned chunk-level deltas...",
            style("→").cyan()
        );
    }

    if !orphan_chunk_deltas.is_empty() {
        if !opts.quiet {
            println!(
                "{} Found {} orphan chunk deltas ({})",
                style("ℹ").blue(),
                orphan_chunk_deltas.len(),
                GcStats::format_bytes(chunk_delta_total_size)
            );
        }

        if !opts.no_prune {
            let swept = if opts.dry_run {
                Some(
                    gc.delete_deltas(&orphan_chunk_deltas, true, opts.verbose)
                        .await?,
                )
            } else {
                gc.sweep_chunk_deltas(
                    &repo_root,
                    &orphan_chunk_deltas,
                    crate::chunks_lock::SWEEP_WAIT,
                    opts.verbose,
                )
                .await?
            };
            if let Some((del, reclaimed)) = swept {
                stats.chunk_deltas_deleted = del;
                stats.chunk_delta_bytes_reclaimed = reclaimed;
            } else {
                stats.chunk_sweep_skipped = true;
            }
        }
    }

    let has_any_orphans = has_unreachable_objects
        || !orphan_manifests.is_empty()
        || !orphan_chunks.is_empty()
        || !orphan_blob_deltas.is_empty()
        || !orphan_chunk_deltas.is_empty();

    if !has_any_orphans && opts.verbose && !opts.quiet {
        println!(
            "{} Repository is clean — no unreachable data found.",
            style("✓").green()
        );
    }

    // Step 5: Repack loose objects if requested
    if opts.repack {
        repack_step(&gc, opts, &mut stats).await;
    }

    // Step 8: Bitmap maintenance (M3, #2b) — regenerate branch-tip bitmaps,
    // prune bitmaps for commits no longer reachable. Derived data: skipped
    // entirely under --dry-run (writes nothing) or when TAKEWHALE_BITMAP
    // disables it. A failure here never fails the gc run.
    if !opts.dry_run && takewhale_versioning::bitmap_enabled() {
        if opts.verbose && !opts.quiet {
            println!("\n{} Updating reachability bitmaps...", style("→").cyan());
        }
        match gc.regenerate_and_prune_bitmaps(&reachable).await {
            Ok((regenerated, pruned)) => {
                if opts.verbose && !opts.quiet && (regenerated > 0 || pruned > 0) {
                    println!(
                        "{} Regenerated {} bitmap(s), pruned {} orphaned bitmap(s)",
                        style("✓").green(),
                        regenerated,
                        pruned
                    );
                }
            }
            Err(e) => {
                warn!("Bitmap maintenance failed: {}", e);
            }
        }
    }

    stats.duration_secs = start.elapsed().as_secs_f64();
    stats.print_summary(opts.quiet, opts.verbose, opts.dry_run);

    Ok(stats)
}

/// `gc --repack`. A dry run (CLI flag, GUI Preview) writes nothing: repack
/// would put a pack before any delete decision.
async fn repack_step(gc: &GarbageCollector, opts: &GcOptions, stats: &mut GcStats) {
    if opts.dry_run {
        if !opts.quiet {
            println!(
                "\n{} Dry run: skipping repack (it would write a pack)",
                style("ℹ").blue()
            );
        }
        return;
    }
    if opts.verbose && !opts.quiet {
        println!("\n{} Repacking loose objects...", style("→").cyan());
    }

    // Create ODB for repack operation. Loose objects are written via
    // `with_smart_compression` (zstd/brotli/zlib) by add/commit, so the
    // repack reader must use the same compressor — `ObjectDatabase::new`
    // is plain-zlib-only and fails to decompress every zstd/brotli loose
    // object, silently packing 0 objects.
    use takewhale_versioning::ObjectDatabase;
    let odb = ObjectDatabase::with_smart_compression(gc.storage.clone(), 1000);

    // Old versions become deltas on the next newer one. A failure here (an
    // unreadable commit or tree) only costs the deltas: the objects are
    // still packed whole.
    let next_newer = match gc.collect_tips().await {
        Ok(tips) => takewhale_versioning::next_newer_versions(&odb, &tips).await,
        Err(e) => Err(e),
    }
    .unwrap_or_else(|e| {
        stats
            .errors
            .push(format!("Repack differences skipped: {e}"));
        Default::default()
    });

    // Chunks no manifest names are not packed: they wait out the grace period
    // loose, and the sweep deletes them. A packed chunk is never freed.
    let keep_loose = match gc.dead_chunk_ids().await {
        Ok(ids) => ids,
        Err(e) => {
            stats.errors.push(format!(
                "Repack left out nothing, could not list dead chunks: {e}"
            ));
            HashSet::new()
        }
    };

    match odb
        .repack_with_bases(opts.max_pack_size, true, &next_newer, &keep_loose)
        .await
    {
        Ok(repack_stats) => {
            stats.packed_objects = repack_stats.objects_packed as u64;
            stats.stored_as_differences = repack_stats.delta_objects as u64;
            stats.pack_bytes = repack_stats.pack_size;
            stats.pack_bytes_saved = repack_stats.bytes_saved;
            stats.loose_objects_removed = repack_stats.loose_objects_removed as u64;
            if !opts.quiet {
                println!(
                    "{} Packed {} objects ({} stored as differences from a newer version)",
                    style("✓").green(),
                    repack_stats.objects_packed,
                    repack_stats.delta_objects
                );
                println!(
                    "   Pack size {}, saved {}",
                    GcStats::format_bytes(repack_stats.pack_size),
                    GcStats::format_bytes(repack_stats.bytes_saved)
                );
                if repack_stats.loose_objects_removed > 0 {
                    println!(
                        "   Loose objects removed: {}",
                        repack_stats.loose_objects_removed
                    );
                }
                if repack_stats.carried_objects > 0 {
                    println!(
                        "   {} of them came from old packs that were rewritten",
                        repack_stats.carried_objects
                    );
                }
            }
            for w in &repack_stats.warnings {
                if !opts.quiet {
                    println!("{} {}", style("✗").red(), w);
                }
                stats.errors.push(w.clone());
            }
        }
        Err(e) => {
            if !opts.quiet {
                println!("{} Repack failed: {}", style("✗").red(), e);
            }
            stats.errors.push(format!("Repack error: {}", e));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A reachable manifest that is listed but gone by the time it is read
    /// (`Ok(None)`) must abort like an unreadable one: skipping it leaves its
    /// chunks looking unreachable, i.e. deletable.
    #[tokio::test]
    async fn vanished_reachable_manifest_aborts() {
        let tmp = tempfile::TempDir::new().unwrap();
        let storage: Arc<dyn StorageBackend> =
            Arc::new(takewhale_storage::mock::MockBackend::new());
        let gc = GarbageCollector::new(storage, tmp.path());
        let missing = Oid::hash(b"manifest that vanished");
        let err = gc.reachable_chunk_ids(&[missing]).await.unwrap_err();
        assert!(err.to_string().contains("aborting gc"), "{err}");
    }

    /// `gc --dry-run --repack` (and the GUI Preview, which sends `--dry-run`)
    /// must write nothing: no pack, and the loose set unchanged.
    #[tokio::test]
    async fn gc_dry_run_repack_writes_no_pack() {
        let tmp = tempfile::TempDir::new().unwrap();
        let storage: Arc<dyn StorageBackend> =
            Arc::new(takewhale_storage::mock::MockBackend::new());
        let gc = GarbageCollector::new(storage.clone(), tmp.path());
        let odb =
            takewhale_versioning::ObjectDatabase::with_smart_compression(storage.clone(), 100);
        let oid = odb
            .write(ObjectType::Blob, b"loose object a preview must not pack")
            .await
            .unwrap();
        let opts = GcOptions {
            dry_run: true,
            repack: true,
            quiet: true,
            ..Default::default()
        };
        repack_step(&gc, &opts, &mut GcStats::default()).await;
        assert!(
            storage.list_objects("packs/").await.unwrap().is_empty(),
            "dry run wrote a pack"
        );
        assert!(storage.exists(&oid.to_hex()).await.unwrap());

        // Control: without dry run the same call does pack, so the assertion
        // above is measuring the dry-run guard and not an empty repack.
        let opts = GcOptions {
            dry_run: false,
            ..opts
        };
        repack_step(&gc, &opts, &mut GcStats::default()).await;
        assert!(!storage.list_objects("packs/").await.unwrap().is_empty());
    }

    /// A backend that cannot report age (every cloud backend before 0.6.1)
    /// must not have its unreachable objects deleted: unknown age is not old.
    #[tokio::test]
    async fn unknown_age_object_is_kept() {
        let tmp = tempfile::TempDir::new().unwrap();
        let mock = takewhale_storage::mock::MockBackend::new();
        let gc = GarbageCollector::new(Arc::new(mock), tmp.path());
        gc.odb
            .write(ObjectType::Blob, b"object a push just uploaded")
            .await
            .unwrap();
        let doomed = gc
            .find_unreachable_objects(&mut HashSet::new())
            .await
            .unwrap();
        assert!(
            doomed.is_empty(),
            "deleted objects of unknown age: {doomed:?}"
        );
    }

    /// Storage whose `get` fails for one key while the object is present:
    /// a transient read error (network blip, throttling) on a cloud backend.
    #[derive(Debug)]
    struct FailingGet {
        inner: Arc<dyn StorageBackend>,
        fail_key: String,
    }

    #[async_trait::async_trait]
    impl StorageBackend for FailingGet {
        async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
            if key == self.fail_key {
                anyhow::bail!("simulated transient read failure");
            }
            self.inner.get(key).await
        }
        async fn put(&self, key: &str, data: &[u8]) -> anyhow::Result<()> {
            self.inner.put(key, data).await
        }
        async fn exists(&self, key: &str) -> anyhow::Result<bool> {
            self.inner.exists(key).await
        }
        async fn delete(&self, key: &str) -> anyhow::Result<()> {
            self.inner.delete(key).await
        }
        async fn list_objects(&self, prefix: &str) -> anyhow::Result<Vec<String>> {
            self.inner.list_objects(prefix).await
        }
        async fn head(&self, key: &str) -> anyhow::Result<Option<u64>> {
            self.inner.head(key).await
        }
    }

    /// A reachable tree that is present but cannot be read right now must
    /// abort gc. Skipping it leaves every blob under it looking unreachable,
    /// i.e. deletable, on the strength of a transient error.
    #[tokio::test]
    async fn unreadable_reachable_tree_aborts_gc() {
        let tmp = tempfile::TempDir::new().unwrap();
        let local: Arc<dyn StorageBackend> = Arc::new(
            takewhale_storage::LocalBackend::new(tmp.path().join("objects"))
                .await
                .unwrap(),
        );
        let writer = GarbageCollector::new(local.clone(), tmp.path());
        let blob = writer
            .odb
            .write(ObjectType::Blob, b"file content")
            .await
            .unwrap();
        let mut tree = Tree::new();
        tree.add_entry(takewhale_versioning::TreeEntry::new(
            "f".into(),
            FileMode::Regular,
            blob,
        ));
        let tree = writer
            .odb
            .write(ObjectType::Tree, &tree.serialize().unwrap())
            .await
            .unwrap();
        let sig =
            takewhale_versioning::Signature::new("t".into(), "t@e.com".into(), chrono::Utc::now());
        let commit = Commit::new(tree, sig.clone(), sig, "c".into());
        let commit = writer
            .odb
            .write(ObjectType::Commit, &commit.serialize().unwrap())
            .await
            .unwrap();

        let flaky: Arc<dyn StorageBackend> = Arc::new(FailingGet {
            inner: local,
            fail_key: tree.to_hex(),
        });
        let gc = GarbageCollector::new(flaky, tmp.path());
        let mut reachable = HashSet::new();
        let walked = gc.traverse_commit_chain(&commit, &mut reachable).await;
        assert!(
            walked.is_err(),
            "walk succeeded without reading tree {tree}; blob {blob} protected: {}",
            reachable.contains(&blob)
        );
    }

    /// Fails every delete after the first `allowed`, as a gc that was killed.
    #[derive(Debug)]
    struct StopsDeleting {
        inner: takewhale_storage::mock::MockBackend,
        allowed: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl StorageBackend for StopsDeleting {
        async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
            self.inner.get(key).await
        }
        async fn put(&self, key: &str, data: &[u8]) -> anyhow::Result<()> {
            self.inner.put(key, data).await
        }
        async fn exists(&self, key: &str) -> anyhow::Result<bool> {
            self.inner.exists(key).await
        }
        async fn delete(&self, key: &str) -> anyhow::Result<()> {
            use std::sync::atomic::Ordering::SeqCst;
            self.allowed
                .fetch_update(SeqCst, SeqCst, |n| n.checked_sub(1))
                .map_err(|_| anyhow::anyhow!("stopped"))?;
            self.inner.delete(key).await
        }
        async fn list_objects(&self, prefix: &str) -> anyhow::Result<Vec<String>> {
            self.inner.list_objects(prefix).await
        }
        async fn head(&self, key: &str) -> anyhow::Result<Option<u64>> {
            self.inner.head(key).await
        }
        // Old enough to delete.
        async fn modified_at(&self, _key: &str) -> anyhow::Result<Option<std::time::SystemTime>> {
            Ok(Some(std::time::SystemTime::UNIX_EPOCH))
        }
    }

    /// A `.meta` without its payload would pass for a stored chunk.
    #[tokio::test]
    async fn a_stopped_delete_leaves_no_meta_without_payload() {
        for allowed in [0, 1] {
            let tmp = tempfile::TempDir::new().unwrap();
            let storage = Arc::new(StopsDeleting {
                inner: takewhale_storage::mock::MockBackend::new(),
                allowed: allowed.into(),
            });
            storage.put("deltas/x", b"payload").await.unwrap();
            storage.put("deltas/x.meta", b"base").await.unwrap();
            let gc = GarbageCollector::new(storage.clone(), tmp.path());

            let doomed = [("deltas/x".to_string(), "deltas/x.meta".to_string(), 0)];
            gc.delete_deltas(&doomed, false, false).await.unwrap();

            assert!(storage.exists("deltas/x").await.unwrap(), "{allowed}");
            assert_eq!(storage.exists("deltas/x.meta").await.unwrap(), allowed == 0);
        }
    }

    /// A tag made on an unused version while gc ran saves it.
    #[tokio::test]
    async fn a_tag_made_after_the_scan_keeps_its_version() {
        let tmp = tempfile::TempDir::new().unwrap();
        let root = tmp.path().join(".takewhale");
        let objects = root.join("objects");
        let local = takewhale_storage::LocalBackend::new(&objects)
            .await
            .unwrap();
        let gc = GarbageCollector::new(Arc::new(local), &root);
        let tree = takewhale_versioning::Tree::new()
            .write(&gc.odb)
            .await
            .unwrap();
        let sig = takewhale_versioning::Signature::now("t".into(), "t@example.com".into());
        let commit = Commit::with_parents(tree, Vec::new(), sig.clone(), sig, "old".into())
            .write(&gc.odb)
            .await
            .unwrap();
        for oid in [tree, commit] {
            age_files(&objects, &oid.to_hex());
        }

        let seen = gc.ref_tips().await.unwrap();
        let mut reachable = HashSet::new();
        let mut unreachable = gc.find_unreachable_objects(&mut reachable).await.unwrap();
        assert_eq!(unreachable.len(), 2);
        let mut deltas = Vec::new();
        gc.drop_reachable_since_scan(
            tmp.path(),
            &seen,
            false,
            &mut reachable,
            &mut unreachable,
            &mut deltas,
        )
        .await
        .unwrap();
        assert_eq!(unreachable.len(), 2, "nothing new, nothing rescanned");

        let tag = takewhale_versioning::Ref::new_direct("refs/tags/v1".to_string(), commit);
        RefDatabase::new(&root).write(&tag).await.unwrap();
        gc.drop_reachable_since_scan(
            tmp.path(),
            &seen,
            false,
            &mut reachable,
            &mut unreachable,
            &mut deltas,
        )
        .await
        .unwrap();
        assert!(unreachable.is_empty(), "{unreachable:?}");
    }

    /// D8: the same for a stored difference.
    #[tokio::test]
    async fn a_difference_renewed_after_the_scan_is_not_deleted() {
        let tmp = tempfile::TempDir::new().unwrap();
        let objects = tmp.path().join("objects");
        let local = takewhale_storage::LocalBackend::new(&objects)
            .await
            .unwrap();
        let gc = GarbageCollector::new(Arc::new(local), tmp.path());
        let mut data: Vec<u8> = (0..20_000u32)
            .flat_map(|i| format!("line {i}\n").into_bytes())
            .collect();
        let base = gc.odb.write(ObjectType::Blob, &data).await.unwrap();
        data[1000..1006].copy_from_slice(b"EDITED");
        let tip = gc
            .odb
            .write_delta_against_base(ObjectType::Blob, &data, "a.txt", base)
            .await
            .unwrap()
            .expect("must be stored as a difference");
        age_files(&objects, &tip.to_hex());

        let doomed = gc.find_orphan_blob_deltas(&HashSet::new()).await.unwrap();
        assert_eq!(doomed.len(), 1);
        gc.odb.write(ObjectType::Blob, &data).await.unwrap();

        gc.delete_deltas(&doomed, false, false).await.unwrap();
        let key = format!("deltas/{}", tip.to_hex());
        assert!(gc.storage.exists(&key).await.unwrap());
    }

    /// A manifest renewed after the scan is kept by the sweep.
    #[tokio::test]
    async fn a_young_manifest_is_not_swept() {
        let tmp = tempfile::TempDir::new().unwrap();
        let local = takewhale_storage::LocalBackend::new(tmp.path().join("objects"))
            .await
            .unwrap();
        let gc = GarbageCollector::new(Arc::new(local), tmp.path());
        let key = format!("manifests/{}", Oid::hash(b"reused").to_hex());
        gc.storage.put(&key, b"{}").await.unwrap();

        gc.sweep_chunks(
            tmp.path(),
            std::slice::from_ref(&key),
            &[],
            std::time::Duration::from_secs(1),
            false,
        )
        .await
        .unwrap();
        assert!(gc.storage.exists(&key).await.unwrap());
    }

    /// D8: an object that a write reuses after the scan is not deleted.
    #[tokio::test]
    async fn an_object_renewed_after_the_scan_is_not_deleted() {
        let tmp = tempfile::TempDir::new().unwrap();
        let objects = tmp.path().join("objects");
        let local = takewhale_storage::LocalBackend::new(&objects)
            .await
            .unwrap();
        let gc = GarbageCollector::new(Arc::new(local), tmp.path());
        let data = b"unreferenced until the writer commits";
        let oid = gc.odb.write(ObjectType::Blob, data).await.unwrap();
        age_files(&objects, &oid.to_hex());

        let doomed = gc
            .find_unreachable_objects(&mut HashSet::new())
            .await
            .unwrap();
        assert_eq!(doomed.len(), 1);
        gc.odb.write(ObjectType::Blob, data).await.unwrap();

        gc.delete_objects(&doomed, false, false).await.unwrap();
        assert!(gc.storage.exists(&oid.to_hex()).await.unwrap());
    }

    /// #41: a reachable blob stored as a blob-level delta (`deltas/<oid>` +
    /// `.meta` naming its base) needs every base on its chain. When those
    /// bases are unreachable and old (earlier versions replaced before commit,
    /// or history rewritten), gc must still keep them, and keep the deltas
    /// along the chain. An old blob nothing needs is still collected.
    #[tokio::test]
    async fn blob_delta_base_of_reachable_blob_is_kept() {
        let tmp = tempfile::TempDir::new().unwrap();
        let objects = tmp.path().join("objects");
        let local = takewhale_storage::LocalBackend::new(&objects)
            .await
            .unwrap();
        let gc = GarbageCollector::new(Arc::new(local), tmp.path());

        let v1: Vec<u8> = (0..200_000u32)
            .flat_map(|i| format!("line {i}\n").into_bytes())
            .collect();
        let mut v2 = v1.clone();
        v2[1000..1010].copy_from_slice(b"XXXXXXXXXX");
        let mut v3 = v2.clone();
        v3[5000..5010].copy_from_slice(b"YYYYYYYYYY");
        let base = gc.odb.write(ObjectType::Blob, &v1).await.unwrap();
        let mid = gc
            .odb
            .write_delta_against_base(ObjectType::Blob, &v2, "a.txt", base)
            .await
            .unwrap()
            .expect("v2 must be stored as a delta against v1 for this test to mean anything");
        let tip = gc
            .odb
            .write_delta_against_base(ObjectType::Blob, &v3, "a.txt", mid)
            .await
            .unwrap()
            .expect("v3 must be stored as a delta against v2 for this test to mean anything");
        for oid in [mid, tip] {
            assert!(
                gc.storage
                    .exists(&format!("deltas/{}.meta", oid.to_hex()))
                    .await
                    .unwrap(),
                "no delta written for {oid}; the test would prove nothing"
            );
        }
        // A concurrent `add`: a fresh delta no ref names yet, on an old base.
        let mut other = v1.clone();
        other[0..4].copy_from_slice(b"LINE");
        let other_base = gc.odb.write(ObjectType::Blob, &other).await.unwrap();
        let mut in_flight = other.clone();
        in_flight[9000..9010].copy_from_slice(b"ZZZZZZZZZZ");
        gc.odb
            .write_delta_against_base(ObjectType::Blob, &in_flight, "b.txt", other_base)
            .await
            .unwrap()
            .expect("in-flight version must be stored as a delta");
        let garbage = gc
            .odb
            .write(ObjectType::Blob, b"old blob nothing needs")
            .await
            .unwrap();
        for oid in [base, mid, other_base, garbage] {
            age_files(&objects, &oid.to_hex());
        }

        let mut reachable: HashSet<Oid> = [tip].into_iter().collect();
        let doomed = gc.find_unreachable_objects(&mut reachable).await.unwrap();
        assert_eq!(
            doomed.iter().map(|(oid, _)| *oid).collect::<Vec<_>>(),
            vec![garbage],
            "only the old blob nothing needs may be collected (chain: {tip} -> {mid} -> {base})"
        );
        let doomed_deltas = gc.find_orphan_blob_deltas(&reachable).await.unwrap();
        assert!(
            doomed_deltas.is_empty(),
            "deltas on a live chain would be deleted: {doomed_deltas:?}"
        );

        for (oid, _) in &doomed {
            gc.storage.delete(&oid.to_hex()).await.unwrap();
        }
        let fresh = GarbageCollector::new(gc.storage.clone(), tmp.path());
        let intact = fresh.odb.read(&tip).await.ok().as_deref() == Some(v3.as_slice());
        assert!(
            intact,
            "reachable blob unreadable after gc deleted {doomed:?}"
        );
    }

    /// #37: a writer that dedups against an OLD unreachable object (a fresh
    /// tree naming an old blob, a fresh commit naming an old tree) must not
    /// lose it: the young object is kept by the grace period, so everything it
    /// names is kept too. An old object nothing names is still collected.
    #[tokio::test]
    async fn fresh_objects_keep_the_old_objects_they_reference() {
        let tmp = tempfile::TempDir::new().unwrap();
        let objects = tmp.path().join("objects");
        let local = takewhale_storage::LocalBackend::new(&objects)
            .await
            .unwrap();
        let gc = GarbageCollector::new(Arc::new(local), tmp.path());

        let old_blob = gc
            .odb
            .write(ObjectType::Blob, b"old blob a fresh tree reuses")
            .await
            .unwrap();
        let old_leaf = gc
            .odb
            .write(ObjectType::Blob, b"old blob under an old tree")
            .await
            .unwrap();
        let mut old_tree = Tree::new();
        old_tree.add_entry(takewhale_versioning::TreeEntry::new(
            "leaf".into(),
            FileMode::Regular,
            old_leaf,
        ));
        let old_tree = gc
            .odb
            .write(ObjectType::Tree, &old_tree.serialize().unwrap())
            .await
            .unwrap();
        let garbage = gc
            .odb
            .write(ObjectType::Blob, b"old blob nothing names")
            .await
            .unwrap();
        for oid in [old_blob, old_leaf, old_tree, garbage] {
            age_files(&objects, &oid.to_hex());
        }

        let mut fresh_tree = Tree::new();
        fresh_tree.add_entry(takewhale_versioning::TreeEntry::new(
            "a".into(),
            FileMode::Regular,
            old_blob,
        ));
        gc.odb
            .write(ObjectType::Tree, &fresh_tree.serialize().unwrap())
            .await
            .unwrap();
        let sig = takewhale_versioning::Signature::new(
            "t".into(),
            "t@example.com".into(),
            chrono::Utc::now(),
        );
        let fresh_commit = Commit::new(old_tree, sig.clone(), sig, "fresh".into());
        gc.odb
            .write(ObjectType::Commit, &fresh_commit.serialize().unwrap())
            .await
            .unwrap();

        let mut reachable = HashSet::new();
        let doomed = gc.find_unreachable_objects(&mut reachable).await.unwrap();
        assert_eq!(
            doomed.iter().map(|(oid, _)| *oid).collect::<Vec<_>>(),
            vec![garbage],
            "only the old object nothing names may be collected"
        );
    }

    /// Push the mtime of every stored file whose name contains `needle` two
    /// hours into the past, so it is older than the default grace period.
    fn age_files(dir: &Path, needle: &str) {
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(7200);
        for e in std::fs::read_dir(dir).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                age_files(&p, needle);
            } else if p.to_string_lossy().contains(needle) {
                let f = std::fs::File::options().write(true).open(&p).unwrap();
                f.set_modified(old).unwrap();
            }
        }
    }

    /// A repo with one old orphan chunk and nothing else. Returns the gc, the
    /// repo root and the chunk id.
    async fn orphan_chunk_repo(tmp: &Path) -> (GarbageCollector, Oid) {
        let objects = tmp.join("objects");
        let local = takewhale_storage::LocalBackend::new(&objects)
            .await
            .unwrap();
        let chunk = Oid::hash(b"orphan chunk a new manifest will reuse");
        local
            .put(&format!("chunks/{}", chunk.to_hex()), b"chunk bytes")
            .await
            .unwrap();
        age_files(&objects, &chunk.to_hex());
        (GarbageCollector::new(Arc::new(local), tmp), chunk)
    }

    /// A manifest naming `chunk`, written the way a deduping `add` would.
    async fn put_manifest_naming(gc: &GarbageCollector, name: &str, chunk: Oid) {
        let manifest = takewhale_versioning::ChunkManifest {
            chunks: vec![takewhale_versioning::ChunkRef {
                id: chunk,
                offset: 0,
                size: 1,
                chunk_type: takewhale_versioning::ChunkType::Generic,
                codec_hint: Default::default(),
            }],
            total_size: 1,
            filename: None,
        };
        gc.storage
            .put(
                &format!("manifests/{}", Oid::hash(name.as_bytes()).to_hex()),
                &manifest.to_bytes().unwrap(),
            )
            .await
            .unwrap();
    }

    /// The scan is a snapshot. A manifest written after it that reuses a chunk
    /// the scan called orphan must keep that chunk.
    #[tokio::test]
    async fn new_manifest_between_scan_and_delete_keeps_chunk() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, chunk) = orphan_chunk_repo(tmp.path()).await;
        let scan = gc.scan(&mut HashSet::new()).await.unwrap();
        let key = format!("chunks/{}", chunk.to_hex());
        assert_eq!(scan.orphan_chunks.len(), 1, "the scan calls it an orphan");
        put_manifest_naming(&gc, "writer", chunk).await;

        let stats = gc
            .sweep_chunks(
                tmp.path(),
                &scan.orphan_manifests,
                &scan.orphan_chunks,
                std::time::Duration::from_secs(5),
                false,
            )
            .await
            .unwrap();
        assert_eq!(stats.chunks_deleted, 0, "a named chunk was deleted");
        assert!(gc.storage.exists(&key).await.unwrap());
    }

    /// Control: with no new manifest the orphan chunk is deleted.
    #[tokio::test]
    async fn sweep_deletes_a_chunk_nothing_names() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, chunk) = orphan_chunk_repo(tmp.path()).await;
        let scan = gc.scan(&mut HashSet::new()).await.unwrap();
        let stats = gc
            .sweep_chunks(
                tmp.path(),
                &scan.orphan_manifests,
                &scan.orphan_chunks,
                std::time::Duration::from_secs(5),
                false,
            )
            .await
            .unwrap();
        assert_eq!(stats.chunks_deleted, 1);
        assert!(
            !gc.storage
                .exists(&format!("chunks/{}", chunk.to_hex()))
                .await
                .unwrap()
        );
    }

    /// A writer holds the shared lock, dedups to an orphan chunk, and writes
    /// its manifest after the sweep started waiting. The sweep waits, looks
    /// again, and keeps the chunk.
    #[tokio::test]
    async fn sweep_waits_for_shared_chunks_lock() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, chunk) = orphan_chunk_repo(tmp.path()).await;
        let scan = gc.scan(&mut HashSet::new()).await.unwrap();
        let writer_lock = crate::chunks_lock::shared(tmp.path()).await.unwrap();
        let storage = gc.storage.clone();
        let writer = tokio::spawn(async move {
            tokio::time::sleep(std::time::Duration::from_millis(400)).await;
            let gc2 = GarbageCollector::new(storage, Path::new("."));
            put_manifest_naming(&gc2, "writer", chunk).await;
            drop(writer_lock);
        });
        let stats = gc
            .sweep_chunks(
                tmp.path(),
                &scan.orphan_manifests,
                &scan.orphan_chunks,
                std::time::Duration::from_secs(10),
                false,
            )
            .await
            .unwrap();
        writer.await.unwrap();
        assert!(!stats.chunk_sweep_skipped);
        assert_eq!(stats.chunks_deleted, 0, "the sweep did not wait");
        assert!(
            gc.storage
                .exists(&format!("chunks/{}", chunk.to_hex()))
                .await
                .unwrap()
        );
    }

    /// An orphan manifest (past grace) that a writer staged after the scan:
    /// the writer found it already there, wrote nothing, and put its oid in
    /// the index. The sweep must keep it, and what it names.
    #[tokio::test]
    async fn orphan_manifest_staged_after_scan_is_kept() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, chunk) = orphan_chunk_repo(tmp.path()).await;
        put_manifest_naming(&gc, "writer", chunk).await;
        age_files(&tmp.path().join("objects"), "manifests");
        let scan = gc.scan(&mut HashSet::new()).await.unwrap();
        assert_eq!(
            scan.orphan_manifests.len(),
            1,
            "the scan calls it an orphan"
        );

        let oid = Oid::hash(b"writer");
        let mut index = Index::new();
        index.add_entry(takewhale_versioning::IndexEntry::new(
            "f.bin".into(),
            oid,
            0o100644,
            1,
            None,
        ));
        index.save(tmp.path()).unwrap();

        let stats = gc
            .sweep_chunks(
                tmp.path(),
                &scan.orphan_manifests,
                &scan.orphan_chunks,
                std::time::Duration::from_secs(5),
                false,
            )
            .await
            .unwrap();
        assert_eq!(stats.manifests_deleted, 0, "a staged manifest was deleted");
        assert_eq!(stats.chunks_deleted, 0, "its chunk was deleted");
        assert!(
            gc.storage
                .exists(&format!("manifests/{}", oid.to_hex()))
                .await
                .unwrap()
        );
    }

    /// A writer (stash, add) that finds an old orphan manifest already stored
    /// writes nothing. The dedup must refresh it, or the next sweep deletes the
    /// version before any ref names it.
    #[tokio::test]
    async fn dedup_onto_old_orphan_manifest_survives_the_sweep() {
        let tmp = tempfile::TempDir::new().unwrap();
        let objects = tmp.path().join("objects");
        let local = Arc::new(
            takewhale_storage::LocalBackend::new(&objects)
                .await
                .unwrap(),
        );
        let odb = takewhale_versioning::ObjectDatabase::with_optimizations(
            local.clone(),
            100,
            Some(takewhale_versioning::ChunkStrategy::Fixed { size: 256 * 1024 }),
            false,
            0,
        );
        let data: Vec<u8> = (0..1_500_000u32)
            .map(|i| (i.wrapping_mul(2654435761) >> 13) as u8)
            .collect();
        let file = tmp.path().join("stash.bin");
        std::fs::write(&file, &data).unwrap();
        let oid = odb
            .write_chunked_from_file(&file, "stash.bin", None, None)
            .await
            .unwrap();
        age_files(&objects, ""); // everything is two hours old: orphan, past grace

        // The writer dedups onto it; no ref names it yet.
        let again = odb
            .write_chunked_from_file(&file, "stash.bin", None, None)
            .await
            .unwrap();
        assert_eq!(again, oid);

        let gc = GarbageCollector::new(local, tmp.path());
        let mut reachable = HashSet::new();
        let scan = gc.scan(&mut reachable).await.unwrap();
        let stats = gc
            .sweep_chunks(
                tmp.path(),
                &scan.orphan_manifests,
                &scan.orphan_chunks,
                std::time::Duration::from_secs(5),
                false,
            )
            .await
            .unwrap();
        assert_eq!(stats.manifests_deleted, 0, "the manifest was swept");
        assert_eq!(stats.chunks_deleted, 0, "its chunks were swept");
        let back = odb.read(&oid).await.unwrap();
        assert_eq!(Oid::hash(&back), oid, "BLAKE3 != oid");
        assert_eq!(back, data);
    }

    /// With the lock held past the wait, orphan manifests stay too: the scan
    /// that listed them is stale and nothing can re-check it.
    #[tokio::test]
    async fn lock_skipped_sweep_keeps_orphan_manifests() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, chunk) = orphan_chunk_repo(tmp.path()).await;
        put_manifest_naming(&gc, "writer", chunk).await;
        age_files(&tmp.path().join("objects"), "manifests");
        let scan = gc.scan(&mut HashSet::new()).await.unwrap();
        assert_eq!(scan.orphan_manifests.len(), 1);
        let _writer = crate::chunks_lock::shared(tmp.path()).await.unwrap();
        let stats = gc
            .sweep_chunks(
                tmp.path(),
                &scan.orphan_manifests,
                &scan.orphan_chunks,
                std::time::Duration::from_millis(200),
                false,
            )
            .await
            .unwrap();
        assert!(stats.chunk_sweep_skipped);
        assert_eq!(stats.manifests_deleted, 0);
        assert!(
            gc.storage
                .exists(&format!("manifests/{}", Oid::hash(b"writer").to_hex()))
                .await
                .unwrap()
        );
    }

    /// Orphan chunk deltas go through the same locked, re-listed sweep.
    #[tokio::test]
    async fn chunk_delta_named_by_new_manifest_is_kept() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, chunk) = orphan_chunk_repo(tmp.path()).await;
        let (delta_key, meta_key) = (
            format!("chunk-deltas/{}", chunk.to_hex()),
            format!("chunk-deltas/{}.meta", chunk.to_hex()),
        );
        gc.storage.put(&delta_key, b"delta").await.unwrap();
        gc.storage
            .put(
                &meta_key,
                format!("base:{}", Oid::hash(b"base").to_hex()).as_bytes(),
            )
            .await
            .unwrap();
        age_files(&tmp.path().join("objects"), &chunk.to_hex());
        let orphans = vec![(delta_key.clone(), meta_key.clone(), 5u64)];
        let wait = std::time::Duration::from_secs(5);

        put_manifest_naming(&gc, "writer", chunk).await; // after the scan
        let kept = gc
            .sweep_chunk_deltas(tmp.path(), &orphans, wait, false)
            .await
            .unwrap();
        assert_eq!(kept, Some((0, 0)));
        assert!(gc.storage.exists(&delta_key).await.unwrap());

        // Control: nothing names it any more.
        gc.storage
            .delete(&format!("manifests/{}", Oid::hash(b"writer").to_hex()))
            .await
            .unwrap();
        let gone = gc
            .sweep_chunk_deltas(tmp.path(), &orphans, wait, false)
            .await
            .unwrap();
        assert_eq!(gone.map(|g| g.0), Some(1));
        assert!(!gc.storage.exists(&delta_key).await.unwrap());
    }

    /// The sweep deletes a live-id payload whose `.meta` is absent (a killed
    /// writer's leftover) and keeps a live-id payload that has its `.meta`.
    #[tokio::test]
    async fn chunk_delta_sweep_deletes_live_payload_without_meta() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, leftover) = orphan_chunk_repo(tmp.path()).await;
        let complete = Oid::hash(b"complete live delta");
        let key = |c: &Oid| format!("chunk-deltas/{}", c.to_hex());
        for k in [key(&leftover), key(&complete)] {
            gc.storage.put(&k, b"x").await.unwrap();
        }
        gc.storage
            .put(
                &format!("{}.meta", key(&complete)),
                format!("base:{}", Oid::hash(b"base of complete").to_hex()).as_bytes(),
            )
            .await
            .unwrap();
        age_files(&tmp.path().join("objects"), &leftover.to_hex());
        age_files(&tmp.path().join("objects"), &complete.to_hex());
        put_manifest_naming(&gc, "m1", leftover).await;
        put_manifest_naming(&gc, "m2", complete).await;
        let orphans = vec![
            (key(&leftover), format!("{}.meta", key(&leftover)), 1u64),
            (key(&complete), format!("{}.meta", key(&complete)), 1u64),
        ];
        let swept = gc
            .sweep_chunk_deltas(
                tmp.path(),
                &orphans,
                std::time::Duration::from_secs(5),
                false,
            )
            .await
            .unwrap();
        assert_eq!(swept.map(|g| g.0), Some(1));
        assert!(!gc.storage.exists(&key(&leftover)).await.unwrap());
        assert!(gc.storage.exists(&key(&complete)).await.unwrap());
    }

    #[tokio::test]
    async fn chunk_delta_sweep_skips_when_lock_stays_held() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, chunk) = orphan_chunk_repo(tmp.path()).await;
        let key = format!("chunk-deltas/{}", chunk.to_hex());
        gc.storage.put(&key, b"delta").await.unwrap();
        let _writer = crate::chunks_lock::shared(tmp.path()).await.unwrap();
        let swept = gc
            .sweep_chunk_deltas(
                tmp.path(),
                &[(key.clone(), format!("{key}.meta"), 5)],
                std::time::Duration::from_millis(200),
                false,
            )
            .await
            .unwrap();
        assert_eq!(swept, None);
        assert!(gc.storage.exists(&key).await.unwrap());
    }

    /// Writers that hold the lock past the wait: no chunk is deleted.
    #[tokio::test]
    async fn sweep_skips_chunk_delete_when_lock_stays_held() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, chunk) = orphan_chunk_repo(tmp.path()).await;
        let scan = gc.scan(&mut HashSet::new()).await.unwrap();
        let _writer = crate::chunks_lock::shared(tmp.path()).await.unwrap();
        let stats = gc
            .sweep_chunks(
                tmp.path(),
                &scan.orphan_manifests,
                &scan.orphan_chunks,
                std::time::Duration::from_millis(200),
                false,
            )
            .await
            .unwrap();
        assert!(stats.chunk_sweep_skipped);
        assert_eq!(stats.chunks_deleted, 0);
        assert_eq!(stats.manifests_deleted, 0, "no manifest delete either");
        assert!(
            gc.storage
                .exists(&format!("chunks/{}", chunk.to_hex()))
                .await
                .unwrap()
        );
    }

    /// A push uploads chunks and deltas before the manifest and ref that
    /// reach them. Freshly written orphans must survive the grace period on
    /// every path, not only loose objects. And a fresh manifest that dedups
    /// against an OLD orphan chunk must keep that chunk and its chunk delta
    /// alive, while an old chunk nothing names is still collected.
    #[tokio::test]
    async fn fresh_orphans_are_kept_and_keep_what_they_reference() {
        let tmp = tempfile::TempDir::new().unwrap();
        let objects = tmp.path().join("objects");
        let local = takewhale_storage::LocalBackend::new(&objects)
            .await
            .unwrap();
        let fresh = Oid::hash(b"fresh").to_hex();
        let reused = Oid::hash(b"old chunk a new manifest reuses");
        let garbage = Oid::hash(b"old chunk nothing names").to_hex();
        let manifest = takewhale_versioning::ChunkManifest {
            chunks: vec![takewhale_versioning::ChunkRef {
                id: reused,
                offset: 0,
                size: 1,
                chunk_type: takewhale_versioning::ChunkType::Generic,
                codec_hint: Default::default(),
            }],
            total_size: 1,
            filename: None,
        };
        local
            .put(&format!("manifests/{fresh}"), &manifest.to_bytes().unwrap())
            .await
            .unwrap();
        let reused = reused.to_hex();
        for key in [
            format!("chunks/{fresh}"),
            format!("chunks/{reused}"),
            format!("chunks/{garbage}"),
            format!("deltas/{fresh}"),
            format!("deltas/{fresh}.meta"),
            format!("chunk-deltas/{fresh}"),
            format!("chunk-deltas/{fresh}.meta"),
            format!("chunk-deltas/{reused}"),
        ] {
            local.put(&key, b"x").await.unwrap();
        }
        // A real delta has its `.meta`; without one gc collects the payload.
        local
            .put(
                &format!("chunk-deltas/{reused}.meta"),
                format!("base:{}", Oid::hash(b"base of reused").to_hex()).as_bytes(),
            )
            .await
            .unwrap();
        age_files(&objects, &reused);
        age_files(&objects, &garbage);

        let gc = GarbageCollector::new(Arc::new(local), tmp.path());
        let none = HashSet::new();
        let (manifests, chunks, live) = gc.find_orphan_chunks_and_manifests(&none).await.unwrap();
        assert!(
            manifests.is_empty(),
            "fresh manifests deleted: {manifests:?}"
        );
        assert_eq!(
            chunks,
            vec![(format!("chunks/{garbage}"), 1)],
            "only the old unnamed chunk may be collected"
        );
        let blob_deltas = gc.find_orphan_blob_deltas(&none).await.unwrap();
        assert!(
            blob_deltas.is_empty(),
            "fresh blob deltas deleted: {blob_deltas:?}"
        );
        let chunk_deltas = gc.find_orphan_chunk_deltas(&live).await.unwrap();
        assert!(
            chunk_deltas.is_empty(),
            "live or fresh chunk deltas deleted: {chunk_deltas:?}"
        );
    }

    /// A kill between a chunk delta's payload and `.meta` writes leaves a
    /// payload nothing can read. gc must collect it once past grace even when
    /// the chunk id is live (stored whole later), and keep a payload that has
    /// its `.meta`.
    #[tokio::test]
    async fn chunk_delta_payload_without_meta_is_collected_when_live() {
        let tmp = tempfile::TempDir::new().unwrap();
        let objects = tmp.path().join("objects");
        let local = takewhale_storage::LocalBackend::new(&objects)
            .await
            .unwrap();
        let leftover = Oid::hash(b"killed before .meta");
        let complete = Oid::hash(b"complete delta");
        for key in [
            format!("chunk-deltas/{}", leftover.to_hex()),
            format!("chunk-deltas/{}", complete.to_hex()),
            format!("chunk-deltas/{}.meta", complete.to_hex()),
        ] {
            local.put(&key, b"x").await.unwrap();
        }
        age_files(&objects, &leftover.to_hex());
        age_files(&objects, &complete.to_hex());

        let gc = GarbageCollector::new(Arc::new(local), tmp.path());
        let live: HashSet<Oid> = [leftover, complete].into_iter().collect();
        let orphans = gc.find_orphan_chunk_deltas(&live).await.unwrap();
        let keys: Vec<&str> = orphans.iter().map(|(k, _, _)| k.as_str()).collect();
        assert_eq!(
            keys,
            vec![format!("chunk-deltas/{}", leftover.to_hex()).as_str()],
            "only the payload with no .meta may be collected"
        );
    }

    /// Counts the storage calls that scale with repository size.
    #[derive(Debug)]
    struct Counting {
        inner: Arc<dyn StorageBackend>,
        lists: std::sync::atomic::AtomicUsize,
        heads: std::sync::atomic::AtomicUsize,
    }

    #[async_trait::async_trait]
    impl StorageBackend for Counting {
        async fn get(&self, key: &str) -> anyhow::Result<Vec<u8>> {
            self.inner.get(key).await
        }
        async fn put(&self, key: &str, data: &[u8]) -> anyhow::Result<()> {
            self.inner.put(key, data).await
        }
        async fn exists(&self, key: &str) -> anyhow::Result<bool> {
            self.inner.exists(key).await
        }
        async fn delete(&self, key: &str) -> anyhow::Result<()> {
            self.inner.delete(key).await
        }
        async fn list_objects(&self, prefix: &str) -> anyhow::Result<Vec<String>> {
            self.lists.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.list_objects(prefix).await
        }
        async fn head(&self, key: &str) -> anyhow::Result<Option<u64>> {
            self.heads.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            self.inner.head(key).await
        }
        async fn modified_at(&self, key: &str) -> anyhow::Result<Option<std::time::SystemTime>> {
            self.inner.modified_at(key).await
        }
    }

    /// 40 reachable blobs plus old and young garbage on every path (loose
    /// object, manifest, chunk, blob delta, chunk delta). Returns the gc, its
    /// reachable set and the backend call counters.
    async fn mixed_repo(tmp: &Path) -> (GarbageCollector, HashSet<Oid>, Arc<Counting>) {
        let objects = tmp.join("objects");
        let local: Arc<dyn StorageBackend> = Arc::new(
            takewhale_storage::LocalBackend::new(&objects)
                .await
                .unwrap(),
        );
        let writer = GarbageCollector::new(local.clone(), tmp);
        let mut reachable = HashSet::new();
        for i in 0..40 {
            let oid = writer
                .odb
                .write(ObjectType::Blob, format!("reachable {i}").as_bytes())
                .await
                .unwrap();
            reachable.insert(oid);
        }
        let mut old = Vec::new();
        for i in 0..3 {
            let oid = writer
                .odb
                .write(ObjectType::Blob, format!("old garbage {i}").as_bytes())
                .await
                .unwrap();
            old.push(oid.to_hex());
        }
        let young = writer
            .odb
            .write(ObjectType::Blob, b"young garbage")
            .await
            .unwrap();
        // A live blob stored as a delta whose base is old and unreachable:
        // only the deltas/ listing keeps the base out of the deletion set.
        let base = writer
            .odb
            .write(ObjectType::Blob, b"old delta base")
            .await
            .unwrap();
        let live_delta = Oid::hash(b"live delta");
        reachable.insert(live_delta);
        writer
            .storage
            .put(&format!("deltas/{}", live_delta.to_hex()), b"d")
            .await
            .unwrap();
        writer
            .storage
            .put(
                &format!("deltas/{}.meta", live_delta.to_hex()),
                format!("base:{}", base.to_hex()).as_bytes(),
            )
            .await
            .unwrap();
        old.push(base.to_hex());
        let h = |s: &str| Oid::hash(s.as_bytes()).to_hex();
        let (m_old, m_young) = (h("m old"), h("m young"));
        let (c_old, c_young) = (h("c old"), h("c young"));
        let (d_old, d_young) = (h("d old"), h("d young"));
        let (cd_old, cd_young) = (h("cd old"), h("cd young"));
        for (key, len) in [
            (format!("manifests/{m_old}"), 3),
            (format!("chunks/{c_old}"), 5),
            (format!("chunks/{c_young}"), 6),
            (format!("deltas/{d_old}"), 7),
            (format!("deltas/{d_old}.meta"), 8),
            (format!("deltas/{d_young}"), 9),
            (format!("chunk-deltas/{cd_old}"), 10),
            (format!("chunk-deltas/{cd_old}.meta"), 11),
            (format!("chunk-deltas/{cd_young}"), 12),
            (format!("chunk-deltas/{cd_young}.meta"), 13),
        ] {
            local.put(&key, &vec![b'x'; len]).await.unwrap();
        }
        let empty = takewhale_versioning::ChunkManifest {
            chunks: vec![],
            total_size: 0,
            filename: None,
        };
        local
            .put(&format!("manifests/{m_young}"), &empty.to_bytes().unwrap())
            .await
            .unwrap();
        local
            .put(
                &format!("deltas/{d_young}.meta"),
                format!("base:{}", young.to_hex()).as_bytes(),
            )
            .await
            .unwrap();
        for needle in old.iter().chain([&m_old, &c_old, &d_old, &cd_old]) {
            age_files(&objects, needle);
        }
        let counting = Arc::new(Counting {
            inner: local,
            lists: Default::default(),
            heads: Default::default(),
        });
        let gc = GarbageCollector::new(counting.clone(), tmp);
        (gc, reachable, counting)
    }

    /// One scan lists the store once and stats only what it may delete or
    /// protect, not every object (BUG-040: the scan is O(repo) and runs
    /// inside every 100th commit).
    #[tokio::test]
    async fn scan_lists_once_and_stats_only_candidates() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, mut reachable, counting) = mixed_repo(tmp.path()).await;
        gc.scan(&mut reachable).await.unwrap();
        let lists = counting.lists.load(std::sync::atomic::Ordering::SeqCst);
        let heads = counting.heads.load(std::sync::atomic::Ordering::SeqCst);
        println!("scan work: lists={lists} heads={heads}");
        assert_eq!(lists, 1, "scan listed the store {lists} times");
        assert!(
            heads <= 20,
            "scan stat {heads} keys; 40 reachable objects must not be stat'ed"
        );
    }

    /// The scan deletes exactly the old unreachable objects and keeps the
    /// young ones, with sizes. Expected set pinned from the pre-change code.
    #[tokio::test]
    async fn scan_deletion_set_is_unchanged() {
        let tmp = tempfile::TempDir::new().unwrap();
        let (gc, mut reachable, _) = mixed_repo(tmp.path()).await;
        let scan = gc.scan(&mut reachable).await.unwrap();
        let mut got: Vec<String> = Vec::new();
        got.extend(scan.unreachable.iter().map(|(o, s)| format!("obj {o} {s}")));
        got.extend(scan.orphan_manifests.iter().map(|k| format!("man {k}")));
        got.extend(
            scan.orphan_chunks
                .iter()
                .map(|(k, s)| format!("chunk {k} {s}")),
        );
        got.extend(
            scan.orphan_blob_deltas
                .iter()
                .map(|(k, m, s)| format!("bd {k} {m} {s}")),
        );
        got.extend(
            scan.orphan_chunk_deltas
                .iter()
                .map(|(k, m, s)| format!("cd {k} {m} {s}")),
        );
        got.sort();
        let out = format!(
            "scanned={}
{}
",
            scan.objects_scanned,
            got.join(
                "
"
            )
        );
        println!(
            "DELETION SET
{out}"
        );
        let expected = include_str!("gc_parity_expected.txt").replace(char::from(13), "");
        assert_eq!(out, expected);
    }

    /// Only `gc --repack` may build deltas: outside the versioning crate the
    /// sole caller of `repack_with_bases` is gc.rs's non-test code, and
    /// auto-gc never sets `repack`. A grep-style gate: the call graph is the
    /// contract. Deleting the gc.rs call fails it too, so `--repack` cannot
    /// silently stop making differences.
    #[test]
    fn only_gc_repack_calls_repack_with_bases() {
        fn rs_files(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
            let Ok(rd) = std::fs::read_dir(dir) else {
                return;
            };
            for e in rd.flatten() {
                let p = e.path();
                if p.is_dir() {
                    rs_files(&p, out);
                } else if p.extension().is_some_and(|x| x == "rs") {
                    out.push(p);
                }
            }
        }
        // Non-test part of a source file: this test's own text is not a caller.
        fn production_text(path: &std::path::Path) -> String {
            // CRLF checkouts: match on LF text.
            let text = std::fs::read_to_string(path)
                .unwrap_or_default()
                .replace("\r\n", "\n");
            let cut = text.find("#[cfg(test)]\nmod tests").unwrap_or(text.len());
            text[..cut].to_string()
        }
        // Drop comments and string literals (line, block and "..." with
        // escapes), so only code is searched.
        fn code_only(text: &str) -> String {
            let b = text.as_bytes();
            let mut out = String::with_capacity(text.len());
            let mut i = 0;
            while i < b.len() {
                if b[i] == b'/' && b.get(i + 1) == Some(&b'/') {
                    while i < b.len() && b[i] != b'\n' {
                        i += 1;
                    }
                } else if b[i] == b'/' && b.get(i + 1) == Some(&b'*') {
                    i += 2;
                    while i + 1 < b.len() && !(b[i] == b'*' && b[i + 1] == b'/') {
                        i += 1;
                    }
                    i += 2;
                } else if b[i] == b'\''
                    && (b.get(i + 2) == Some(&b'\'')
                        || (b.get(i + 1) == Some(&b'\\') && b.get(i + 3) == Some(&b'\'')))
                {
                    // Char literal such as '"' or '\n'; a lifetime has no
                    // closing quote. Long escapes ('\u{..}') are not handled.
                    i += if b[i + 1] == b'\\' { 4 } else { 3 };
                } else if b[i] == b'r'
                    && (i == 0 || !(b[i - 1].is_ascii_alphanumeric() || b[i - 1] == b'_'))
                    && {
                        let mut j = i + 1;
                        while b.get(j) == Some(&b'#') {
                            j += 1;
                        }
                        b.get(j) == Some(&b'"')
                    }
                {
                    // Raw string r"..." or r#"..."#.
                    let mut hashes = 0;
                    i += 1;
                    while b[i] == b'#' {
                        hashes += 1;
                        i += 1;
                    }
                    i += 1;
                    while i < b.len()
                        && !(b[i] == b'"' && b[i + 1..].starts_with(&b"#".repeat(hashes)))
                    {
                        i += 1;
                    }
                    i += 1 + hashes;
                    out.push(' ');
                } else if b[i] == b'"' {
                    i += 1;
                    while i < b.len() && b[i] != b'"' {
                        i += if b[i] == b'\\' { 2 } else { 1 };
                    }
                    i += 1;
                    out.push(' ');
                } else {
                    out.push(b[i] as char);
                    i += 1;
                }
            }
            out
        }
        // A call is the name followed by `(`, with any whitespace between, and
        // not a definition (`fn name`).
        fn calls_repack_with_bases(text: &str) -> bool {
            let code = code_only(text);
            code.match_indices("repack_with_bases").any(|(i, name)| {
                let after = code[i + name.len()..].trim_start();
                let before = code[..i].trim_end();
                after.starts_with('(') && !before.ends_with("fn")
            })
        }
        // This file's own production text must be cut at its test module;
        // otherwise the scan would count this test's source as a caller.
        let this = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/commands/gc.rs");
        let whole = std::fs::read_to_string(&this)
            .unwrap()
            .replace("\r\n", "\n");
        assert!(
            whole.contains("#[cfg(test)]\nmod tests"),
            "test-module marker not found in gc.rs"
        );
        assert!(production_text(&this).len() < whole.len());
        // The detector itself: spaced, split and UFCS calls count; text does not.
        assert!(calls_repack_with_bases(
            "odb.repack_with_bases (0, true, &m)"
        ));
        assert!(calls_repack_with_bases(
            "odb\n    .repack_with_bases\n    (0)"
        ));
        assert!(calls_repack_with_bases(
            "ObjectDatabase::repack_with_bases(&odb)"
        ));
        assert!(!calls_repack_with_bases(
            "// odb.repack_with_bases(0)\nlet s = \"x.repack_with_bases(\";"
        ));
        assert!(!calls_repack_with_bases("pub async fn repack_with_bases("));
        // A quote in a char literal or a raw string must not hide a real call.
        assert!(calls_repack_with_bases(
            "let q = '\"'; odb.repack_with_bases(0)"
        ));
        assert!(calls_repack_with_bases(
            "let q = r#\"x\"#; odb.repack_with_bases(0)"
        ));
        assert!(!calls_repack_with_bases(
            "let q = r#\"odb.repack_with_bases(0)\"#;"
        ));
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut callers = Vec::new();
        let mut scanned = Vec::new();
        for krate in std::fs::read_dir(root.join("crates")).unwrap().flatten() {
            let name = krate.file_name().to_string_lossy().into_owned();
            // The versioning crate defines it; its own tests may call it.
            let dirs: &[&str] = if name == "takewhale-versioning" {
                &[]
            } else {
                &["src", "tests", "benches", "examples"]
            };
            scanned.push(name);
            for d in dirs {
                let mut files = Vec::new();
                rs_files(&krate.path().join(d), &mut files);
                for f in files {
                    if calls_repack_with_bases(&production_text(&f)) {
                        let rel = f.strip_prefix(root.join("crates")).unwrap();
                        callers.push(format!(
                            "crates/{}",
                            rel.to_string_lossy().replace('\\', "/")
                        ));
                    }
                }
            }
        }
        // The desktop app (Tauri) is the crate `takewhale-desktop`; there is no
        // separate src-tauri tree, so the loop above covers it.
        assert!(scanned.iter().any(|c| c == "takewhale-desktop"));
        assert_eq!(
            callers,
            ["crates/takewhale-cli/src/commands/gc.rs"],
            "repack_with_bases callers"
        );
        assert!(!GcOptions::default().repack, "repack must be opt-in");
        let auto =
            std::fs::read_to_string(root.join("crates/takewhale-cli/src/auto_gc.rs")).unwrap();
        assert!(!auto.contains("repack"), "auto-gc must not repack");
    }

    #[test]
    fn gc_report_has_repack_fields() {
        let v = serde_json::to_value(GcReport {
            dry_run: false,
            objects_scanned: 0,
            reachable_objects: 0,
            unreachable_objects: 0,
            objects_deleted: 0,
            bytes_reclaimed: 0,
            manifests_deleted: 0,
            chunks_deleted: 0,
            chunk_bytes_reclaimed: 0,
            deltas_deleted: 0,
            delta_bytes_reclaimed: 0,
            packed_objects: 3,
            stored_as_differences: 2,
            pack_bytes: 100,
            pack_bytes_saved: 40,
            loose_objects_removed: 9,
            large_stored_as_differences: 4,
            large_bytes_freed: 5,
            large_kept_remote: 1,
            large_kept_depth: 2,
            large_kept_gain: 3,
            chunk_sweep_skipped: true,
            duration_secs: 0.0,
            errors: vec![],
        })
        .unwrap();
        for k in [
            "packed_objects",
            "stored_as_differences",
            "pack_bytes",
            "pack_bytes_saved",
            "loose_objects_removed",
            "large_stored_as_differences",
            "large_bytes_freed",
            "large_kept_remote",
            "large_kept_depth",
            "large_kept_gain",
        ] {
            assert!(v.get(k).is_some_and(|x| x.is_u64()), "missing {k}");
        }
        assert_eq!(v["chunk_sweep_skipped"], true);
    }

    /// CLI and GUI say the same thing: every word the CLI prints is in the view.
    #[test]
    fn gui_uses_the_same_words() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let file = std::fs::read_to_string(root.join("ui/src/views/MaintenanceView.vue")).unwrap();
        // Only what the page shows: the template, without HTML comments.
        let start = file
            .find(
                "
<template>",
            )
            .expect("template");
        let end = file.rfind("</template>").expect("template end");
        let mut view = file[start..end].to_string();
        while let (Some(a), Some(b)) = (view.find("<!--"), view.find("-->")) {
            view.replace_range(a..b + 3, "");
        }
        for w in [
            words::STORED,
            words::FREED,
            words::KEPT_REMOTE,
            words::KEPT_DEPTH,
            words::KEPT_GAIN,
            words::SKIPPED,
            words::SKIPPED_HELP,
            words::GRACE_HINT,
        ] {
            assert!(view.contains(w), "MaintenanceView.vue lacks: {w}");
        }
    }
}
