// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! The single working-tree safety check (WT-1/2/3/8).
//!
//! Every command that rewrites the working tree — `reset --hard`, `merge`,
//! `rebase`, `cherry-pick`, `revert`, `sparse-checkout set`, `branch switch` —
//! routes through [`AtRisk::check`] before touching a file, and refuses when
//! uncommitted or untracked work would be destroyed. Previously each command
//! either had no check at all (WT-3) or a top-level-only one (WT-2).
//!
//! Two independent hazards, reported separately because the remedies differ:
//!
//! - **modified** — a file tracked at HEAD whose working-tree content differs.
//!   The checkout would overwrite the edit. Commit or stash.
//! - **untracked collisions** — a file that is not tracked at all but which
//!   the target tree would materialize over. Commit, stash, or delete it.
//!
//! The third hazard, deletion of *non*-colliding untracked files, is not a
//! refusal: it is prevented at the root by
//! [`CheckoutManager::with_tracked_paths`], fed by [`tracked_paths`].

use crate::ignore_rules::IgnoreMatcher;
use anyhow::Result;
use std::collections::HashSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use takewhale_versioning::{
    CheckoutManager, Commit, FileMode, Index, ObjectDatabase, Oid, Signature, Tree, TreeEntry,
};

/// Working-tree paths a pending checkout would destroy.
#[derive(Debug, Default)]
pub struct AtRisk {
    /// Tracked at HEAD, edited in the working tree.
    pub modified: Vec<PathBuf>,
    /// Untracked, but present in the target tree.
    pub untracked_collisions: Vec<PathBuf>,
    /// Staged new file (absent at HEAD) at a path the target brings with a
    /// different blob. `reset --hard` discards these on purpose, like git.
    pub staged_collisions: Vec<PathBuf>,
    /// Tracked or staged files that exist but cannot be read. They count as
    /// edited; a path here is only a hazard while also listed above.
    pub unreadable: Vec<PathBuf>,
}

impl AtRisk {
    /// Inspect the working tree against `head` (the commit it currently
    /// reflects) and `target` (the commit about to be checked out).
    ///
    /// `head` is `None` on an unborn HEAD — nothing is tracked, so nothing can
    /// be "modified". `target` is `None` when the caller is not checking out a
    /// commit at all (`sparse-checkout set`), which skips collision detection.
    ///
    /// A staged new file edited since it was staged is a collision whenever
    /// `target` has its path, even with exactly the staged content.
    pub async fn check(
        repo_root: &Path,
        odb: &ObjectDatabase,
        head: Option<&Oid>,
        target: Option<&Oid>,
    ) -> Result<Self> {
        Self::run(repo_root, odb, head, target, None, false).await
    }

    /// [`Self::check`] for a command that writes exactly `target`'s tree
    /// (branch switch, bisect, fast-forward, or a merge commit written before
    /// the check). A file already holding the target's bytes, tracked or not,
    /// is then not at risk: the write is identical (a `stash push` before
    /// `bisect reset`, or a checkout that stopped part-way and is run again).
    /// Do not pass one side of a merge, revert or rebase as `target`: they
    /// write a different tree.
    pub async fn check_exact(
        repo_root: &Path,
        odb: &ObjectDatabase,
        head: Option<&Oid>,
        target: Option<&Oid>,
    ) -> Result<Self> {
        Self::run(repo_root, odb, head, target, None, true).await
    }

    /// Like [`Self::check`], but with `base` set only the paths `target`
    /// changes relative to `base` count as collisions. A cherry-pick writes
    /// just the picked version's own change, so an untracked file at any other
    /// path of its tree is not at risk.
    pub async fn check_changed(
        repo_root: &Path,
        odb: &ObjectDatabase,
        head: Option<&Oid>,
        target: Option<&Oid>,
        base: Option<&Oid>,
    ) -> Result<Self> {
        Self::run(repo_root, odb, head, target, base, false).await
    }

