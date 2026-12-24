// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

use super::super::repo::{create_storage_backend, find_repo_root};
use anyhow::{Context, Result};
use clap::{Parser, Subcommand};
use console::style;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use takewhale_versioning::{
    CheckoutManager, Commit, FileMode, Index, ObjectDatabase, ObjectType, Oid, RefDatabase,
    SparseFilter, Tree,
};

use super::restore::delete_new_file;
use crate::ignore_rules::IgnoreMatcher;
use crate::output;
use crate::worktree_guard::{Working, hash_file, unreadable_note};

/// `--machine` data for every `stash` subcommand.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export, export_to = "../../../ui/src/api/generated/"))]
pub struct StashReport {
    /// `save`, `apply`, `pop`, `drop`, `clear`, `list` or `show`.
    pub action: String,
    /// Stash entry acted on (`apply`, `pop`, `drop`, `show`).
    #[cfg_attr(test, ts(type = "number | null"))]
    pub index: Option<u64>,
    /// Stash commit; `None` for `list`/`clear`, and for a `save` with nothing to stash.
    pub oid: Option<String>,
    pub message: Option<String>,
    /// `apply`/`pop`: working-tree files updated.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub files_updated: Option<u64>,
    /// `list` (all entries, newest first) and `show` (the one entry).
    pub stashes: Vec<StashEntryReport>,
    /// `save`: the paths that went into the stash, sorted.
    pub paths: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export, export_to = "../../../ui/src/api/generated/"))]
pub struct StashEntryReport {
    #[cfg_attr(test, ts(type = "number"))]
    pub index: u64,
    pub oid: String,
    pub message: String,
    pub branch: Option<String>,
    /// RFC 3339.
    pub timestamp: String,
}

/// `path` is `spec` itself or lies under it (both repo-relative, `/`-separated).
fn selected_by(path: &Path, spec: &str) -> bool {
    let p = path.to_string_lossy().replace('\\', "/");
    p == spec || p.starts_with(&format!("{spec}/"))
}

fn stash_report(action: &str) -> StashReport {
    StashReport {
        action: action.into(),
        index: None,
        oid: None,
        message: None,
        files_updated: None,
        stashes: Vec::new(),
        paths: Vec::new(),
    }
}

fn entry_report(index: usize, e: &StashEntry) -> StashEntryReport {
    StashEntryReport {
        index: index as u64,
        oid: e.commit_oid.clone(),
        message: e.message.clone(),
        branch: e.branch.clone(),
        timestamp: e.timestamp.clone(),
    }
}

/// Path -> (oid, mode), as a version's tree lists them.
type Files = HashMap<PathBuf, (Oid, FileMode)>;

/// `/`-separated, as the tracked sets spell paths.
fn key_of(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}

/// Compares names that differ only in capitals as equal.
fn fold(path: &Path) -> String {
    key_of(path).to_lowercase()
}

/// Delete the files among `paths` that are on disk, with the folders that empties.
fn delete_files(repo_root: &Path, paths: &[&PathBuf]) -> Result<usize> {
    let mut count = 0;
    for path in paths {
        let meta = repo_root.join(path).symlink_metadata();
        if meta.is_ok_and(|m| !m.is_dir()) {
            delete_new_file(repo_root, path)?;
            count += 1;
        }
    }
    Ok(count)
}

fn quiet(flag: bool) -> bool {
    flag || output::machine_mode()
}

/// Stash changes in working directory
#[derive(Parser, Debug)]
pub struct StashCmd {
    #[command(subcommand)]
    pub command: StashSubcommand,
}

#[derive(Subcommand, Debug)]
pub enum StashSubcommand {
    /// Save changes to stash, optionally only for the given paths
    Push(PushOpts),

    /// Save changes to stash
    Save(SaveOpts),

    /// Apply stashed changes
    Apply(ApplyOpts),

    /// List stashed changes
    List(ListOpts),

    /// Show stash contents
    Show(ShowOpts),

    /// Remove a stash entry
    Drop(DropOpts),

    /// Apply and remove stash entry
    Pop(PopOpts),

    /// Clear all stashes
    Clear(ClearOpts),
}

/// `stash push`: git's shape, where every positional is a path.
#[derive(Parser, Debug)]
pub struct PushOpts {
    /// Stash message
    #[arg(short = 'm', long = "message", value_name = "MESSAGE")]
    pub message: Option<String>,

    /// Accepted for compatibility. New files are always stashed, with or without it
    #[arg(short = 'u', long)]
    pub include_untracked: bool,

    /// Stash only these paths (files or directories); everything else is left alone
    #[arg(value_name = "PATHS")]
    pub paths: Vec<PathBuf>,

    /// Quiet mode
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Parser, Debug)]
pub struct SaveOpts {
    /// Stash message (flag form, e.g. -m "WIP")
    #[arg(short = 'm', long = "message", value_name = "MESSAGE")]
    pub message_flag: Option<String>,

    /// Stash message (positional, for git-compatible `stash save "msg"`)
    #[arg(value_name = "MESSAGE")]
    pub message_positional: Option<String>,

    /// Accepted for compatibility. New files are always stashed, with or without it
    #[arg(short = 'u', long)]
    pub include_untracked: bool,

    /// Stash only these paths (files or directories); everything else is left alone
    #[arg(value_name = "PATHS")]
    pub paths: Vec<PathBuf>,

    /// Quiet mode
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Parser, Debug)]
pub struct ApplyOpts {
    /// Stash index (default: 0)
    #[arg(value_name = "STASH")]
    pub stash: Option<usize>,

    /// Reinstate index changes
    #[arg(long)]
    pub index: bool,

    /// WT-7: overwrite uncommitted changes that differ from the stash.
    /// Without this, `apply` refuses rather than destroying work that exists
    /// nowhere else.
    #[arg(short, long)]
    pub force: bool,

    /// Quiet mode
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Parser, Debug)]
pub struct ListOpts {
    /// Show verbose output
    #[arg(short, long)]
    pub verbose: bool,

    /// Quiet mode
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Parser, Debug)]
pub struct ShowOpts {
    /// Stash index (default: 0)
    #[arg(value_name = "STASH")]
    pub stash: Option<usize>,

    /// Show the stash as a patch. Not supported yet: refused with an error
    #[arg(short = 'p', long)]
    pub patch: bool,
}

#[derive(Parser, Debug)]
pub struct DropOpts {
    /// Stash index (default: 0)
    #[arg(value_name = "STASH")]
    pub stash: Option<usize>,

