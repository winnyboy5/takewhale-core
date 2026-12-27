// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #154: the marker that makes a repository a partial clone.
//!
//! `.takewhale/partial` names the remote that promised the large files this
//! clone left out, and the filter it was cloned with. A sidecar file (like
//! `lazy-refs`) because `config.toml` refuses unknown fields. Its presence is
//! the only thing that turns on-demand fetching on, so a full clone never
//! changes behaviour.

use std::path::{Path, PathBuf};

/// The only filter today: leave out large files (chunked or sized deltas).
pub const FILTER_LARGE: &str = "large";

/// What `.takewhale/partial` records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Partial {
    /// The remote the promised files come from.
    pub remote: String,
    /// The filter the clone and later fetches send.
    pub filter: String,
    /// The server URL the clone came from (#180): push refuses any other, even
    /// under the same remote name. `None` in a marker written without it.
    pub url: Option<String>,
}

fn file(repo_root: &Path) -> PathBuf {
    repo_root.join(".takewhale").join("partial")
}

/// The marker, or `None` for a full clone (or a marker that can't be read).
pub fn load(repo_root: &Path) -> Option<Partial> {
    let text = std::fs::read_to_string(file(repo_root)).ok()?;
    let mut remote = None;
    let mut filter = None;
    let mut url = None;
    for line in text.lines() {
        match line.split_once(' ') {
            Some(("remote", v)) if !v.trim().is_empty() => remote = Some(v.trim().to_string()),
            Some(("filter", v)) if !v.trim().is_empty() => filter = Some(v.trim().to_string()),
            Some(("url", v)) if !v.trim().is_empty() => url = Some(v.trim().to_string()),
            _ => {}
        }
    }
    Some(Partial {
        remote: remote?,
        filter: filter?,
        url,
    })
}

/// Whether this repository is a partial clone.
pub fn is_partial(repo_root: &Path) -> bool {
    load(repo_root).is_some()
}

/// Forget the partial-clone setting: used when a clone is resumed without
/// `--partial`, so a marker from the interrupted attempt does not linger.
pub fn remove(repo_root: &Path) -> anyhow::Result<()> {
    let _lock = match lock_promised(repo_root) {
        Ok(lock) => Some(lock),
        // No `.takewhale`: nothing to remove.
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e.into()),
    };
    for path in [file(repo_root), promised_file(repo_root)] {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        }
    }
    Ok(())
}

/// Record the repository as a partial clone (atomically, so a crash never
/// leaves half a marker).
pub fn save(repo_root: &Path, partial: &Partial) -> anyhow::Result<()> {
    for v in [&partial.remote, &partial.filter]
        .into_iter()
        .chain(partial.url.as_ref())
    {
        anyhow::ensure!(
            !v.is_empty() && !v.contains(char::is_whitespace),
            "invalid partial clone setting {v:?}"
        );
    }
    let mut text = format!("remote {}\nfilter {}\n", partial.remote, partial.filter);
    if let Some(url) = &partial.url {
        text.push_str(&format!("url {url}\n"));
    }
    Ok(crate::atomic_write::write_atomic(
        &file(repo_root),
        text.as_bytes(),
    )?)
}

fn promised_file(repo_root: &Path) -> PathBuf {
    repo_root.join(".takewhale").join("promised")
}

/// #182: the files a partial clone was sent without, as recorded by each
/// fetch from its remote. Only these count as promised: a partial clone holds
/// every small file, so any other absent file is really missing. A torn last
/// record (a crash mid-append) is ignored.
pub fn load_promised(repo_root: &Path) -> std::collections::HashSet<crate::Oid> {
    let Ok(bytes) = std::fs::read(promised_file(repo_root)) else {
        return Default::default();
    };
    bytes
        .chunks_exact(32)
        .map(|c| crate::Oid::from_bytes(c.try_into().expect("32-byte record")))
        .collect()
}

/// Take `promised.lock`, waiting for its holder. Released when the file drops,
/// or by the OS if the process dies.
fn lock_promised(repo_root: &Path) -> std::io::Result<std::fs::File> {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(repo_root.join(".takewhale").join("promised.lock"))?;
    lock.lock()?;
    Ok(lock)
}