    async fn run(
        repo_root: &Path,
        odb: &ObjectDatabase,
        head: Option<&Oid>,
        target: Option<&Oid>,
        base: Option<&Oid>,
        exact: bool,
    ) -> Result<Self> {
        let head_files = match head {
            Some(oid) => {
                CheckoutManager::new(odb, repo_root)
                    .tracked_files_at(oid)
                    .await?
            }
            None => Default::default(),
        };

        // WT-2: `tracked_files_at` flattens the whole tree, subdirectories
        // included — the bug was a top-level-only `tree.iter()`.
        // BUG-039: the stat cache answers for files `status`/`add` already
        // hashed; a miss is hashed once and recorded for the next run.
        use rayon::prelude::*;
        let mut stat = takewhale_versioning::StatCache::load(repo_root);
        let hashed: Vec<_> = head_files
            .par_iter()
            .filter_map(
                |(path, (oid, _))| match working_oid(repo_root, path, &stat) {
                    Working::Missing => None,
                    Working::Unreadable => Some((path.clone(), true, None, None)),
                    Working::Is(w, fresh) => {
                        Some((path.clone(), w != *oid, Some(w), fresh.map(|m| (*m, w))))
                    }
                },
            )
            .collect();
        let mut unreadable: HashSet<PathBuf> = HashSet::new();
        let mut modified: Vec<PathBuf> = Vec::new();
        let mut working: std::collections::HashMap<PathBuf, Oid> = Default::default();
        for (path, differs, w, fresh) in hashed {
            if let Some((meta, oid)) = fresh {
                stat.record(&path.to_string_lossy(), &meta, oid);
            }
            if differs {
                match w {
                    Some(w) => {
                        working.insert(path.clone(), w);
                    }
                    None => {
                        unreadable.insert(path.clone());
                    }
                }
                modified.push(path);
            }
        }
        let _ = stat.save();
        // `exact` only: a file already holding the target's bytes is not at
        // risk, unless a staged blob of its own (neither HEAD's nor the
        // target's) would be orphaned by the index reset.
        if let (Some(target_oid), true, false) = (target, exact, modified.is_empty()) {
            let target_files = CheckoutManager::new(odb, repo_root)
                .tracked_files_at(target_oid)
                .await?;
            let index = Index::load(repo_root)?;
            modified.retain(|p| {
                let t = target_files.get(p).map(|(t, _)| t);
                let staged_only = index.get_entry(p).is_some_and(|e| {
                    Some(&e.oid) != t && Some(&e.oid) != head_files.get(p).map(|(h, _)| h)
                });
                unreadable.contains(p) || t != working.get(p) || staged_only
            });
        }
        modified.sort();

        // C1: a path staged but not committed (absent at HEAD) is invisible to
        // `modified` and `untracked_paths`. If the target brings a different
        // blob for it, the checkout would overwrite the file and the staged
        // blob would be left unreferenced.
        let staged_new: Vec<(PathBuf, Oid)> = Index::load(repo_root)?
            .entries()
            .filter(|e| !head_files.contains_key(&e.path))
            .map(|e| (e.path.clone(), e.oid))
            .collect();

        let (untracked_collisions, staged_collisions) = match target {
            Some(target_oid) => {
                let untracked = untracked_paths(repo_root, &head_files.keys().cloned().collect())?;
                if untracked.is_empty() && staged_new.is_empty() {
                    Default::default()
                } else {
                    let target_files = CheckoutManager::new(odb, repo_root)
                        .tracked_files_at(target_oid)
                        .await?;
                    let base_files = match base {
                        Some(b) => Some(
                            CheckoutManager::new(odb, repo_root)
                                .tracked_files_at(b)
                                .await?,
                        ),
                        None => None,
                    };
                    let changed = |p: &PathBuf, t: &Oid| {
                        base_files
                            .as_ref()
                            .is_none_or(|b| b.get(p).map(|(o, _)| o) != Some(t))
                    };
                    let holds = |p: &PathBuf, oid: &Oid| matches!(working_oid(repo_root, p, &stat), Working::Is(w, _) if w == *oid);
                    let mut hits: Vec<PathBuf> = untracked
                        .into_iter()
                        .filter(|p| {
                            target_files
                                .get(p)
                                .is_some_and(|(t, _)| changed(p, t) && !(exact && holds(p, t)))
                        })
                        .collect();
                    hits.sort();
                    let mut staged_hits: Vec<PathBuf> = staged_new
                        .into_iter()
                        .filter_map(|(p, staged)| {
                            let (t, _) = target_files.get(&p)?;
                            let edited = match working_oid(repo_root, &p, &stat) {
                                Working::Missing => false,
                                Working::Unreadable => {
                                    unreadable.insert(p.clone());
                                    true
                                }
                                Working::Is(w, _) => w != staged,
                            };
                            ((*t != staged || edited) && changed(&p, t)).then_some(p)
                        })
                        .collect();
                    staged_hits.sort();
                    (hits, staged_hits)
                }
            }
            None => Default::default(),
        };

        Ok(Self {
            modified,
            untracked_collisions,
            staged_collisions,
            unreadable: unreadable.into_iter().collect(),
        })
    }