    /// Quiet mode
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Parser, Debug)]
pub struct PopOpts {
    /// Stash index (default: 0)
    #[arg(value_name = "STASH")]
    pub stash: Option<usize>,

    /// Reinstate index changes
    #[arg(long)]
    pub index: bool,

    /// WT-7: overwrite uncommitted changes that differ from the stash.
    /// `pop` is apply-then-drop, so an unguarded clobber loses both the
    /// working edit and the stash entry that could have restored it.
    #[arg(short, long)]
    pub force: bool,

    /// Quiet mode
    #[arg(short, long)]
    pub quiet: bool,
}

#[derive(Parser, Debug)]
pub struct ClearOpts {
    /// Skip the confirmation
    #[arg(short, long)]
    pub yes: bool,
}

/// Content hash of a worktree file; files at or above the streaming threshold
/// are hashed in constant memory (same split as `add`/`status`).
fn hash_worktree_file(path: &Path) -> Option<Oid> {
    match hash_file(path) {
        Working::Is(oid, _) => Some(oid),
        Working::Missing | Working::Unreadable => None,
    }
}

impl StashCmd {
    pub async fn execute(&self) -> Result<()> {
        match &self.command {
            StashSubcommand::Push(opts) => {
                self.save(&SaveOpts {
                    message_flag: opts.message.clone(),
                    message_positional: None,
                    include_untracked: opts.include_untracked,
                    paths: opts.paths.clone(),
                    quiet: opts.quiet,
                })
                .await
            }
            StashSubcommand::Save(opts) => self.save(opts).await,
            StashSubcommand::Apply(opts) => self.apply(opts).await,
            StashSubcommand::List(opts) => self.list(opts).await,
            StashSubcommand::Show(opts) => self.show(opts).await,
            StashSubcommand::Drop(opts) => self.drop(opts).await,
            StashSubcommand::Pop(opts) => self.pop(opts).await,
            StashSubcommand::Clear(opts) => self.clear(opts).await,
        }
    }

