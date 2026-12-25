// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! `.takewhaleignore` pattern matching.
//!
//! Provides [`IgnoreMatcher`], a wrapper around [`ignore::gitignore::Gitignore`] that
//! reads `.takewhaleignore` files using the same glob syntax as `.gitignore`:
//!
//! - `*.tmp` — ignore all `.tmp` files
//! - `build/` — ignore the entire `build/` directory
//! - `!important.log` — negation: do NOT ignore `important.log`
//! - `# comment` — line comments
//!
//! Used by both `add` and `status` commands.

use anyhow::Result;
use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Wraps a compiled set of `.takewhaleignore` patterns.
///
/// Constructed via [`IgnoreMatcher::new`]. If no `.takewhaleignore` file exists
/// the matcher is effectively a no-op (every `is_ignored` call returns `false`).
pub struct IgnoreMatcher {
    matcher: Gitignore,
    /// Saved or listed paths: never treated as leftover temporary files.
    tracked: HashSet<PathBuf>,
}

impl IgnoreMatcher {
    /// Build an [`IgnoreMatcher`] from the `.takewhaleignore` file in `repo_root`.
    ///
    /// Silently succeeds if the file does not exist — callers get a matcher that
    /// never ignores anything.  Returns `Err` only if the file exists but cannot
    /// be parsed or read.
    pub fn new(repo_root: &Path) -> Result<Self> {
        let mut builder = GitignoreBuilder::new(repo_root);

        let ignore_path = repo_root.join(".takewhaleignore");
        if ignore_path.exists() {
            // `add` returns an Option<ignore::Error>; we convert to anyhow::Error.
            if let Some(err) = builder.add(&ignore_path) {
                return Err(anyhow::anyhow!("Failed to parse .takewhaleignore: {}", err));
            }
        }

        let matcher = builder.build()?;
        Ok(Self {
            matcher,
            tracked: HashSet::new(),
        })
    }

    /// Tracked paths keep their normal treatment, whatever their name.
    pub fn keeping(mut self, tracked: impl IntoIterator<Item = PathBuf>) -> Self {
        // Only a path the leftover rule could hit needs to be remembered.
        self.tracked = tracked.into_iter().filter(|p| has_tmp_name(p)).collect();
        self
    }

    /// An untracked file a killed write left behind: never part of a version.
    fn is_leftover(&self, path: &Path) -> bool {
        has_tmp_name(path) && !self.tracked.contains(path)
    }

    /// Returns `true` if `path` (relative to repo root) matches a `.takewhaleignore`
    /// pattern and should be excluded.
    ///
    /// `is_dir` should be `true` when the path refers to a directory — this allows
    /// directory-level patterns like `build/` to prune entire subtrees.
    pub fn is_ignored(&self, path: &Path, is_dir: bool) -> bool {
        (!is_dir && self.is_leftover(path))
            || self
                .matcher
                .matched_path_or_any_parents(path, is_dir)
                .is_ignore()
    }

    /// The rule that ignores the file at `path`, as written; `None` if none does.
    pub fn rule_for(&self, path: &Path) -> Option<String> {
        if self.is_leftover(path) {
            return Some("built in: temporary file left by an interrupted write".to_string());
        }
        let found = self.matcher.matched_path_or_any_parents(path, false);
        found
            .is_ignore()
            .then(|| found.inner().map(|glob| glob.original().to_string()))
            .flatten()
    }

    /// Returns `true` if a `.takewhaleignore` file exists in `repo_root`.
    ///
    /// Useful for producing informational messages without constructing a matcher.
    #[allow(dead_code)]
    pub fn has_ignore_file(repo_root: &Path) -> bool {
        repo_root.join(".takewhaleignore").exists()
    }
}

/// Whether the file name is one a killed write leaves behind.
pub fn has_tmp_name(path: &Path) -> bool {
    path.file_name()
        .and_then(|n| n.to_str())
        .is_some_and(takewhale_versioning::atomic_write::is_tmp_name)
}
