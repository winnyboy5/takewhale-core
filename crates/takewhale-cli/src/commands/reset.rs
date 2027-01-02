// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Reset current HEAD to the specified state.

use anyhow::{Context, Result};
use clap::Parser;
use console::style;
use serde::Serialize;
use std::path::{Path, PathBuf};
use tokio::fs;

use super::super::repo::create_storage_backend;
use takewhale_versioning::{
    CheckoutManager, Commit, Index, IndexEntry, ObjectDatabase, Oid, RefDatabase, Reflog, Tree,
    resolve_revision,
};

use super::super::output;
use super::super::repo::find_repo_root;

/// Reset current HEAD to the specified state
#[derive(Parser, Debug)]
#[command(after_help = "MODES:
    --soft   Only move HEAD
    --hard   Move HEAD, reset index, and reset working tree

EXAMPLES:
    takewhale reset --soft HEAD~1
    takewhale reset HEAD~1
    takewhale reset --hard HEAD~1
    takewhale reset --hard --yes HEAD~1   # no question (scripts)
    takewhale reset file.txt")]
pub struct ResetCmd {
    /// Commit to reset to (defaults to HEAD)
    #[arg(value_name = "COMMIT")]
    pub commit: Option<String>,

    /// Files to unstage
    #[arg(value_name = "PATHS", conflicts_with_all = ["soft", "hard"])]
    pub paths: Vec<String>,

    /// Only reset HEAD
    #[arg(long, conflicts_with = "hard")]
    pub soft: bool,

    /// Reset HEAD and index (default)
    #[arg(long, hide = true)]
    pub mixed: bool,

    /// Reset HEAD, index, and working tree
    #[arg(long, conflicts_with = "soft")]
    pub hard: bool,

    /// Quiet mode
    #[arg(short, long)]
    pub quiet: bool,

    /// With --hard, discard uncommitted changes without asking
    #[arg(short = 'y', long)]
    pub yes: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum ResetMode {
    Soft,
    Mixed,
    Hard,
}

impl ResetMode {
    fn name(self) -> &'static str {
        match self {
            ResetMode::Soft => "soft",
            ResetMode::Mixed => "mixed",
            ResetMode::Hard => "hard",
        }
    }
}

/// `--machine` data for `reset`.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
#[cfg_attr(test, ts(export, export_to = "../../../ui/src/api/generated/"))]
pub struct ResetReport {
    /// `soft`, `mixed`, `hard`, or `paths` (unstage only; HEAD unchanged).
    pub mode: String,
    /// New HEAD; `None` for `paths` and for a reset on an unborn HEAD.
    pub oid: Option<String>,
    /// `paths`, and a reset on an unborn HEAD: how many index entries were removed.
    #[cfg_attr(test, ts(type = "number | null"))]
    pub unstaged: Option<u64>,
}

impl ResetCmd {
    fn quiet(&self) -> bool {
        self.quiet || output::machine_mode()
    }

    pub async fn execute(&self) -> Result<()> {
        let repo_root = find_repo_root()?;
        let storage_path = repo_root.join(".takewhale");

        if !self.paths.is_empty() {
            let paths = self.all_paths(&repo_root, &storage_path).await?;
            return self.reset_paths(&repo_root, &paths).await;
        }

        let mode = if self.soft {
            ResetMode::Soft
        } else if self.hard {
            ResetMode::Hard
        } else {
            ResetMode::Mixed
        };

        // When `self.commit` is Some, `self.paths` is empty, and no explicit
        // mode flags (--soft/--hard) are set, the value could be either a
        // commit specifier OR a file path.  Clap always puts the first
        // positional arg into `commit`, so `takewhale reset photo.jpeg`
        // would incorrectly try to resolve "photo.jpeg" as a commit.
        //
        // Heuristic: attempt commit resolution first.  If it fails AND the
        // value corresponds to an existing file (or an index entry), redirect
        // to path-mode reset (unstage) instead of erroring.
        if let Some(ref spec) = self.commit
            && !self.soft
            && !self.hard
        {
            let storage = create_storage_backend(&repo_root).await?;
            let odb = ObjectDatabase::with_smart_compression(storage.clone(), 10000);
            let refs = RefDatabase::new(&storage_path);

            // Try resolving as a commit
            if resolve_revision(spec, &refs, &odb).await.is_err() {
                // Resolution failed — check if this looks like a file path
                let candidate = repo_root.join(spec);
                let index = Index::load(&repo_root)?;
                let as_path = PathBuf::from(spec.replace('\\', "/"));

                if candidate.exists() || index.contains(&as_path) {
                    // Treat as path-mode reset (unstage the file)
                    let path_reset = ResetCmd {
                        commit: None,
                        paths: vec![spec.clone()],
                        soft: false,
                        mixed: false,
                        hard: false,
                        quiet: self.quiet,
                        yes: self.yes,
                    };
                    return path_reset.reset_paths(&repo_root, &path_reset.paths).await;
                }
                // Not a file either — fall through to give the original error
            }
        }

        self.reset_to_commit(&repo_root, &storage_path, mode).await
    }