    async fn save(&self, opts: &SaveOpts) -> Result<()> {
        let repo_root = find_repo_root()?;
        let takewhale_dir = repo_root.join(".takewhale");
        let storage = create_storage_backend(&repo_root).await?;
        let odb = ObjectDatabase::with_smart_compression(storage.clone(), 1000);
        let refdb = RefDatabase::new(&takewhale_dir);

        // Load index (staged changes)
        let index = Index::load(&repo_root)?;

        // Get current HEAD
        let current_oid = refdb
            .resolve("HEAD")
            .await
            .context("Failed to resolve HEAD")?;

        crate::repo::ensure_no_unsafe_paths(&odb, &repo_root, &[current_oid]).await?;

        // Load HEAD commit tree to detect working-tree modifications
        let head_data = odb
            .read(&current_oid)
            .await
            .context("Failed to read HEAD commit")?;
        let head_commit =
            Commit::deserialize(&head_data).context("Failed to deserialize HEAD commit")?;
        let tree_data = odb
            .read(&head_commit.tree)
            .await
            .context("Failed to read HEAD tree")?;
        let head_tree = Tree::deserialize(&tree_data).context("Failed to deserialize HEAD tree")?;

        // Build HEAD file map (path -> oid)
        let mut head_files: HashMap<PathBuf, Oid> = HashMap::new();
        let mut head_modes: HashMap<PathBuf, takewhale_versioning::FileMode> = HashMap::new();
        for entry in head_tree.iter() {
            head_files.insert(PathBuf::from(&entry.name), entry.oid);
            head_modes.insert(PathBuf::from(&entry.name), entry.mode);
        }

        // `stash push <paths>`: only these (files or directories) are stashed.
        let specs: Vec<String> = opts
            .paths
            .iter()
            .map(|p| {
                p.to_string_lossy()
                    .replace('\\', "/")
                    .trim_start_matches("./")
                    .trim_end_matches('/')
                    .to_string()
            })
            .collect();
        let whole_tree = specs.is_empty() || specs.iter().any(|s| s.is_empty() || s == ".");
        let selected = |p: &Path| {
            whole_tree || {
                let p = p.to_string_lossy().replace('\\', "/");
                specs
                    .iter()
                    .any(|s| p == *s || p.starts_with(&format!("{s}/")))
            }
        };

        let ignore = IgnoreMatcher::new(&repo_root)?;
        let sparse = SparseFilter::load(&repo_root)?;

        // Scan working directory for modifications against HEAD
        let working_files = self.scan_working_directory(&repo_root)?;
        let mut working_tree_changes: Vec<(PathBuf, Oid)> = Vec::new();
        // Selected files that cannot be read: left on disk, and named at the end.
        let mut unreadable: Vec<PathBuf> = Vec::new();

        for (path, head_oid) in &head_files {
            if !working_files.contains(path) {
                continue; // Deleted file — collected below
            }
            let full_path = repo_root.join(path);
            match hash_file(&full_path) {
                Working::Is(oid, _) if oid != *head_oid => {
                    working_tree_changes.push((path.clone(), oid));
                }
                Working::Unreadable if sparse.is_included(path) => unreadable.push(path.clone()),
                _ => {}
            }
        }

        // Untracked/new files are captured by default (DES-3): the cleanup
        // below takes them off disk. `-u` is accepted for git-compatible parsing.
        let mut untracked_changes: Vec<(PathBuf, Oid)> = Vec::new();
        for path in &working_files {
            // An ignored file is not saved, so it must also stay on disk.
            if head_files.contains_key(path)
                || index.contains(path)
                || ignore.is_ignored(path, false)
            {
                continue;
            }
            // Behind a link: a whole-tree stash leaves those alone. Named
            // paths are kept here so that the link check below refuses them.
            if whole_tree
                && path
                    .ancestors()
                    .skip(1)
                    .any(|a| !a.as_os_str().is_empty() && repo_root.join(a).is_symlink())
            {
                continue;
            }
            let full_path = repo_root.join(path);
            match hash_file(&full_path) {
                Working::Is(oid, _) => untracked_changes.push((path.clone(), oid)),
                Working::Unreadable => unreadable.push(path.clone()),
                Working::Missing => {}
            }
        }

        // A path that names nothing takewhale knows is a typo, not "no changes".
        if !whole_tree {
            for s in &specs {
                let known = head_files.keys().any(|p| selected_by(p, s))
                    || working_files.iter().any(|p| selected_by(p, s))
                    || index.entries().any(|e| selected_by(&e.path, s));
                if !known {
                    return Err(output::CodedError::new(
                        "invalid_args",
                        format!("pathspec '{s}' did not match any file known to takewhale"),
                    )
                    .into());
                }
            }
        }
        working_tree_changes.retain(|(p, _)| selected(p));
        untracked_changes.retain(|(p, _)| selected(p));
        let staged: Vec<&takewhale_versioning::IndexEntry> =
            index.entries().filter(|e| selected(&e.path)).collect();

        // A file edited after it was staged: the cleanup takes the bytes on
        // disk, so those are saved. The staged version is kept beside them.
        let mut edited: Vec<&takewhale_versioning::IndexEntry> = Vec::new();
        for entry in &staged {
            let path = PathBuf::from(key_of(&entry.path));
            match hash_file(&repo_root.join(&entry.path)) {
                Working::Is(oid, _) if oid != entry.oid => {
                    if !head_files.contains_key(&path) {
                        untracked_changes.push((path, oid));
                    }
                    edited.push(entry);
                }
                // Only the staged version can be saved.
                Working::Unreadable => unreadable.push(path),
                _ => {}
            }
        }

        // New names, to tell a rename of capitals only: where the file system
        // ignores case, the old name still "exists" then.
        let new_names: HashSet<String> = untracked_changes
            .iter()
            .map(|(p, _)| p.as_path())
            .chain(staged.iter().map(|e| e.path.as_path()))
            .filter(|p| !head_files.contains_key(*p))
            .map(fold)
            .collect();

        // Staged as deleted, or gone from disk. A file that the sparse filter
        // hides is absent on purpose, not deleted.
        let deleted: HashSet<PathBuf> = head_files
            .iter()
            .filter(|(path, head_oid)| {
                if !selected(path) || index.contains(path) {
                    return false;
                }
                if !working_files.contains(*path) && new_names.contains(&fold(path)) {
                    return true;
                }
                let full = repo_root.join(path);
                if index.is_deleted(path) {
                    // Written again with other content: save that instead.
                    hash_worktree_file(&full).is_none_or(|oid| oid == **head_oid)
                } else {
                    sparse.is_included(path) && full.symlink_metadata().map_or(true, |m| m.is_dir())
                }
            })
            .map(|(path, _)| path.clone())
            .collect();

        unreadable.retain(|p| selected(p));
        unreadable.sort();
        unreadable.dedup();
        // A staged file's staged version is saved; only the disk is not.
        let (partly, unreadable): (Vec<PathBuf>, Vec<PathBuf>) =
            unreadable.into_iter().partition(|p| index.contains(p));
        let warn_unreadable = || {
            for (paths, what) in [
                (&unreadable, "not stashed"),
                (&partly, "only the staged version was stashed"),
            ] {
                if !paths.is_empty() {
                    let names: Vec<String> = paths.iter().map(|p| key_of(p)).collect();
                    output::warning(&format!(
                        "Could not be read, so {what}: {}",
                        names.join(", ")
                    ));
                }
            }
        };

        // BUG-3 fix: Check index, working-tree changes, AND untracked files
        if staged.is_empty()
            && working_tree_changes.is_empty()
            && untracked_changes.is_empty()
            && deleted.is_empty()
        {
            if !quiet(opts.quiet) {
                println!("{} No changes to stash", style("ℹ").blue());
            }
            warn_unreadable();
            if output::machine_mode() {
                return output::emit_ok(&stash_report("save"));
            }
            return Ok(());
        }

        // What went into the stash, for the report and for the cleanup.
        let mut stashed: Vec<PathBuf> = working_tree_changes
            .iter()
            .map(|(p, _)| p.clone())
            .chain(untracked_changes.iter().map(|(p, _)| p.clone()))
            .chain(
                staged
                    .iter()
                    .map(|e| PathBuf::from(e.path.to_string_lossy().replace('\\', "/"))),
            )
            .chain(deleted.iter().cloned())
            .collect();
        stashed.sort();
        stashed.dedup();

        // The cleanup must not write or delete through a link that no version
        // created.
        CheckoutManager::new(&odb, &repo_root).refuse_deletes_through_links(
            stashed.iter().map(PathBuf::as_path),
            &head_files.keys().map(|p| key_of(p)).collect(),
        )?;

        // Build stash tree: start from HEAD tree as base, then overlay modifications
        let mut tree = takewhale_versioning::Tree::new();

        // 1. Start with all HEAD tree entries as base
        for entry in head_tree.iter() {
            if deleted.contains(Path::new(&entry.name)) {
                continue;
            }
            tree.add_entry(takewhale_versioning::TreeEntry::new(
                entry.name.clone(),
                entry.mode,
                entry.oid,
            ));
        }

        // 2. Override with working-tree modifications and untracked files
        //    (write blobs to ODB). Shared `chunks.lock` while chunks are
        //    reused and manifests written.
        let chunks_lock = crate::chunks_lock::shared(&repo_root).await?;
        for (path, content_oid) in working_tree_changes.iter().chain(untracked_changes.iter()) {
            let full_path = repo_root.join(path);
            // Large files are chunked straight from disk (same threshold as `add`).
            let large = std::fs::metadata(&full_path)
                .is_ok_and(|m| m.len() >= super::utils::STREAMING_THRESHOLD);
            if large {
                let filename = full_path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                let blob_oid = odb
                    .write_chunked_from_file(&full_path, filename, None, Some(*content_oid))
                    .await
                    .context(format!("Failed to write blob for {}", path.display()))?;
                tree.add_entry(takewhale_versioning::TreeEntry::new(
                    path.to_string_lossy().to_string(),
                    takewhale_versioning::FileMode::Regular,
                    blob_oid,
                ));
            } else {
                // Fail here: the cleanup removes every path in `stashed`.
                let content = std::fs::read(&full_path)
                    .context(format!("Failed to read {}", path.display()))?;
                let blob_oid = odb
                    .write(ObjectType::Blob, &content)
                    .await
                    .context(format!("Failed to write blob for {}", path.display()))?;
                tree.add_entry(takewhale_versioning::TreeEntry::new(
                    path.to_string_lossy().to_string(),
                    takewhale_versioning::FileMode::Regular,
                    blob_oid,
                ));
            }
        }
        drop(chunks_lock);

        // 3. Override with index entries (staged changes take priority)
        let mut staged_versions = takewhale_versioning::Tree::new();
        for entry in &staged {
            let version = takewhale_versioning::TreeEntry::new(
                entry.path.to_string_lossy().to_string(),
                takewhale_versioning::FileMode::Regular,
                entry.oid,
            );
            if edited.iter().any(|e| e.path == entry.path) {
                staged_versions.add_entry(version);
            } else {
                tree.add_entry(version);
            }
        }

        let tree_oid = tree.write(&odb).await?;

        // Create stash commit (-m flag takes priority over positional)
        let message = opts
            .message_flag
            .as_deref()
            .or(opts.message_positional.as_deref())
            .unwrap_or("WIP on branch")
            .to_string();

        // Fixed on purpose: stash entries are local scratch, not history.
        let stash_signature = takewhale_versioning::Signature {
            name: "Stash".to_string(),
            email: "stash@takewhale.local".to_string(),
            timestamp: chrono::Utc::now(),
        };

        // As git does: a second parent holds the staged versions that differ
        // from the disk. It also keeps them from `gc`.
        let mut parents = vec![current_oid];
        if !edited.is_empty() {
            let staged_commit = Commit {
                tree: staged_versions.write(&odb).await?,
                parents: vec![current_oid],
                author: stash_signature.clone(),
                committer: stash_signature.clone(),
                message: "staged".to_string(),
            };
            parents.push(staged_commit.write(&odb).await?);
        }

        let commit = Commit {
            tree: tree_oid,
            parents,
            author: stash_signature.clone(),
            committer: stash_signature,
            message: message.clone(),
        };

        let commit_oid = commit.write(&odb).await?;

        // Save stash entry
        let stash_entry = StashEntry {
            commit_oid: commit_oid.to_hex(),
            message: message.clone(),
            timestamp: chrono::Utc::now().to_rfc3339(),
            branch: self.get_current_branch(&refdb).await?,
            staged: staged
                .iter()
                .map(|e| e.path.to_string_lossy().replace('\\', "/"))
                .chain(
                    deleted
                        .iter()
                        .filter(|p| index.is_deleted(p))
                        .map(|p| key_of(p)),
                )
                .collect(),
        };

        self.save_stash_entry(&takewhale_dir, stash_entry)?;

        // Clean working directory
        let mut index = Index::load(&repo_root)?;
        if whole_tree {
            index.clear();
        } else {
            for path in &stashed {
                index.remove_entry(path);
                index.unmark_deleted(path);
            }
        }
        index.save(&repo_root)?;

        // Only a file whose bytes the stash (or HEAD) holds is touched.
        let kept: Vec<&PathBuf> = stashed
            .iter()
            .filter(|path| {
                // The same file as its new name: judged there.
                if deleted.contains(*path) && new_names.contains(&fold(path)) {
                    return false;
                }
                let full = repo_root.join(path);
                if !full.symlink_metadata().is_ok_and(|m| !m.is_dir()) {
                    return false;
                }
                let held = tree.get_entry(&key_of(path)).map(|e| e.oid);
                !hash_worktree_file(&full)
                    .is_some_and(|disk| held == Some(disk) || head_files.get(*path) == Some(&disk))
            })
            .collect();
        let in_the_way = |path: &Path| {
            let path = PathBuf::from(fold(path));
            kept.iter().any(|k| {
                let k = PathBuf::from(fold(k));
                path.starts_with(&k) || k.starts_with(&path)
            })
        };

        // Only the stashed paths go back to HEAD; every other file stays.
        // New files first (they exist only in the stash now): one may stand
        // where a HEAD file or folder goes back.
        let new_files: Vec<&PathBuf> = stashed
            .iter()
            .filter(|p| !head_files.contains_key(*p) && !kept.contains(p))
            .collect();
        delete_files(&repo_root, &new_files)?;
        let checkout_mgr = CheckoutManager::new(&odb, &repo_root)
            .with_tracked_paths(head_files.keys().chain(&stashed).cloned());
        for path in &stashed {
            if let (Some(oid), Some(mode)) = (head_files.get(path), head_modes.get(path))
                && (sparse.is_included(path) || repo_root.join(path).exists())
                && !in_the_way(path)
            {
                checkout_mgr.materialize_file(path, oid, *mode).await?;
            }
        }
        // An unreadable file is kept too, but has its own warning.
        let names: Vec<String> = kept
            .iter()
            .filter(|p| !unreadable.contains(p) && !partly.contains(p))
            .map(|p| key_of(p))
            .collect();
        if !names.is_empty() {
            output::warning(&format!(
                "Left in place, changed while stashing: {}",
                names.join(", ")
            ));
        }
        warn_unreadable();

        if !quiet(opts.quiet) {
            println!(
                "{} Saved working directory and index state",
                style("✓").green()
            );
            println!("  WIP on: {}", message);
        }

        if output::machine_mode() {
            return output::emit_ok(&StashReport {
                index: Some(0),
                oid: Some(commit_oid.to_hex()),
                message: Some(message),
                paths: stashed
                    .iter()
                    .map(|p| p.to_string_lossy().replace('\\', "/"))
                    .collect(),
                ..stash_report("save")
            });
        }

        Ok(())
    }