/// Add `oids` to the promised list, 32 raw bytes each. A torn last record
/// left by a crash is cut off first, so later records stay aligned.
///
/// Appends hold `promised.lock`, so the cut never takes another writer's
/// half-written record, in this process (`fetch --all` fetches branches in
/// parallel) or another. A separate file because Windows locks are mandatory:
/// locking `promised` itself would fail its readers.
pub fn append_promised(repo_root: &Path, oids: &[crate::Oid]) -> anyhow::Result<()> {
    use std::io::Write;
    if oids.is_empty() {
        return Ok(());
    }
    let mut buf = Vec::with_capacity(oids.len() * 32);
    for oid in oids {
        buf.extend_from_slice(oid.as_bytes());
    }
    let _lock = lock_promised(repo_root)?;
    let path = promised_file(repo_root);
    let mut f = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&path)?;
    let len = f.metadata()?.len();
    if len % 32 != 0 {
        // On Windows an append-only handle lacks the write access `set_len`
        // needs, so cut the torn record through a write handle. The append
        // handle stays, so each record still lands at the end.
        std::fs::OpenOptions::new()
            .write(true)
            .open(&path)?
            .set_len(len - len % 32)?;
    }
    f.write_all(&buf)?;
    // A lost record later reads as a missing file.
    f.sync_data()?;
    Ok(())
}

/// #182: the files that commits reachable from `tips` (commits or tags) add
/// or change and this store does not hold, without going past the commits in
/// `stop` (what the remote already knew this clone had). Only a path whose
/// entry differs from the same path in every parent is looked at, so a fetch
/// costs work for what changed, and a file lost locally that no new commit
/// touched is never mistaken for one the server left out. Never fetches.
pub async fn absent_files(
    odb: &crate::ObjectDatabase,
    tips: &[crate::Oid],
    stop: &std::collections::HashSet<crate::Oid>,
) -> anyhow::Result<Vec<crate::Oid>> {
    use std::collections::{HashSet, VecDeque};
    let odb = odb.without_fetcher();
    let mut seen: HashSet<crate::Oid> = HashSet::new();
    let mut absent: HashSet<crate::Oid> = HashSet::new();
    let mut commits: VecDeque<crate::Oid> = VecDeque::new();
    // (tree, the same path's trees in the parents) still to compare.
    let mut pairs: Vec<(crate::Oid, Vec<crate::Oid>)> = Vec::new();
    for tip in tips {
        let mut oid = *tip;
        // Peel tags (a tag can point at a tag).
        for _ in 0..16 {
            let Ok(data) = odb.read(&oid).await else {
                break;
            };
            match crate::format::deserialize_exact::<crate::Tag>(&data) {
                Ok(tag) if tag.target_type == crate::ObjectType::Tree => {
                    pairs.push((tag.target, Vec::new()));
                    break;
                }
                Ok(tag) => oid = tag.target,
                Err(_) => break,
            }
        }
        if !stop.contains(&oid) && seen.insert(oid) {
            commits.push_back(oid);
        }
    }
    loop {
        while let Some((tree, olds)) = pairs.pop() {
            let Some(tree) = read_tree(&odb, &tree).await else {
                continue;
            };
            let mut old_trees = Vec::with_capacity(olds.len());
            for old in &olds {
                if let Some(t) = read_tree(&odb, old).await {
                    old_trees.push(t);
                }
            }
            for (name, entry) in &tree.entries {
                let before: Vec<&crate::TreeEntry> = old_trees
                    .iter()
                    .filter_map(|t| t.entries.get(name))
                    .collect();
                if before.iter().any(|b| b.oid == entry.oid) {
                    continue; // unchanged from a parent
                }
                if entry.mode == crate::FileMode::Directory {
                    let old_dirs = before
                        .iter()
                        .filter(|b| b.mode == crate::FileMode::Directory)
                        .map(|b| b.oid)
                        .collect();
                    pairs.push((entry.oid, old_dirs));
                } else if !absent.contains(&entry.oid) && !odb.exists(&entry.oid).await? {
                    absent.insert(entry.oid);
                }
            }
        }
        let Some(oid) = commits.pop_front() else {
            break;
        };
        // An absent or non-commit tip (an on-demand file fetch) is skipped.
        let Some(commit) = read_commit(&odb, &oid).await else {
            continue;
        };
        let mut parent_trees = Vec::with_capacity(commit.parents.len());
        for parent in &commit.parents {
            if let Some(c) = read_commit(&odb, parent).await {
                parent_trees.push(c.tree);
            }
            if !stop.contains(parent) && seen.insert(*parent) {
                commits.push_back(*parent);
            }
        }
        if !parent_trees.contains(&commit.tree) {
            pairs.push((commit.tree, parent_trees));
        }
    }
    Ok(absent.into_iter().collect())
}