    async fn reset_to_commit(
        &self,
        repo_root: &Path,
        storage_path: &Path,
        mode: ResetMode,
    ) -> Result<()> {
        let storage = create_storage_backend(repo_root).await?;
        let odb = ObjectDatabase::with_smart_compression(storage.clone(), 10000);
        let refs = RefDatabase::new(storage_path);
        let reflog = Reflog::new(storage_path);

        // Get current HEAD
        let old_oid = match refs.resolve("HEAD").await {
            Ok(oid) => oid,
            Err(_) => {
                // HEAD is unborn (no commits yet — refs/heads/<branch>
                // doesn't exist). There's no tree to reset the index or
                // working tree to. `reset <rev>` still can't be satisfied
                // and errors with a clearer message; the no-target form
                // (`reset` / `reset --hard`) treats the target state as
                // the empty tree so it can still be used to unstage.
                if self.commit.is_some() {
                    anyhow::bail!("No commits yet, cannot reset to a specific revision");
                }
                return self.reset_unborn(repo_root, mode);
            }
        };

        // Resolve target commit
        let target_spec = self.commit.as_deref().unwrap_or("HEAD");
        let target_oid = resolve_revision(target_spec, &refs, &odb).await?;

        // Verify commit exists
        let target_commit = Commit::read(&odb, &target_oid)
            .await
            .with_context(|| "Invalid commit reference")?;

        // WT-1: `--hard` must not silently overwrite an untracked file that
        // the target tree materializes, and (via `with_tracked_paths` below)
        // it must not delete untracked files at all. #208: the edits and
        // staged work it is *meant* to discard are asked about first (or need
        // --yes). Checked before anything is announced or moved, so a refusal
        // leaves nothing half done.
        let mut lost_edits = false;
        if mode == ResetMode::Hard {
            let mut at_risk = crate::worktree_guard::AtRisk::check_exact(
                repo_root,
                &odb,
                Some(&old_oid),
                Some(&target_oid),
            )
            .await?;
            let mut discarded = std::mem::take(&mut at_risk.modified);
            // Staged work at a path the target brings is discarded too, and
            // an edit made after staging must be asked about (C3).
            discarded.append(&mut at_risk.staged_collisions);
            at_risk.ensure_clean("reset --hard")?;
            discarded.extend(
                crate::worktree_guard::staged_changes(repo_root, &odb, Some(&old_oid), &target_oid)
                    .await?,
            );
            discarded.sort();
            discarded.dedup();
            // A file that cannot be read may well be unchanged: say why it is listed.
            let note = if at_risk.unreadable.is_empty() {
                String::new()
            } else {
                at_risk.unreadable.sort();
                format!(
                    "{}\n",
                    crate::worktree_guard::unreadable_note(&at_risk.unreadable)
                )
            };
            output::confirm_discard(self.yes, &discarded, "reset --hard", &note)?;
            lost_edits = !discarded.is_empty();
        }

        if !self.quiet() {
            let mode_str = match mode {
                ResetMode::Soft => "soft",
                ResetMode::Mixed => "mixed",
                ResetMode::Hard => "hard",
            };
            output::progress(&format!(
                "Resetting to {} (--{})",
                output::short_id(&target_oid.to_hex(), false),
                mode_str
            ));
        }

        // Get current branch from HEAD file
        let current_branch = self.get_current_branch(storage_path).await?;

        // Step 1: Move HEAD
        if let Some(ref branch) = current_branch {
            refs.update(&format!("refs/heads/{}", branch), target_oid, true)
                .await?;
        } else {
            refs.update("HEAD", target_oid, true).await?;
        }

        // Record to reflog
        // #186: the configured identity, not a placeholder.
        let reflog_entry = crate::author::reflog_entry(
            repo_root,
            old_oid,
            target_oid,
            &format!("reset: moving to {}", &target_oid.to_hex()[..7]),
        )
        .await;
        reflog.append("HEAD", &reflog_entry).await?;
        if let Some(ref branch) = current_branch {
            reflog
                .append(&format!("refs/heads/{}", branch), &reflog_entry)
                .await?;
        }

        // Step 1.5: For soft reset, populate index from OLD HEAD's tree
        // Since Takewhale clears the index after commit, we need to explicitly
        // stage the old commit's tree entries so they appear as staged changes.
        if mode == ResetMode::Soft {
            let old_commit = Commit::read(&odb, &old_oid)
                .await
                .with_context(|| "Failed to read old HEAD commit for soft reset")?;
            self.reset_index(repo_root, &odb, &old_commit, true).await?;
            // #233: the index only lists what differs from HEAD, so a file the
            // old version had deleted must be marked deleted, or status shows
            // it as an unsaved deletion and the next commit puts it back.
            // One path set (the old version's); the target's files are streamed
            // against it, so memory stays at one tree's paths.
            let old_files = self.tree_files(&odb, &old_commit.tree).await?;
            let mut index = Index::load(repo_root)?;
            let mut stack = vec![(PathBuf::new(), target_commit.tree)];
            while let Some((prefix, oid)) = stack.pop() {
                for entry in Tree::read(&odb, &oid).await?.iter() {
                    let path = prefix.join(&entry.name);
                    if entry.is_tree() {
                        stack.push((path, entry.oid));
                    } else if !old_files.contains(&path)
                        && !index.contains(&path)
                        && !index.is_deleted(&path)
                    {
                        index.mark_deleted(path);
                    }
                }
            }
            index.save(repo_root)?;
        }

        // Step 2: Reset index (mixed populates it from the target tree)
        if mode == ResetMode::Mixed {
            self.reset_index(repo_root, &odb, &target_commit, false)
                .await?;
        }

        // Step 3: Reset working tree (hard only), then leave an EMPTY index.
        // An empty index means "clean" (a normal commit clears it too); a
        // hard reset lands the working tree exactly at target_oid, so
        // repopulating the index with the whole tree made `status` show
        // every file as phantom-staged afterward.
        // #275: files whose stored data is damaged or missing; the reset
        // finishes and reports them at the end.
        let mut failed = Vec::new();
        if mode == ResetMode::Hard {
            failed = self
                .reset_working_tree(repo_root, &odb, &old_oid, &target_oid)
                .await?;
            Index::new().save(repo_root)?;
        }

        // C10: a hard reset ends a stopped merge, or `merge --continue` would
        // still record it. A rebase, cherry-pick or revert writes the same
        // files and keeps its own state, so those are left alone.
        let sequencer = ["rebase-apply", "CHERRY_PICK_STATE", "REVERT_STATE"]
            .iter()
            .any(|marker| storage_path.join(marker).exists());
        if mode == ResetMode::Hard
            && !sequencer
            && takewhale_versioning::clear_merge_state(storage_path)? > 0
            && !self.quiet()
        {
            println!("{} The merge in progress was abandoned", style("✓").green());
        }

        if !self.quiet() {
            let hex = target_oid.to_hex();
            let short_oid = output::short_id(&hex, false);
            // #275: with damaged files the error below says where HEAD is;
            // no success line first. The undo line still shows.
            match mode {
                _ if !failed.is_empty() => {}
                ResetMode::Soft => {
                    println!(
                        "{} HEAD is now at {} (changes remain staged)",
                        style("✓").green(),
                        style(short_oid).yellow()
                    );
                }
                ResetMode::Mixed => {
                    println!(
                        "{} HEAD is now at {} (changes are unstaged)",
                        style("✓").green(),
                        style(short_oid).yellow()
                    );
                }
                ResetMode::Hard => {
                    println!(
                        "{} HEAD is now at {} (working tree updated)",
                        style("✓").green(),
                        style(short_oid).yellow()
                    );
                }
            }
            let summary = target_commit.summary();
            println!("  {} {}", style("→").dim(), summary);
            // #209: the way back, while the old id is still on screen. The
            // command always names the mode.
            if old_oid != target_oid {
                let hex = old_oid.to_hex();
                let was = output::short_id(&hex, false);
                println!(
                    "  was {was}; undo: {}",
                    style(format!("takewhale reset --{} {hex}", mode.name())).cyan()
                );
                // Its own line, so the command above stays runnable as printed.
                if lost_edits {
                    println!("  (unsaved edits are not brought back)");
                }
            }
        }

        if !failed.is_empty() {
            return Err(super::branch::files_damaged(
                &failed,
                &format!(
                    "HEAD is now at {}",
                    output::short_id(&target_oid.to_hex(), false)
                ),
            ));
        }

        if output::machine_mode() {
            return output::emit_ok(&ResetReport {
                mode: mode.name().into(),
                oid: Some(target_oid.to_hex()),
                unstaged: None,
            });
        }

        Ok(())
    }