    async fn apply(&self, opts: &ApplyOpts) -> Result<()> {
        let (index, files_updated, entry) = self.apply_inner(opts).await?;
        if output::machine_mode() {
            return output::emit_ok(&StashReport {
                index: Some(index as u64),
                oid: Some(entry.commit_oid),
                message: Some(entry.message),
                files_updated: Some(files_updated as u64),
                ..stash_report("apply")
            });
        }
        Ok(())
    }

    /// Apply without emitting, so `pop` can report once for apply+drop.
    async fn apply_inner(&self, opts: &ApplyOpts) -> Result<(usize, usize, StashEntry)> {
        let repo_root = find_repo_root()?;
        let takewhale_dir = repo_root.join(".takewhale");
        let storage = create_storage_backend(&repo_root).await?;
        let odb = ObjectDatabase::with_smart_compression(storage.clone(), 1000);

        // Load stash entry
        let stash_index = opts.stash.unwrap_or(0);
        let stash_entry = self.load_stash_entry(&takewhale_dir, stash_index)?;

        let stash_oid = Oid::from_hex(&stash_entry.commit_oid)?;
        // Before any of its paths is read from or written to disk.
        CheckoutManager::new(&odb, &repo_root)
            .check_version(&stash_oid)
            .await?;

        // WT-7: refuse to overwrite divergent uncommitted work.
        //
        // The overlay below writes and deletes unconditionally. If you
        // stashed an edit and then made a *different* edit to the same file,
        // that second edit was silently destroyed — and unlike the stashed
        // version, it existed nowhere else. Stash is supposed to be the safe
        // place to park work, so losing work to it is especially bad.
        //
        // A path is at risk when the working copy differs from BOTH the
        // stashed content (so applying would change it) and from the version
        // the stash was taken on (so it changed since, committed or not).
        let (changed, removed, base) = Self::stash_changes(&repo_root, &odb, &stash_oid).await?;
        let (clobbered, unreadable) = Self::paths_at_risk(&repo_root, &changed, &removed, &base);
        if !clobbered.is_empty() && !opts.force {
            let note = if unreadable.is_empty() {
                String::new()
            } else {
                format!("\n\n{}", unreadable_note(&unreadable))
            };
            let msg = format!(
                "Refusing to apply: {} path(s) changed since the stash was saved and \
                 would be overwritten or deleted:\n  {}\n\
                 Re-run with --force to take the stash version.{note}",
                clobbered.len(),
                clobbered
                    .iter()
                    .map(|p| p.display().to_string())
                    .collect::<Vec<_>>()
                    .join("\n  ")
            );
            return Err(output::CodedError::new("would_overwrite", msg).into());
        }

        let checkout_mgr = CheckoutManager::new(&odb, &repo_root);
        checkout_mgr.refuse_deletes_through_links(
            removed.iter().chain(changed.keys()).map(PathBuf::as_path),
            &base.keys().map(|p| key_of(p)).collect(),
        )?;

        // Apply stash tree on top of current working directory (overlay, not replace).
        // checkout_commit would wipe files not in the stash tree.
        // Only paths the stash changed relative to where it was taken: a
        // partial stash's tree also carries every untouched file at its HEAD
        // content, and writing those back would destroy later edits to them.
        // --index: restage what was staged at save time. A file edited after
        // staging has its staged version in the second parent.
        let mut restage: Vec<(PathBuf, Oid, u32)> = Vec::new();
        if opts.index {
            let mut versions = match Commit::read(&odb, &stash_oid).await?.parents.get(1) {
                Some(commit) => checkout_mgr.tracked_files_at(commit).await?,
                None => Files::new(),
            };
            let staged: HashSet<PathBuf> = stash_entry.staged.iter().map(PathBuf::from).collect();
            for (path, version) in &changed {
                if staged.contains(path) {
                    versions.entry(path.clone()).or_insert(*version);
                }
            }
            restage = versions
                .into_iter()
                .map(|(p, (oid, mode))| (p, oid, mode.as_u32()))
                .collect();
        }

        // A rename of capitals only is a rename: without case, deleting the old
        // name would delete the new file.
        let targets: HashSet<PathBuf> = changed.keys().cloned().collect();
        let renamed = checkout_mgr.move_case_twins(&removed, &targets)?;
        // Write first and delete afterwards, except where a deletion makes room
        // (a file becomes a folder, or the reverse).
        let new_files: HashSet<String> = changed.keys().map(|p| fold(p)).collect();
        let new_folders: HashSet<String> = changed
            .keys()
            .flat_map(|p| p.ancestors().skip(1))
            .map(fold)
            .collect();
        let (before, after): (Vec<&PathBuf>, Vec<&PathBuf>) = removed
            .iter()
            .filter(|p| !renamed.contains(p))
            .partition(|p| {
                new_folders.contains(&fold(p))
                    || p.ancestors().skip(1).any(|a| new_files.contains(&fold(a)))
            });
        let mut deleted = delete_files(&repo_root, &before)?;
        let written = checkout_mgr
            .write_entries(
                changed
                    .into_iter()
                    .map(|(path, (oid, mode))| (path, oid, mode))
                    .collect(),
            )
            .await?;
        deleted += delete_files(&repo_root, &after)?;
        let files_updated = written + deleted;
        let unstage: Vec<&PathBuf> = removed
            .iter()
            .filter(|p| opts.index && stash_entry.staged.contains(&key_of(p)))
            .collect();
        if !restage.is_empty() || !unstage.is_empty() {
            let mut index = Index::load(&repo_root)?;
            for path in unstage {
                index.mark_deleted(path.clone());
            }
            for (path, oid, mode) in restage {
                index.add_entry(takewhale_versioning::IndexEntry::new(
                    path, oid, mode, 0, None,
                ));
            }
            index.save(&repo_root)?;
        }

        if !quiet(opts.quiet) {
            println!("{} Applied stash entry {}", style("✓").green(), stash_index);
            if files_updated > 0 {
                println!("  Updated {} file(s)", files_updated);
            }
        }

        Ok((stash_index, files_updated as usize, stash_entry))
    }

