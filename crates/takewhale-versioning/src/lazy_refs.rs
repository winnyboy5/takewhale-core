// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Tracking refs whose commit was deliberately not downloaded (BUG-006).
//!
//! A clone downloads the default branch only. It still records the other
//! branches as `refs/remotes/<remote>/<branch>` and lists each one here, in
//! `.takewhale/lazy-refs`, as `<ref name> <commit id>` lines.
//!
//! `fsck` treats a missing commit as "not downloaded yet" only when the ref
//! is listed with the same commit id. Any other missing commit stays an
//! error, so a commit that was really lost never looks healthy.
//!
//! Whoever downloads a branch drops, with [`prune`], the entries whose commit
//! is now held (the cli's `repo::is_held`). A stale entry could otherwise
//! hide a later loss of that commit.
//!
//! #260: `.takewhale/incoming` lists the tips a download was started for and
//! has not finished, one id per line. While it lists any, a stored tip counts
//! as held only after a walk of its history (see the cli's `repo::is_held`).

use crate::Oid;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

/// ref name -> commit id that was not downloaded.
pub type LazyRefs = BTreeMap<String, Oid>;

fn file(repo_root: &Path) -> PathBuf {
    repo_root.join(".takewhale").join("lazy-refs")
}

/// Read the list. A missing file is an empty list. A line that does not parse
/// is skipped: fewer entries only makes `fsck` stricter.
pub fn load(repo_root: &Path) -> LazyRefs {
    let Ok(text) = std::fs::read_to_string(file(repo_root)) else {
        return LazyRefs::new();
    };
    text.lines()
        .filter_map(|line| {
            let (name, oid) = line.rsplit_once(' ')?;
            Some((name.to_string(), Oid::from_hex(oid.trim()).ok()?))
        })
        .collect()
}

/// Replace the list. An empty list removes the file.
pub fn save(repo_root: &Path, refs: &LazyRefs) -> std::io::Result<()> {
    let path = file(repo_root);
    if refs.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let mut text = String::new();
    for (name, oid) in refs {
        text.push_str(&format!("{name} {}\n", oid.to_hex()));
    }
    crate::atomic_write::write_atomic(&path, text.as_bytes())
}

/// Change the list under `.takewhale/lazy-refs.lock`, so two commands at once
/// cannot drop each other's entries. Saves only a list that changed. `change`
/// runs with the lock held: no network I/O in it.
pub fn update(repo_root: &Path, change: impl FnOnce(&mut LazyRefs)) -> std::io::Result<()> {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(repo_root.join(".takewhale").join("lazy-refs.lock"))?;
    lock.lock()?;
    let mut refs = load(repo_root);
    let before = refs.clone();
    change(&mut refs);
    if refs == before {
        return Ok(());
    }
    save(repo_root, &refs)
}

/// Drop one entry (the tracking ref was deleted).
pub fn forget(repo_root: &Path, ref_name: &str) -> std::io::Result<()> {
    update(repo_root, |refs| {
        refs.remove(ref_name);
    })
}

/// Drop the entries in `held` (a tracking ref and the commit it names, found
/// held by the caller), unless another command listed a new commit for that
/// ref meanwhile. The caller probes before: the store may be remote.
pub fn prune(repo_root: &Path, held: Vec<(String, Oid)>) -> std::io::Result<()> {
    if held.is_empty() {
        return Ok(());
    }
    update(repo_root, |refs| {
        for (name, oid) in held {
            if refs.get(&name) == Some(&oid) {
                refs.remove(&name);
            }
        }
    })
}

fn incoming_file(repo_root: &Path) -> PathBuf {
    repo_root.join(".takewhale").join("incoming")
}

/// The tips whose download was started and not finished (#260). A line that
/// does not parse is skipped here; [`incoming_empty`] still counts it.
pub fn load_incoming(repo_root: &Path) -> BTreeSet<Oid> {
    let Ok(text) = std::fs::read_to_string(incoming_file(repo_root)) else {
        return BTreeSet::new();
    };
    text.lines()
        .filter_map(|line| Oid::from_hex(line.trim()).ok())
        .collect()
}