    /// Handle `reset` / `reset --hard` with no <rev> when HEAD is unborn
    /// (no commits yet). There's no tree to move HEAD to, so the target
    /// state is treated as the empty tree: clear the index and, for
    /// --hard, leave the working tree untouched (never delete user files
    /// before the first commit).
    fn reset_unborn(&self, repo_root: &Path, mode: ResetMode) -> Result<()> {
        // #210: with nothing committed, the staged list is the only record of
        // what the first save would hold. `--hard` asks before clearing it;
        // `--soft` never touches the index (there is no HEAD to move).
        if mode == ResetMode::Soft {
            if !self.quiet() {
                println!(
                    "{} No versions yet; nothing to move, staged files kept",
                    style("ℹ").cyan()
                );
            }
            if output::machine_mode() {
                return output::emit_ok(&ResetReport {
                    mode: mode.name().into(),
                    oid: None,
                    unstaged: None,
                });
            }
            return Ok(());
        }
        let staged: Vec<std::path::PathBuf> = Index::load(repo_root)?
            .entries()
            .map(|e| e.path.clone())
            .collect();
        if mode == ResetMode::Hard {
            output::confirm_loss(
                self.yes,
                &staged,
                "reset --hard",
                "unstage these files (there is no saved version yet; the files stay on disk)",
                "unstage them",
                "Unstage these files? They stay on disk.",
                "",
            )?;
        }
        if !staged.is_empty() {
            Index::new().save(repo_root)?;
        }

        if !self.quiet() {
            let n = staged.len();
            if n == 0 {
                println!(
                    "{} No versions yet and nothing staged; nothing changed",
                    style("ℹ").cyan()
                );
            } else {
                println!(
                    "{} No versions yet: {} staged {} unstaged; the files stay on disk",
                    style("✓").green(),
                    n,
                    if n == 1 { "entry" } else { "entries" }
                );
            }
        }

        if output::machine_mode() {
            return output::emit_ok(&ResetReport {
                mode: mode.name().into(),
                oid: None,
                unstaged: Some(staged.len() as u64),
            });
        }

        Ok(())
    }