    /// What the stash changed: the files whose content differs from the commit
    /// it was taken on, the files it deleted, and that commit's files.
    async fn stash_changes(
        repo_root: &Path,
        odb: &ObjectDatabase,
        stash_oid: &Oid,
    ) -> Result<(Files, Vec<PathBuf>, Files)> {
        let mgr = CheckoutManager::new(odb, repo_root);
        let mut files = mgr.tracked_files_at(stash_oid).await?;
        let stash_commit = Commit::read(odb, stash_oid).await?;
        let mut base = Files::new();
        if let Some(parent) = stash_commit.parents.first() {
            // Its paths are deleted from disk, so they are checked too.
            mgr.check_version(parent).await?;
            base = mgr.tracked_files_at(parent).await?;
        }
        let removed = base
            .keys()
            .filter(|path| !files.contains_key(*path))
            .cloned()
            .collect();
        files.retain(|path, (oid, _)| base.get(path).map(|(o, _)| o) != Some(oid));
        Ok((files, removed, base))
    }

    /// WT-7: stashed paths whose working copy holds work that applying would
    /// destroy.
    ///
    /// At risk means the working file differs from BOTH:
    ///   - the stashed content (so applying would actually change it), and
    ///   - the version the stash was taken on (so it changed since).
    ///
    /// Compares content hashes rather than scanning for text markers, so it
    /// behaves identically for media and binary assets.
    fn paths_at_risk(
        repo_root: &Path,
        changed: &Files,
        removed: &[PathBuf],
        base: &Files,
    ) -> (Vec<PathBuf>, Vec<PathBuf>) {
        let mut unreadable = Vec::new();
        let mut at_risk: Vec<PathBuf> = changed
            .iter()
            .map(|(path, (oid, _))| (path, Some(*oid)))
            .chain(removed.iter().map(|path| (path, None)))
            .filter(|(path, stashed)| {
                // nosemgrep: rust.actix.path-traversal.tainted-path.tainted-path -- read-only probe of local worktree
                // Absent: there is nothing to lose.
                match hash_file(&repo_root.join(path)) {
                    Working::Missing => false,
                    Working::Unreadable => {
                        unreadable.push((*path).clone());
                        true
                    }
                    Working::Is(working, _) => {
                        Some(working) != *stashed
                            && base.get(*path).map(|(o, _)| *o) != Some(working)
                            // The same file under its old capitals.
                            && !base
                                .iter()
                                .any(|(b, (o, _))| *o == working && fold(b) == fold(path))
                    }
                }
            })
            .map(|(path, _)| path.clone())
            .collect();
        at_risk.sort();
        unreadable.sort();
        (at_risk, unreadable)
    }