    pub fn is_empty(&self) -> bool {
        self.modified.is_empty()
            && self.untracked_collisions.is_empty()
            && self.staged_collisions.is_empty()
    }

    /// Refuse, naming the paths. `operation` is the user-facing verb phrase,
    /// e.g. `"merge"` or `"branch switch"`.
    pub fn bail(&self, operation: &str) -> anyhow::Error {
        self.bail_with(
            operation,
            &format!("commit your changes or stash them before you {operation}"),
            &format!("move or remove them before you {operation}"),
        )
    }

    /// [`Self::bail`] with the remedy for each hazard spelled out by the caller.
    pub fn bail_with(
        &self,
        operation: &str,
        fix_modified: &str,
        fix_untracked: &str,
    ) -> anyhow::Error {
        let mut msg = String::new();
        if !self.modified.is_empty() {
            let _ = write!(
                msg,
                "Your local changes to the following files would be overwritten by {operation}:\n{}\nPlease {fix_modified}.",
                indent(&self.modified)
            );
        }
        let mut collisions: Vec<PathBuf> = self
            .untracked_collisions
            .iter()
            .chain(&self.staged_collisions)
            .cloned()
            .collect();
        collisions.sort();
        if !collisions.is_empty() {
            if !msg.is_empty() {
                msg.push_str("\n\n");
            }
            let _ = write!(
                msg,
                "These files are not committed (new or staged) and would be overwritten by {operation}:\n{}\nPlease {fix_untracked}.",
                indent(&collisions)
            );
        }
        let mut unread: Vec<PathBuf> = self
            .unreadable
            .iter()
            .filter(|p| self.modified.contains(p) || self.staged_collisions.contains(p))
            .cloned()
            .collect();
        if !unread.is_empty() {
            unread.sort();
            let _ = write!(msg, "\n\n{}", unreadable_note(&unread));
        }
        crate::output::CodedError::new("would_overwrite", msg).into()
    }

    /// Refuse unless clean, in branch-switch words (#217): "overwritten by
    /// switching branches ... before you switch branches".
    pub fn ensure_clean_switch(&self) -> Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        Err(self.bail_with(
            "switching branches",
            "commit your changes, or stash them with `takewhale stash push`, before you switch branches",
            "move or remove them before you switch branches",
        ))
    }

    /// Refuse unless clean (bisect wording: committing is not an exit there).
    pub fn ensure_clean_bisect(&self, operation: &str) -> Result<()> {
        if self.is_empty() {
            return Ok(());
        }
        Err(self.bail_with(
            operation,
            "undo the edits (restore the files) or copy them elsewhere, then run `takewhale bisect reset`",
            "move or remove them, then run `takewhale bisect reset`",
        ))
    }

    /// Refuse unless clean.
    pub fn ensure_clean(&self, operation: &str) -> Result<()> {
        if self.is_empty() {
            Ok(())
        } else {
            Err(self.bail(operation))
        }
    }
}