    /// With several words clap takes the first one as COMMIT. It is a file if
    /// it is not a version; a version other than HEAD, or a word that is
    /// neither, stops here before anything changes.
    async fn all_paths(&self, repo_root: &Path, storage_path: &Path) -> Result<Vec<String>> {
        let mut paths = self.paths.clone();
        let Some(first) = self.commit.as_deref().filter(|c| *c != "HEAD") else {
            return Ok(paths);
        };
        let storage = create_storage_backend(repo_root).await?;
        let odb = ObjectDatabase::with_smart_compression(storage, 10000);
        let refdb = RefDatabase::new(storage_path);
        if resolve_revision(first, &refdb, &odb).await.is_ok() {
            anyhow::bail!(
                "reset cannot take files from another version ('{first}'). Nothing was changed. \
                 To take files off the list use `takewhale reset HEAD -- <file>`; to get an older \
                 file back use `takewhale restore --source {first} -- <file>`."
            );
        }
        let scope = PathBuf::from(first.replace('\\', "/"));
        let index = Index::load(repo_root)?;
        let listed = index
            .entries()
            .map(|e| &e.path)
            .chain(index.deleted_paths())
            .any(|p| p.starts_with(&scope));
        let mut is_file = first == "." || listed || repo_root.join(first).exists();
        if !is_file && let Ok(head) = refdb.resolve("HEAD").await {
            // A tracked file deleted on disk is still a file.
            is_file = CheckoutManager::new(&odb, repo_root)
                .tracked_files_at(&head)
                .await?
                .keys()
                .any(|p| p.starts_with(&scope));
        }
        anyhow::ensure!(
            is_file,
            "'{first}' is neither a version nor a file. Nothing was changed."
        );
        paths.insert(0, first.to_string());
        Ok(paths)
    }