    async fn list(&self, opts: &ListOpts) -> Result<()> {
        let repo_root = find_repo_root()?;
        let takewhale_dir = repo_root.join(".takewhale");

        let stash_list = self.load_all_stashes(&takewhale_dir)?;

        if output::machine_mode() {
            return output::emit_ok(&StashReport {
                stashes: stash_list
                    .iter()
                    .enumerate()
                    .map(|(i, e)| entry_report(i, e))
                    .collect(),
                ..stash_report("list")
            });
        }

        if stash_list.is_empty() {
            if !opts.quiet {
                println!("No stashes found");
            }
            return Ok(());
        }

        for (index, entry) in stash_list.iter().enumerate() {
            if opts.verbose {
                println!(
                    "{}: {} on {}",
                    style(format!("stash@{{{}}}", index)).yellow(),
                    style(&entry.message).green(),
                    style(&entry.branch.as_deref().unwrap_or("unknown")).cyan()
                );
                println!("  Commit: {}", entry.commit_oid);
                println!("  Date: {}", entry.timestamp);
                println!();
            } else {
                println!(
                    "{}: {}",
                    style(format!("stash@{{{}}}", index)).yellow(),
                    entry.message
                );
            }
        }

        Ok(())
    }

    async fn show(&self, opts: &ShowOpts) -> Result<()> {
        // Refuse rather than print a "coming soon" note and exit 0.
        if opts.patch {
            anyhow::bail!("stash show --patch is not supported yet");
        }
        let repo_root = find_repo_root()?;
        let takewhale_dir = repo_root.join(".takewhale");

        let stash_index = opts.stash.unwrap_or(0);
        let stash_entry = self.load_stash_entry(&takewhale_dir, stash_index)?;

        if output::machine_mode() {
            return output::emit_ok(&StashReport {
                index: Some(stash_index as u64),
                oid: Some(stash_entry.commit_oid.clone()),
                message: Some(stash_entry.message.clone()),
                stashes: vec![entry_report(stash_index, &stash_entry)],
                ..stash_report("show")
            });
        }

        println!(
            "{}",
            style(format!("stash@{{{}}}", stash_index)).yellow().bold()
        );
        println!("Message:  {}", stash_entry.message);
        println!(
            "Branch:   {}",
            stash_entry.branch.as_deref().unwrap_or("unknown")
        );
        println!(
            "Commit:   {}",
            output::short_id(&stash_entry.commit_oid, false)
        );
        println!("Date:     {}", stash_entry.timestamp);

        Ok(())
    }

    async fn drop(&self, opts: &DropOpts) -> Result<()> {
        let (index, removed) = self.drop_inner(opts).await?;
        if output::machine_mode() {
            return output::emit_ok(&StashReport {
                index: Some(index as u64),
                oid: Some(removed.commit_oid),
                message: Some(removed.message),
                ..stash_report("drop")
            });
        }
        Ok(())
    }

    /// Drop without emitting, so `pop` can report once for apply+drop.
    async fn drop_inner(&self, opts: &DropOpts) -> Result<(usize, StashEntry)> {
        let repo_root = find_repo_root()?;
        let takewhale_dir = repo_root.join(".takewhale");

        let stash_index = opts.stash.unwrap_or(0);

        // Load all stashes
        let mut stash_list = self.load_all_stashes(&takewhale_dir)?;

        if stash_index >= stash_list.len() {
            anyhow::bail!("Stash entry {} not found", stash_index);
        }

        // Remove stash entry
        let removed = stash_list.remove(stash_index);

        // Save updated list
        self.save_all_stashes(&takewhale_dir, &stash_list)?;

        if !quiet(opts.quiet) {
            println!(
                "{} Dropped stash@{{{}}} ({})",
                style("✓").green(),
                stash_index,
                removed.message
            );
        }

        Ok((stash_index, removed))
    }

    async fn pop(&self, opts: &PopOpts) -> Result<()> {
        let _repo_root = find_repo_root()?;

        // Apply stash
        let apply_opts = ApplyOpts {
            stash: opts.stash,
            index: opts.index,
            force: opts.force,
            quiet: opts.quiet,
        };
        let (index, files_updated, entry) = self.apply_inner(&apply_opts).await?;

        // Drop stash after successful apply
        let drop_opts = DropOpts {
            stash: opts.stash,
            quiet: opts.quiet,
        };
        self.drop_inner(&drop_opts).await?;

        if output::machine_mode() {
            return output::emit_ok(&StashReport {
                index: Some(index as u64),
                oid: Some(entry.commit_oid),
                message: Some(entry.message),
                files_updated: Some(files_updated as u64),
                ..stash_report("pop")
            });
        }

        Ok(())
    }

    async fn clear(&self, opts: &ClearOpts) -> Result<()> {
        let repo_root = find_repo_root()?;
        let takewhale_dir = repo_root.join(".takewhale");

        if !opts.yes {
            // Prompt for confirmation; off a terminal, refuse and name --yes
            use dialoguer::Confirm;
            crate::output::ensure_interactive("stash clear confirmation")?;
            if !crate::output::can_prompt() {
                anyhow::bail!(
                    "not a terminal. Use 'takewhale stash clear --yes' to clear without confirmation."
                );
            }
            let confirmed = Confirm::new()
                .with_prompt("Clear all stash entries?")
                .default(false)
                .interact()?;

            if !confirmed {
                println!("Cancelled");
                return Ok(());
            }
        }

        // Clear stash list. A list that cannot be read is not overwritten.
        self.load_all_stashes(&takewhale_dir)?;
        let stash_path = takewhale_dir.join("STASH_LIST");
        if stash_path.exists() {
            std::fs::remove_file(&stash_path)?;
        }

        if output::machine_mode() {
            return output::emit_ok(&stash_report("clear"));
        }
        println!("{} Cleared all stash entries", style("✓").green());

        Ok(())
    }

    async fn get_current_branch(&self, refdb: &RefDatabase) -> Result<Option<String>> {
        let head = refdb.read("HEAD").await?;
        Ok(head
            .target
            .map(|t| t.strip_prefix("refs/heads/").unwrap_or(&t).to_string()))
    }