/// Refuse to START an operation that can stop part-way (non-fast-forward
/// merge, rebase, cherry-pick, revert) while the index differs from `head`.
/// Abort, skip and continue rebuild or clear the index, so a staged change
/// that predates the operation would be deleted or committed into it. Like
/// git, the user commits or unstages first.
pub async fn ensure_index_clean(
    repo_root: &Path,
    odb: &ObjectDatabase,
    head: Option<&Oid>,
    operation: &str,
) -> Result<()> {
    let (head_files, index) = head_and_index(repo_root, odb, head).await?;
    let mut staged: Vec<PathBuf> = staged_entries(&head_files, &index)
        .chain(
            index
                .deleted_paths()
                .filter(|p| head_files.contains_key(*p))
                .cloned(),
        )
        .collect();
    if staged.is_empty() {
        return Ok(());
    }
    staged.sort();
    staged.dedup();
    Err(crate::output::CodedError::new(
        "staged_changes",
        format!(
            "These files have staged changes that are not committed:
{}
Please commit them, or unstage them with `takewhale reset <path>`, before you {operation}.",
            indent(&staged)
        ),
    )
    .into())
}

type HeadFiles = std::collections::HashMap<PathBuf, (Oid, FileMode)>;

async fn head_and_index(
    repo_root: &Path,
    odb: &ObjectDatabase,
    head: Option<&Oid>,
) -> Result<(HeadFiles, Index)> {
    let head_files = match head {
        Some(oid) => {
            CheckoutManager::new(odb, repo_root)
                .tracked_files_at(oid)
                .await?
        }
        None => Default::default(),
    };
    Ok((head_files, Index::load(repo_root)?))
}

/// Index entries that differ from `head`: staged edits and staged new files.
/// An entry equal to HEAD (left behind by `merge --abort`) is not a change.
fn staged_entries<'a>(
    head_files: &'a HeadFiles,
    index: &'a Index,
) -> impl Iterator<Item = PathBuf> + 'a {
    index
        .entries()
        .filter(|e| head_files.get(&e.path).map(|(o, _)| o) != Some(&e.oid))
        .map(|e| e.path.clone())
}

/// Staged edits and staged new files that a hard reset to `target` would
/// throw away (#208). An entry already equal to the target's blob loses
/// nothing; staged deletions are not listed: the reset brings the file back.
pub async fn staged_changes(
    repo_root: &Path,
    odb: &ObjectDatabase,
    head: Option<&Oid>,
    target: &Oid,
) -> Result<Vec<PathBuf>> {
    let (head_files, index) = head_and_index(repo_root, odb, head).await?;
    let target_files = CheckoutManager::new(odb, repo_root)
        .tracked_files_at(target)
        .await?;
    Ok(index
        .entries()
        .filter(|e| {
            let same = |files: &HeadFiles| files.get(&e.path).map(|(o, _)| o) == Some(&e.oid);
            !same(&head_files) && !same(&target_files)
        })
        .map(|e| e.path.clone())
        .collect())
}

/// Paths a checkout is entitled to delete: tracked at `head`.
///
/// A staged new file (index entry absent from `head`) is NOT deletable: like
/// git, every checkout carries it, so neither its bytes nor its index entry
/// are lost. Feeds [`CheckoutManager::with_tracked_paths`] so untracked work
/// survives a working-tree rewrite (WT-1).
pub async fn tracked_paths(
    repo_root: &Path,
    odb: &ObjectDatabase,
    head: Option<&Oid>,
) -> Result<HashSet<PathBuf>> {
    Ok(match head {
        Some(oid) => CheckoutManager::new(odb, repo_root)
            .tracked_files_at(oid)
            .await?
            .into_keys()
            .collect(),
        None => HashSet::new(),
    })
}

/// [`tracked_paths`] plus every index entry: for the destructive paths that
/// discard staged work on purpose (`reset --hard`, abort of a stopped step).
pub async fn tracked_paths_with_staged(
    repo_root: &Path,
    odb: &ObjectDatabase,
    head: Option<&Oid>,
) -> Result<HashSet<PathBuf>> {
    let mut paths = tracked_paths(repo_root, odb, head).await?;
    paths.extend(Index::load(repo_root)?.entries().map(|e| e.path.clone()));
    Ok(paths)
}