/// Whether no download is unfinished: the file is absent, or holds only
/// blanks. A file that cannot be read, or holds a line that does not parse,
/// is not empty, so the caller walks instead of trusting a tip.
pub fn incoming_empty(repo_root: &Path) -> bool {
    match std::fs::read_to_string(incoming_file(repo_root)) {
        Ok(text) => text.trim().is_empty(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

/// Change the unfinished-download list under `.takewhale/incoming.lock`, as
/// [`update`] does for the lazy list. An empty list removes the file.
pub fn update_incoming(
    repo_root: &Path,
    change: impl FnOnce(&mut BTreeSet<Oid>),
) -> std::io::Result<()> {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(repo_root.join(".takewhale").join("incoming.lock"))?;
    lock.lock()?;
    let mut tips = load_incoming(repo_root);
    let before = tips.clone();
    change(&mut tips);
    if tips == before {
        return Ok(());
    }
    let path = incoming_file(repo_root);
    if tips.is_empty() {
        return match std::fs::remove_file(&path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        };
    }
    let mut text = String::new();
    for tip in &tips {
        text.push_str(&tip.to_hex());
        text.push('\n');
    }
    crate::atomic_write::write_atomic(&path, text.as_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_garbage_lines_are_skipped() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".takewhale")).unwrap();
        assert!(load(dir.path()).is_empty(), "missing file is empty");

        let oid = Oid::hash(b"x");
        let mut refs = LazyRefs::new();
        refs.insert("refs/remotes/origin/a b".to_string(), oid);
        save(dir.path(), &refs).unwrap();
        assert_eq!(load(dir.path()), refs);

        let path = file(dir.path());
        let mut text = std::fs::read_to_string(&path).unwrap();
        text.push_str("no-separator\nrefs/remotes/origin/z nothex\n");
        std::fs::write(&path, text).unwrap();
        assert_eq!(load(dir.path()), refs, "bad lines must be ignored");

        save(dir.path(), &LazyRefs::new()).unwrap();
        assert!(!path.exists(), "empty list removes the file");
    }

    #[test]
    fn incoming_round_trip_and_a_bad_line_is_not_empty() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".takewhale")).unwrap();
        assert!(incoming_empty(root) && load_incoming(root).is_empty());
        let (a, b) = (Oid::hash(b"a"), Oid::hash(b"b"));
        update_incoming(root, |t| {
            t.insert(a);
            t.insert(b);
        })
        .unwrap();
        assert!(!incoming_empty(root));
        assert_eq!(load_incoming(root), BTreeSet::from([a, b]));
        update_incoming(root, |t| {
            t.remove(&a);
            t.remove(&b);
        })
        .unwrap();
        assert!(!incoming_file(root).exists(), "empty list removes the file");

        std::fs::write(incoming_file(root), "nothex\n").unwrap();
        assert!(load_incoming(root).is_empty());
        assert!(
            !incoming_empty(root),
            "a line that does not parse is not empty"
        );
    }

    #[test]
    fn prune_keeps_an_entry_listed_again_for_another_commit() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        std::fs::create_dir_all(root.join(".takewhale")).unwrap();
        let mut refs = LazyRefs::new();
        refs.insert("refs/remotes/origin/a".to_string(), Oid::hash(b"new"));
        refs.insert("refs/remotes/origin/b".to_string(), Oid::hash(b"b"));
        save(root, &refs).unwrap();
        prune(
            root,
            vec![
                ("refs/remotes/origin/a".to_string(), Oid::hash(b"old")),
                ("refs/remotes/origin/b".to_string(), Oid::hash(b"b")),
            ],
        )
        .unwrap();
        let left = load(root);
        assert_eq!(left.len(), 1);
        assert!(left.contains_key("refs/remotes/origin/a"));
    }

    /// Two commands must not rewrite the list at once.
    #[test]
    fn a_change_waits_for_the_list_lock() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_path_buf();
        std::fs::create_dir_all(root.join(".takewhale")).unwrap();
        let mut refs = LazyRefs::new();
        refs.insert("refs/remotes/origin/a".to_string(), Oid::hash(b"a"));
        save(&root, &refs).unwrap();

        let held = std::fs::File::create(root.join(".takewhale").join("lazy-refs.lock")).unwrap();
        held.lock().unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let other = root.clone();
        let t = std::thread::spawn(move || {
            forget(&other, "refs/remotes/origin/a").unwrap();
            tx.send(()).unwrap();
        });
        let early = rx.recv_timeout(std::time::Duration::from_millis(500));
        held.unlock().unwrap();
        t.join().unwrap();
        assert!(early.is_err(), "the list was rewritten while it was locked");
        assert!(load(&root).is_empty());
    }
}