    fn save_stash_entry(&self, takewhale_dir: &Path, entry: StashEntry) -> Result<()> {
        let mut stash_list = self.load_all_stashes(takewhale_dir)?;
        stash_list.insert(0, entry); // Add to front
        self.save_all_stashes(takewhale_dir, &stash_list)
    }

    fn load_stash_entry(
        &self,
        takewhale_dir: &std::path::Path,
        index: usize,
    ) -> Result<StashEntry> {
        let stash_list = self.load_all_stashes(takewhale_dir)?;

        stash_list
            .get(index)
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("Stash entry {} not found", index))
    }

    fn load_all_stashes(&self, takewhale_dir: &std::path::Path) -> Result<Vec<StashEntry>> {
        let stash_path = takewhale_dir.join("STASH_LIST");

        // nosemgrep: rust.actix.path-traversal.tainted-path.tainted-path -- repo-internal constant path
        let stash_json = match std::fs::read_to_string(&stash_path) {
            Ok(json) => json,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => {
                return Err(e).with_context(|| {
                    format!("Cannot read the stash list {}", stash_path.display())
                });
            }
        };
        serde_json::from_str(&stash_json).with_context(|| {
            format!(
                "The stash list {} is damaged; it was not changed. Repair it, or delete \
                 that file to go on: deleting it drops every stash",
                stash_path.display()
            )
        })
    }

    fn save_all_stashes(
        &self,
        takewhale_dir: &std::path::Path,
        stash_list: &[StashEntry],
    ) -> Result<()> {
        let stash_path = takewhale_dir.join("STASH_LIST");
        let stash_json = serde_json::to_string_pretty(stash_list)?;
        takewhale_versioning::atomic_write::write_atomic(&stash_path, stash_json.as_bytes())?;

        Ok(())
    }

    /// Scan working directory for files (excluding .takewhale)
    fn scan_working_directory(&self, repo_root: &Path) -> Result<HashSet<PathBuf>> {
        let mut files = HashSet::new();
        self.scan_directory_recursive(repo_root, repo_root, &mut files)?;
        Ok(files)
    }

    #[allow(clippy::only_used_in_recursion)]
    fn scan_directory_recursive(
        &self,
        repo_root: &Path,
        current_dir: &Path,
        files: &mut HashSet<PathBuf>,
    ) -> Result<()> {
        // nosemgrep: rust.actix.path-traversal.tainted-path.tainted-path -- local worktree walk
        for entry in std::fs::read_dir(current_dir)? {
            let entry = entry?;
            let path = entry.path();

            // Skip .takewhale directory
            if path.file_name().and_then(|n| n.to_str()) == Some(".takewhale") {
                continue;
            }

            if path.is_file() {
                if let Ok(rel_path) = path.strip_prefix(repo_root) {
                    let normalized = PathBuf::from(rel_path.to_string_lossy().replace('\\', "/"));
                    files.insert(normalized);
                }
            } else if path.is_dir() {
                self.scan_directory_recursive(repo_root, &path, files)?;
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct StashEntry {
    commit_oid: String,
    message: String,
    timestamp: String,
    branch: Option<String>,
    /// Paths that were staged when stashed, so `apply --index` can restage them.
    #[serde(default)]
    staged: Vec<String>,
}

#[cfg(test)]
#[allow(unsafe_code)] // edition-2024: test-only env::set_var/remove_var requires unsafe
mod tests {
    use super::*;
    use crate::commands::utils::test_support::{REPO_ENV_LOCK, init_repo_with_commit};
    use clap::Parser;
    use tempfile::TempDir;

    fn parse(args: &[&str]) -> Result<StashCmd, clap::Error> {
        let mut full = vec!["stash"];
        full.extend_from_slice(args);
        StashCmd::try_parse_from(full)
    }

    #[test]
    fn parse_save_with_message_flag() {
        let cmd = parse(&["save", "-m", "WIP"]).unwrap();
        match cmd.command {
            StashSubcommand::Save(opts) => {
                assert_eq!(opts.message_flag.as_deref(), Some("WIP"));
                assert!(!opts.include_untracked);
            }
            _ => panic!("expected Save"),
        }
    }

    #[test]
    fn parse_push_positionals_are_paths() {
        let cmd = parse(&["push", "-m", "WIP", "a.txt", "dir", "-u"]).unwrap();
        match cmd.command {
            StashSubcommand::Push(opts) => {
                assert_eq!(opts.message.as_deref(), Some("WIP"));
                assert_eq!(opts.paths, [PathBuf::from("a.txt"), PathBuf::from("dir")]);
                assert!(opts.include_untracked);
            }
            _ => panic!("expected Push"),
        }
    }

    #[test]
    fn parse_apply_with_index() {
        let cmd = parse(&["apply", "1", "--index"]).unwrap();
        match cmd.command {
            StashSubcommand::Apply(opts) => {
                assert_eq!(opts.stash, Some(1));
                assert!(opts.index);
            }
            _ => panic!("expected Apply"),
        }
    }

    #[test]
    fn parse_list_verbose() {
        let cmd = parse(&["list", "-v"]).unwrap();
        match cmd.command {
            StashSubcommand::List(opts) => assert!(opts.verbose),
            _ => panic!("expected List"),
        }
    }

    #[test]
    fn parse_drop_and_pop_default_to_no_index() {
        let cmd = parse(&["drop"]).unwrap();
        match cmd.command {
            StashSubcommand::Drop(opts) => assert_eq!(opts.stash, None),
            _ => panic!("expected Drop"),
        }

        let cmd = parse(&["pop", "2"]).unwrap();
        match cmd.command {
            StashSubcommand::Pop(opts) => assert_eq!(opts.stash, Some(2)),
            _ => panic!("expected Pop"),
        }
    }

    #[test]
    fn parse_clear_yes() {
        let cmd = parse(&["clear", "-y"]).unwrap();
        match cmd.command {
            StashSubcommand::Clear(opts) => assert!(opts.yes),
            _ => panic!("expected Clear"),
        }
    }

    #[test]
    fn parse_missing_subcommand_is_error() {
        assert!(parse(&[]).is_err());
    }

    /// Guards `TAKEWHALE_REPO` across the `.await` points in `execute()`
    /// (see `REPO_ENV_LOCK` docs).
    #[allow(clippy::await_holding_lock)]
    async fn execute_in(repo_path: &std::path::Path, cmd: &StashCmd) -> Result<()> {
        let _guard = REPO_ENV_LOCK.lock().unwrap();
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::set_var("TAKEWHALE_REPO", repo_path) };
        let result = cmd.execute().await;
        // FIXME: Audit that the environment access only happens in single-threaded code.
        unsafe { std::env::remove_var("TAKEWHALE_REPO") };
        result
    }

    #[tokio::test]
    async fn execute_no_repo_is_error() {
        let temp = TempDir::new().unwrap();
        let cmd = parse(&["list"]).unwrap();
        let err = execute_in(temp.path(), &cmd).await.unwrap_err();
        assert!(err.to_string().contains("Not a takewhale repository"));
    }

    #[tokio::test]
    async fn list_with_no_stashes_is_ok() {
        let temp = TempDir::new().unwrap();
        init_repo_with_commit(temp.path()).await;

        let cmd = parse(&["list"]).unwrap();
        execute_in(temp.path(), &cmd).await.unwrap();
    }

    #[tokio::test]
    async fn save_with_no_changes_is_ok() {
        let temp = TempDir::new().unwrap();
        init_repo_with_commit(temp.path()).await;

        let cmd = parse(&["save", "-m", "nothing to stash"]).unwrap();
        execute_in(temp.path(), &cmd).await.unwrap();
    }

    #[tokio::test]
    async fn drop_out_of_range_is_error() {
        let temp = TempDir::new().unwrap();
        init_repo_with_commit(temp.path()).await;

        let cmd = parse(&["drop", "0"]).unwrap();
        let err = execute_in(temp.path(), &cmd).await.unwrap_err();
        assert!(err.to_string().contains("Stash entry 0 not found"));
    }

    #[tokio::test]
    async fn apply_out_of_range_is_error() {
        let temp = TempDir::new().unwrap();
        init_repo_with_commit(temp.path()).await;

        let cmd = parse(&["apply", "0"]).unwrap();
        let err = execute_in(temp.path(), &cmd).await.unwrap_err();
        assert!(err.to_string().contains("Stash entry 0 not found"));
    }

    #[tokio::test]
    async fn show_patch_is_refused_not_stubbed() {
        let temp = TempDir::new().unwrap();
        init_repo_with_commit(temp.path()).await;

        let cmd = parse(&["show", "-p"]).unwrap();
        let err = execute_in(temp.path(), &cmd).await.unwrap_err();
        assert!(err.to_string().contains("not supported yet"));
    }

    #[tokio::test]
    async fn show_out_of_range_is_error() {
        let temp = TempDir::new().unwrap();
        init_repo_with_commit(temp.path()).await;

        let cmd = parse(&["show", "0"]).unwrap();
        let err = execute_in(temp.path(), &cmd).await.unwrap_err();
        assert!(err.to_string().contains("Stash entry 0 not found"));
    }

    /// Commit `m.txt`, then stage a modification of it and a new `n.txt`.
    async fn stage_modified_and_new(root: &Path) {
        use takewhale_versioning::{FileMode, IndexEntry, Ref, Signature, TreeEntry};
        let storage = create_storage_backend(root).await.unwrap();
        let odb = ObjectDatabase::with_smart_compression(storage, 1000);
        let refdb = RefDatabase::new(root.join(".takewhale"));
        let base = odb.write(ObjectType::Blob, b"one").await.unwrap();
        let mut tree = Tree::new();
        tree.add_entry(TreeEntry::new("m.txt".into(), FileMode::Regular, base));
        let tree_oid = tree.write(&odb).await.unwrap();
        let sig = Signature::now("T".to_string(), "t@example.com".to_string());
        let parent = refdb.resolve("refs/heads/main").await.unwrap();
        let mut commit = Commit::new(tree_oid, sig.clone(), sig, "add m".to_string());
        commit.parents = vec![parent];
        let oid = commit.write(&odb).await.unwrap();
        refdb
            .write(&Ref::new_direct("refs/heads/main".to_string(), oid))
            .await
            .unwrap();
        std::fs::write(root.join("m.txt"), "two").unwrap();
        std::fs::write(root.join("n.txt"), "new").unwrap();
        let mut index = Index::new();
        for (name, body) in [("m.txt", "two"), ("n.txt", "new")] {
            let blob = odb.write(ObjectType::Blob, body.as_bytes()).await.unwrap();
            index.add_entry(IndexEntry::new(
                PathBuf::from(name),
                blob,
                0o100644,
                3,
                None,
            ));
        }
        index.save(root).unwrap();
    }

    fn staged_paths(root: &Path) -> Vec<String> {
        let mut v: Vec<String> = Index::load(root)
            .unwrap()
            .entries()
            .map(|e| e.path.to_string_lossy().into_owned())
            .collect();
        v.sort();
        v
    }

    #[tokio::test]
    async fn apply_and_pop_index_restage_only_with_flag() {
        for sub in ["apply", "pop"] {
            for with_index in [true, false] {
                let temp = TempDir::new().unwrap();
                init_repo_with_commit(temp.path()).await;
                stage_modified_and_new(temp.path()).await;
                execute_in(temp.path(), &parse(&["save", "-m", "s"]).unwrap())
                    .await
                    .unwrap();
                assert!(staged_paths(temp.path()).is_empty());

                let mut args = vec![sub];
                if with_index {
                    args.push("--index");
                }
                execute_in(temp.path(), &parse(&args).unwrap())
                    .await
                    .unwrap();
                let want: Vec<String> = if with_index {
                    vec!["m.txt".into(), "n.txt".into()]
                } else {
                    vec![]
                };
                assert_eq!(staged_paths(temp.path()), want, "{sub} index={with_index}");
                assert_eq!(
                    std::fs::read_to_string(temp.path().join("m.txt")).unwrap(),
                    "two"
                );
            }
        }
    }

    /// A worktree file at or above the streaming threshold must be chunked
    /// straight from disk. The old path read it whole and stored it with
    /// `odb.write`, which never produces a manifest, so `is_chunked` is the
    /// observable difference.
    #[tokio::test]
    async fn save_stores_large_file_chunked() {
        let temp = TempDir::new().unwrap();
        init_repo_with_commit(temp.path()).await;

        let data: Vec<u8> = (0..6 * 1024 * 1024)
            .map(|i| ((i * 7) % 251) as u8)
            .collect();
        std::fs::write(temp.path().join("big.bin"), &data).unwrap();
        let expected = Oid::hash(&data);

        execute_in(temp.path(), &parse(&["save", "-m", "big"]).unwrap())
            .await
            .unwrap();

        let storage = create_storage_backend(temp.path()).await.unwrap();
        let odb = ObjectDatabase::with_smart_compression(storage, 100);
        assert!(
            odb.is_chunked(&expected).await.unwrap(),
            "large stashed file must be stored chunked"
        );
    }
}