/// Stage `merged` on top of `head_tree` (`--no-commit` of cherry-pick/revert),
/// keeping staged new files that are in neither tree — they are carried, not
/// dropped from the index.
pub fn restage_no_commit(repo_root: &Path, head_tree: &Tree, merged: &Tree) -> Result<()> {
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/");
    let old = Index::load(repo_root)?;
    let carried: Vec<_> = old
        .entries()
        .filter(|e| !head_tree.has_entry(&norm(&e.path)) && !merged.has_entry(&norm(&e.path)))
        .cloned()
        .collect();
    let mut index = Index::new();
    takewhale_versioning::stage_tree(&mut index, head_tree, merged);
    for e in carried {
        index.add_entry(e);
    }
    index.save(repo_root)?;
    Ok(())
}

/// Context of a checkout of this version that stopped part-way: the files it
/// did write are the operation's, and [`drop_skipped_step`] puts them back.
#[derive(Debug)]
pub struct HalfWritten(pub Oid);

impl std::fmt::Display for HalfWritten {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("The files were only partly written; `--abort` puts them back")
    }
}

/// Drop a stopped step (`--skip` and `--abort` of revert, cherry-pick,
/// rebase and merge). The working tree holds `current` plus what the step
/// staged; only the paths where that differs from `target` are written, so
/// other tracked files keep the user's edits (J4) and untracked files are
/// kept. Then the index and the merge files are cleared; returns how many
/// merge files were removed. The caller moves the branch, after this.
///
/// `step` lists the paths the stopped step itself changed. Anything else the
/// person added during the stop stays on disk and in the index; if going to
/// `target` would write over such a file, this refuses before any write.
///
/// `also` lists the other versions whose bytes may be on disk: one an
/// interrupted checkout was writing, and the operation's other side (whose
/// cleanly applied files stay on disk after `reset` takes them out of the
/// index). A file holding exactly such bytes is the operation's, not the
/// user's edit.
pub async fn drop_skipped_step(
    repo_root: &Path,
    odb: &ObjectDatabase,
    current: &Oid,
    target: &Oid,
    also: &[Oid],
    step: &HashSet<PathBuf>,
) -> Result<usize> {
    let index = Index::load(repo_root)?;
    let current_tree = Tree::read(odb, &Commit::read(odb, current).await?.tree).await?;
    let target_tree = Tree::read(odb, &Commit::read(odb, target).await?.tree).await?;
    let norm = |p: &Path| p.to_string_lossy().replace('\\', "/");

    let unresolved = index.unresolved_paths();
    let own = |p: &PathBuf| step.contains(p) || unresolved.contains(p);
    let debris = |p: &Path| takewhale_versioning::is_stage_debris_key(&p.to_string_lossy());
    let kept: Vec<_> = index
        .entries()
        .filter(|e| !own(&e.path) && !debris(&e.path))
        .cloned()
        .collect();
    let kept_gone: Vec<PathBuf> = index.deleted_paths().filter(|p| !own(p)).cloned().collect();
    let kept_paths: HashSet<String> = kept
        .iter()
        .map(|e| &e.path)
        .chain(&kept_gone)
        .map(|p| norm(p))
        .collect();

    // A file the person added that the two versions differ on would be
    // overwritten: refuse, unless it already holds `target`'s bytes.
    let stat = takewhale_versioning::StatCache::load(repo_root);
    let mut in_the_way: Vec<&str> = kept_paths
        .iter()
        .map(String::as_str)
        .filter(|name| {
            let after = target_tree.entries.get(*name).map(|e| e.oid);
            current_tree.entries.get(*name).map(|e| e.oid) != after
                && match working_oid(repo_root, Path::new(name), &stat) {
                    Working::Missing => false,
                    Working::Unreadable => true,
                    Working::Is(w, _) => after != Some(w),
                }
        })
        .collect();
    if !in_the_way.is_empty() {
        in_the_way.sort_unstable();
        anyhow::bail!(
            "Going back would write over files you added during the stop: {}. Copy them \
             elsewhere and put each back with `takewhale restore --yes --source {} -- <file>`, \
             then run the command again. Nothing was changed.",
            in_the_way.join(", "),
            current.to_hex()
        );
    }

    // What the step left behind: `current` with its own staged changes on top.
    let mut left = current_tree;
    for p in index.deleted_paths().filter(|p| own(p)) {
        left.remove_entry(&norm(p));
    }
    for e in index.entries().filter(|e| own(&e.path) && !debris(&e.path)) {
        let mode = FileMode::from_u32(e.mode).unwrap_or(FileMode::Regular);
        left.add_entry(TreeEntry::new(norm(&e.path), mode, e.oid));
    }
    for also in also {
        let other = Tree::read(odb, &Commit::read(odb, also).await?.tree).await?;
        for (name, e) in &other.entries {
            if !kept_paths.contains(name)
                && target_tree.entries.get(name).map(|t| t.oid) != Some(e.oid)
                // Unreadable is not known to be the operation's: leave it out.
                && matches!(working_oid(repo_root, Path::new(name), &stat), Working::Is(w, _) if w == e.oid)
            {
                left.add_entry(e.clone());
            }
        }
    }
    // An unresolved path's bytes are the step's whatever its entry says:
    // leaving it out of `left` makes the diff below always rewrite it. One
    // that `target` lacks stays in, so that the diff deletes its file.
    for p in &unresolved {
        if target_tree.has_entry(&norm(p)) {
            left.remove_entry(&norm(p));
        }
    }

    // Differential checkout from that state to `target` touches only the paths
    // that differ (sparse filter and case twins included).
    let sig = || Signature::now("Takewhale".to_string(), "takewhale@local".to_string());
    let left_commit = Commit::with_parents(
        left.write(odb).await?,
        vec![*current],
        sig(),
        sig(),
        "skipped step".to_string(),
    )
    .write(odb)
    .await?;
    CheckoutManager::new(odb, repo_root)
        .checkout_diff(&left_commit, target)
        .await?;

    let mut index = index;
    index.clear();
    for e in kept {
        index.add_entry(e);
    }
    for p in kept_gone {
        index.mark_deleted(p);
    }
    index.save(repo_root)?;
    takewhale_versioning::clear_merge_state(&repo_root.join(".takewhale"))
}

