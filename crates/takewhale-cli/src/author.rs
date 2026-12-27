// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! The one place commit, merge, pull, tag, revert and lock get their identity.
//!
//! Precedence, per field: the command's own flag (`commit --author`, `tag
//! --tagger/--email`, `lock --owner`), then `TAKEWHALE_AUTHOR_NAME` / `_EMAIL`,
//! then repo `config.toml [author]`, then user-wide `~/.takewhaleconfig [author]`.
//! Never guessed: with nothing configured the result is the coded
//! `author_missing` error (the desktop opens its identity dialog and retries).

use crate::output::CodedError;
use anyhow::Result;
use std::path::Path;
use takewhale_versioning::{Oid, ReflogEntry};

/// A value that is empty or only spaces counts as unset, from any source.
pub(crate) fn non_blank(v: Option<String>) -> Option<String> {
    v.filter(|s| !s.trim().is_empty())
}

/// `(name, email)` from env, then repo config, then user config. Either may be
/// `None`. A repo config that cannot be loaded is an error, not an empty one.
pub async fn configured_author(repo_root: &Path) -> Result<(Option<String>, Option<String>)> {
    let repo = takewhale_config::Config::load(repo_root).await?.author;
    let user = takewhale_config::user::load_user_author();
    let pick = |var: &str, repo: Option<String>, user: Option<String>| {
        non_blank(std::env::var(var).ok())
            .or_else(|| non_blank(repo))
            .or_else(|| non_blank(user))
    };
    Ok((
        pick("TAKEWHALE_AUTHOR_NAME", repo.name, user.name),
        pick("TAKEWHALE_AUTHOR_EMAIL", repo.email, user.email),
    ))
}

pub fn author_missing(action: &str) -> CodedError {
    // Only commit takes --author; naming it for rebase or cherry-pick misleads.
    let flag = if action == "commit" {
        "\n\nor pass --author \"Your Name <you@example.com>\"."
    } else {
        ""
    };
    // What the name is written on.
    let why = match action {
        "lock" => "A lock is held in its owner's name",
        "tag" => "A tag's author cannot be changed afterwards",
        _ => "Commit authorship cannot be changed afterwards",
    };
    CodedError::new(
        "author_missing",
        format!(
            "cannot {action}: author identity is not configured.\n\n\
             {why}, so Takewhale will not guess it.\n\n\
             Set it once for every repository:\n\n\
             \x20\x20takewhale config set --global author.name \"Your Name\"\n\
             \x20\x20takewhale config set --global author.email you@example.com\n\n\
             or for this repository only:\n\n\
             \x20\x20takewhale config set author.name \"Your Name\"\n\
             \x20\x20takewhale config set author.email you@example.com\n\n\
             or for a single command:\n\n\
             \x20\x20TAKEWHALE_AUTHOR_NAME=\"Your Name\" \
             TAKEWHALE_AUTHOR_EMAIL=\"you@example.com\" takewhale {action} ...{flag}"
        ),
    )
}

/// The committer of a commit this command writes on someone else's behalf
/// (#186): rebase and cherry-pick keep each commit's author, but the person
/// running the command, now, is its committer. Refuses like a commit does when
/// no identity is configured.
pub async fn committer_now(
    repo_root: &Path,
    action: &str,
) -> Result<takewhale_versioning::Signature> {
    // Resolved once per process: a long rebase reads the config once, and a
    // deprecation warning in it shows once. Only a success is kept.
    static WHO: std::sync::OnceLock<(String, String)> = std::sync::OnceLock::new();
    let (name, email) = match WHO.get() {
        Some(who) => who.clone(),
        None => {
            let who = resolve_author(repo_root, None, action).await?;
            WHO.get_or_init(|| who).clone()
        }
    };
    Ok(takewhale_versioning::Signature::now(name, email))
}

/// A reflog entry dated now, by (#186) the configured identity, or
/// `unknown`/`unknown` when none is set. A reflog line records a ref move, so
/// it never blocks the command the way a missing author blocks a commit.
pub async fn reflog_entry(repo_root: &Path, old: Oid, new: Oid, message: &str) -> ReflogEntry {
    let (name, email) = resolve_author(repo_root, None, "record")
        .await
        .unwrap_or_else(|_| ("unknown".to_string(), "unknown".to_string()));
    ReflogEntry::now(old, new, &name, &email, message)
}

/// Resolve `(name, email)`. `flag` is the `--author "Name <email>"` value.
pub async fn resolve_author(
    repo_root: &Path,
    flag: Option<&str>,
    action: &str,
) -> Result<(String, String)> {
    if let Some(s) = flag {
        return match (s.rfind('<'), s.rfind('>')) {
            (Some(lt), Some(gt)) if gt > lt => {
                let (name, email) = (s[..lt].trim(), s[lt + 1..gt].trim());
                if name.is_empty() || email.is_empty() {
                    anyhow::bail!("--author must be \"Name <email>\"; got {s:?}");
                }
                Ok((name.to_string(), email.to_string()))
            }
            _ => anyhow::bail!(
                "--author must be \"Name <email>\"; got {s:?}. \
                 Refusing rather than recording a placeholder address."
            ),
        };
    }
    match configured_author(repo_root).await? {
        (Some(n), Some(e)) => Ok((n, e)),
        _ => Err(author_missing(action).into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_commit_like_actions_talk_about_commit_authorship() {
        for action in ["lock", "tag"] {
            let msg = author_missing(action).message;
            assert!(!msg.contains("Commit authorship"), "{action}: {msg}");
        }
        assert!(
            author_missing("commit")
                .message
                .contains("Commit authorship")
        );
    }
}