    async fn reset_paths(&self, repo_root: &Path, paths: &[String]) -> Result<()> {
        let mut index = Index::load(repo_root)?;
        let mut unstaged_count = 0;

        for path in paths {
            let all = path == ".";
            let scope = PathBuf::from(if all {
                String::new()
            } else {
                path.replace('\\', "/")
            });
            // `starts_with` compares whole components: the path itself and
            // everything below it, never `art2` for `art`. An empty argument
            // names nothing. Conflict markers stay: only `add` settles those.
            let hit =
                |p: &&PathBuf| (all || !scope.as_os_str().is_empty()) && p.starts_with(&scope);
            let files: Vec<PathBuf> = index
                .entries()
                .map(|e| &e.path)
                .chain(index.deleted_paths())
                .filter(hit)
                .cloned()
                .collect();
            for file in &files {
                index.remove_entry(file);
                index.unmark_deleted(file);
            }
            unstaged_count += files.len() as u64;
            if !self.quiet() {
                if all {
                    println!("{} Unstaged all files", style("✓").green());
                } else if files.is_empty() {
                    println!("{} Not staged: {}", style("ℹ").cyan(), path);
                } else {
                    println!("{} Unstaged: {}", style("✓").green(), path);
                }
            }
        }

        index.save(repo_root)?;

        if !self.quiet() && unstaged_count > 0 {
            println!(
                "\n{} Unstaged {} file(s)",
                style("✓").green().bold(),
                unstaged_count
            );
        }

        if output::machine_mode() {
            return output::emit_ok(&ResetReport {
                mode: "paths".into(),
                oid: None,
                unstaged: Some(unstaged_count),
            });
        }

        Ok(())
    }

    async fn reset_index(
        &self,
        repo_root: &Path,
        odb: &ObjectDatabase,
        commit: &Commit,
        keep_existing: bool,
    ) -> Result<()> {
        let tree = Tree::read(odb, &commit.tree)
            .await
            .with_context(|| "Failed to read commit tree")?;

        // --soft keeps what is already staged (entries and deletions); the
        // tree only fills the paths the index does not mention.
        let mut index = if keep_existing {
            Index::load(repo_root)?
        } else {
            Index::new()
        };
        self.add_tree_to_index(odb, &tree, PathBuf::new(), &mut index)
            .await?;

        index.save(repo_root)?;
        Ok(())
    }

    /// Every file path in a tree, folders walked.
    async fn tree_files(
        &self,
        odb: &ObjectDatabase,
        tree_oid: &Oid,
    ) -> Result<std::collections::HashSet<PathBuf>> {
        let mut out = std::collections::HashSet::new();
        let mut stack = vec![(PathBuf::new(), *tree_oid)];
        while let Some((prefix, oid)) = stack.pop() {
            let tree = Tree::read(odb, &oid).await?;
            for entry in tree.iter() {
                let path = prefix.join(&entry.name);
                if entry.is_tree() {
                    stack.push((path, entry.oid));
                } else {
                    out.insert(path);
                }
            }
        }
        Ok(out)
    }

    #[allow(clippy::only_used_in_recursion)]
    fn add_tree_to_index<'a>(
        &'a self,
        odb: &'a ObjectDatabase,
        tree: &'a Tree,
        prefix: PathBuf,
        index: &'a mut Index,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<()>> + Send + 'a>> {
        Box::pin(async move {
            for entry in tree.iter() {
                let path = if prefix.as_os_str().is_empty() {
                    PathBuf::from(&entry.name)
                } else {
                    prefix.join(&entry.name)
                };

                if entry.is_tree() {
                    let subtree = Tree::read(odb, &entry.oid).await?;
                    self.add_tree_to_index(odb, &subtree, path, index).await?;
                } else if !index.contains(&path) && !index.is_deleted(&path) {
                    let idx_entry = IndexEntry::new(path, entry.oid, entry.mode.as_u32(), 0, None);
                    index.add_entry(idx_entry);
                }
            }
            Ok(())
        })
    }

    async fn reset_working_tree(
        &self,
        repo_root: &Path,
        odb: &ObjectDatabase,
        old_oid: &Oid,
        commit_oid: &Oid,
    ) -> Result<Vec<(PathBuf, String)>> {
        // WT-1: only files tracked at the pre-reset HEAD may be deleted.
        let tracked =
            crate::worktree_guard::tracked_paths_with_staged(repo_root, odb, Some(old_oid)).await?;
        // #275: a damaged or missing stored file does not stop the others.
        let checkout_manager = CheckoutManager::new(odb, repo_root)
            .with_tracked_paths(tracked)
            .keep_going();
        checkout_manager
            .checkout_commit(commit_oid)
            .await
            .with_context(|| "Failed to checkout tree")?;
        Ok(checkout_manager.take_failed())
    }

    async fn get_current_branch(&self, storage_path: &Path) -> Result<Option<String>> {
        let head_path = storage_path.join("HEAD");
        if !head_path.exists() {
            return Ok(None);
        }

        // nosemgrep: rust.actix.path-traversal.tainted-path.tainted-path -- repo-internal constant path
        let content = fs::read_to_string(&head_path).await?;
        let content = content.trim();

        if let Some(target) = content.strip_prefix("ref: ")
            && let Some(branch) = target.strip_prefix("refs/heads/")
        {
            return Ok(Some(branch.to_string()));
        }

        Ok(None)
    }
}