/// Paths that differ between version `from` (nothing, when `None`) and `to`.
pub async fn changed_between(
    repo_root: &Path,
    odb: &ObjectDatabase,
    from: Option<&Oid>,
    to: &Oid,
) -> Result<HashSet<PathBuf>> {
    let checkout = CheckoutManager::new(odb, repo_root);
    let after = checkout.tracked_files_at(to).await?;
    let before = match from {
        Some(from) => checkout.tracked_files_at(from).await?,
        None => Default::default(),
    };
    Ok(after
        .keys()
        .chain(before.keys())
        .filter(|p| after.get(*p) != before.get(*p))
        .cloned()
        .collect())
}

/// Paths `commit` changes compared with its first parent: what a cherry-pick,
/// revert or rebase of it writes.
pub async fn changed_by(
    repo_root: &Path,
    odb: &ObjectDatabase,
    commit: &Oid,
) -> Result<HashSet<PathBuf>> {
    let parent = Commit::read(odb, commit).await?.parents.first().copied();
    changed_between(repo_root, odb, parent.as_ref(), commit).await
}

/// Working-tree files that are neither tracked nor ignored, plus leftover
/// temporary files, which are ignored but must not be written over.
fn untracked_paths(repo_root: &Path, tracked: &HashSet<PathBuf>) -> Result<HashSet<PathBuf>> {
    let index = Index::load(repo_root)?;
    let index_files: HashSet<PathBuf> = index.entries().map(|e| e.path.clone()).collect();

    let mut ignored: HashSet<PathBuf> = HashSet::new();
    let matcher = IgnoreMatcher::new(repo_root).ok();
    // Single status-equivalent scan of the working directory (perf budget).
    let status_cmd = crate::commands::status::StatusCmd {
        tracked: false,
        untracked: false,
        ignored: false,
        short: false,
        porcelain: false,
        branch: false,
        quiet: true,
        verbose: false,
        json: false,
    };
    let working = status_cmd.scan_working_directory(repo_root, &matcher, &mut ignored)?;

    // A leftover temporary file is ignored, but it is still a file on disk:
    // writing a saved file of that name over it must be refused.
    let leftovers = ignored
        .iter()
        .filter(|p| crate::ignore_rules::has_tmp_name(p));
    Ok(working
        .iter()
        .filter(|p| !ignored.contains(*p))
        .chain(leftovers)
        .filter(|p| !tracked.contains(*p) && !index_files.contains(*p))
        .cloned()
        .collect())
}