async fn read_tree(odb: &crate::ObjectDatabase, oid: &crate::Oid) -> Option<crate::Tree> {
    crate::format::deserialize_exact::<crate::Tree>(&odb.read(oid).await.ok()?).ok()
}

async fn read_commit(odb: &crate::ObjectDatabase, oid: &crate::Oid) -> Option<crate::Commit> {
    crate::format::deserialize_exact::<crate::Commit>(&odb.read(oid).await.ok()?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_marker_round_trips() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".takewhale")).unwrap();
        assert!(!is_partial(dir.path()));
        let p = Partial {
            remote: "origin".into(),
            filter: FILTER_LARGE.into(),
            url: Some("https://example.test/repo".into()),
        };
        save(dir.path(), &p).unwrap();
        assert_eq!(load(dir.path()), Some(p));
        assert!(is_partial(dir.path()));
    }

    #[test]
    fn an_incomplete_marker_is_not_a_partial_clone() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".takewhale")).unwrap();
        std::fs::write(dir.path().join(".takewhale/partial"), "remote origin\n").unwrap();
        assert_eq!(load(dir.path()), None);
    }

    /// Another process mid-append holds `promised.lock`. Without the lock its
    /// half-written record looks torn and would be cut off.
    #[test]
    fn an_append_waits_for_another_processs_append() {
        use std::io::Write;
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".takewhale")).unwrap();
        let (a, b) = (
            crate::Oid::from_bytes([1; 32]),
            crate::Oid::from_bytes([2; 32]),
        );
        let lock = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.path().join(".takewhale/promised.lock"))
            .unwrap();
        lock.lock().unwrap();
        let mut other = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(promised_file(dir.path()))
            .unwrap();
        other.write_all(&a.as_bytes()[..16]).unwrap();

        let (done, finished) = std::sync::mpsc::channel();
        let root = dir.path().to_path_buf();
        let ours = std::thread::spawn(move || {
            append_promised(&root, &[b]).unwrap();
            done.send(()).unwrap();
        });
        // Only a missing lock lets it finish while the lock is held.
        let early = finished.recv_timeout(Duration::from_secs(2)).is_ok();
        other.write_all(&a.as_bytes()[16..]).unwrap();
        drop(lock);
        ours.join().unwrap();

        assert!(!early, "appended while another process held the lock");
        assert_eq!(load_promised(dir.path()), [a, b].into_iter().collect());
    }

    /// Removing the list must not run under another process's append.
    #[test]
    fn remove_waits_for_another_processs_append() {
        use std::time::Duration;
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".takewhale")).unwrap();
        append_promised(dir.path(), &[crate::Oid::from_bytes([1; 32])]).unwrap();
        let lock = std::fs::OpenOptions::new()
            .write(true)
            .open(dir.path().join(".takewhale/promised.lock"))
            .unwrap();
        lock.lock().unwrap();

        let (done, finished) = std::sync::mpsc::channel();
        let root = dir.path().to_path_buf();
        let ours = std::thread::spawn(move || {
            remove(&root).unwrap();
            done.send(()).unwrap();
        });
        let early = finished.recv_timeout(Duration::from_secs(2)).is_ok();
        drop(lock);
        ours.join().unwrap();

        assert!(!early, "removed while another process held the lock");
        assert!(load_promised(dir.path()).is_empty());
    }

    #[test]
    fn the_promised_list_round_trips_and_ignores_a_torn_record() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".takewhale")).unwrap();
        let (a, b) = (
            crate::Oid::from_bytes([1; 32]),
            crate::Oid::from_bytes([2; 32]),
        );
        append_promised(dir.path(), &[a]).unwrap();
        append_promised(dir.path(), &[b, a]).unwrap();
        // A crash mid-append leaves part of a record.
        let mut f = std::fs::OpenOptions::new()
            .append(true)
            .open(promised_file(dir.path()))
            .unwrap();
        std::io::Write::write_all(&mut f, &[9; 7]).unwrap();
        drop(f);
        assert_eq!(load_promised(dir.path()), [a, b].into_iter().collect());
        // The next append cuts the torn bytes off, so its record is not
        // misread.
        let c = crate::Oid::from_bytes([3; 32]);
        append_promised(dir.path(), &[c]).unwrap();
        assert_eq!(load_promised(dir.path()), [a, b, c].into_iter().collect());
        remove(dir.path()).unwrap();
        assert!(
            load_promised(dir.path()).is_empty(),
            "remove drops the list too"
        );
    }

    /// #182: the walk lists the absent files the tips reach, and stops at the
    /// commits the remote already knew this clone had.
    #[tokio::test]
    async fn a_walk_lists_absent_files_up_to_the_stop_commits() {
        use crate::{Commit, FileMode, ObjectDatabase, ObjectType, Signature, Tree, TreeEntry};
        let tmp = tempfile::tempdir().unwrap();
        let storage: std::sync::Arc<dyn takewhale_storage::StorageBackend> = std::sync::Arc::new(
            takewhale_storage::LocalBackend::new(tmp.path())
                .await
                .unwrap(),
        );
        let odb = ObjectDatabase::with_smart_compression(storage, 1000);
        let small = odb.write(ObjectType::Blob, b"small").await.unwrap();
        let (gone1, gone2) = (
            crate::Oid::from_bytes([1; 32]),
            crate::Oid::from_bytes([2; 32]),
        );
        let lost = crate::Oid::from_bytes([3; 32]);
        let sig = Signature::now("t".into(), "t@e".into());
        let mut parent = None;
        let mut commits = Vec::new();
        for gone in [gone1, gone2] {
            let mut sub = Tree::new();
            sub.add_entry(TreeEntry::new("big.bin".into(), FileMode::Regular, gone));
            let sub = odb
                .write(ObjectType::Tree, &crate::format::serialize(&sub).unwrap())
                .await
                .unwrap();
            let mut root = Tree::new();
            root.add_entry(TreeEntry::new("notes.txt".into(), FileMode::Regular, small));
            // Lost locally, but no new commit touches it: not left out.
            root.add_entry(TreeEntry::new("lost.txt".into(), FileMode::Regular, lost));
            root.add_entry(TreeEntry::new("media".into(), FileMode::Directory, sub));
            let root = odb
                .write(ObjectType::Tree, &crate::format::serialize(&root).unwrap())
                .await
                .unwrap();
            let mut c = Commit::new(root, sig.clone(), sig.clone(), "m".into());
            c.parents.extend(parent);
            let oid = c.write(&odb).await.unwrap();
            commits.push(oid);
            parent = Some(oid);
        }
        let all: std::collections::HashSet<_> =
            absent_files(&odb, &[commits[1]], &Default::default())
                .await
                .unwrap()
                .into_iter()
                .collect();
        assert_eq!(all, [gone1, gone2, lost].into_iter().collect());
        let stop = [commits[0]].into_iter().collect();
        let new = absent_files(&odb, &[commits[1]], &stop).await.unwrap();
        assert_eq!(
            new,
            vec![gone2],
            "the walk must stop at a have and skip what no new commit changed"
        );
    }
}