/// What a refusal says about files it could not read.
pub(crate) fn unreadable_note(paths: &[PathBuf]) -> String {
    format!(
        "These files could not be read, so changes in them cannot be ruled out:\n{}\nClose the program that has them open or check the permission, then try again.",
        indent(paths)
    )
}

/// What is at a tracked path right now.
pub(crate) enum Working {
    /// No file there (absence is not this guard's concern).
    Missing,
    /// A file that cannot be read, so it may hold anything.
    Unreadable,
    /// Its hash, plus the metadata to record when it was not cached.
    Is(Oid, Option<Box<std::fs::Metadata>>),
}

/// Hash a working-tree file the same way `add`/`status` do.
fn working_oid(repo_root: &Path, rel: &Path, stat: &takewhale_versioning::StatCache) -> Working {
    let full_path = repo_root.join(rel);
    // Same lookup `status` makes: symlink_metadata, never the link's target.
    let sym = match std::fs::symlink_metadata(&full_path) {
        Ok(m) => m,
        Err(e) => return failed(e),
    };
    if let Some(oid) = stat.lookup(&rel.to_string_lossy(), &sym) {
        return Working::Is(oid, None);
    }
    match hash_file(&full_path) {
        Working::Is(oid, _) => Working::Is(oid, Some(Box::new(sym))),
        other => other,
    }
}

fn failed(e: std::io::Error) -> Working {
    use std::io::ErrorKind::{NotADirectory, NotFound};
    match e.kind() {
        NotFound | NotADirectory => Working::Missing,
        _ => Working::Unreadable,
    }
}

/// [`working_oid`] without the stat cache: read the file now.
pub(crate) fn hash_file(full_path: &Path) -> Working {
    let len = match std::fs::metadata(full_path) {
        // A folder where the file was: no file to read.
        Ok(m) if m.is_dir() => return Working::Missing,
        Ok(m) => m.len(),
        Err(e) => return failed(e),
    };
    let oid = if len >= crate::commands::utils::STREAMING_THRESHOLD {
        Oid::from_file(full_path).map_err(|e| e.downcast().unwrap_or_else(std::io::Error::other))
    } else {
        // nosemgrep: rust.actix.path-traversal.tainted-path.tainted-path -- read-only probe of local worktree
        std::fs::read(full_path).map(|b| Oid::hash(&b))
    };
    match oid {
        Ok(oid) => Working::Is(oid, None),
        Err(e) => failed(e),
    }
}

/// Staged paths whose working file no longer matches what was staged (or cannot
/// be read), plus staged deletions whose file is back. The second list is
/// those that cannot be read, for [`AtRisk::unreadable`].
pub fn edited_since_staged(repo_root: &Path, index: &Index) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let mut unreadable = Vec::new();
    let stat = takewhale_versioning::StatCache::load(repo_root);
    let mut out: Vec<PathBuf> = index
        .entries()
        .filter(|e| match working_oid(repo_root, &e.path, &stat) {
            Working::Missing => false,
            Working::Unreadable => {
                unreadable.push(e.path.clone());
                true
            }
            Working::Is(w, _) => w != e.oid,
        })
        .map(|e| e.path.clone())
        .collect();
    out.extend(
        index
            .deleted_paths()
            .filter(|p| repo_root.join(p).exists())
            .cloned(),
    );
    (out, unreadable)
}

fn indent(paths: &[PathBuf]) -> String {
    paths
        .iter()
        .map(|p| format!("\t{}", p.display()))
        .collect::<Vec<_>>()
        .join("\n")
}
