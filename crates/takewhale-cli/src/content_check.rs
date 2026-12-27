// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! `verify <commit>`: read every file the commits hold and check it against
//! its id. One file at a time, streamed.

use std::collections::HashSet;
use std::pin::Pin;
use std::task::{Context, Poll};
use takewhale_versioning::hash::Hasher;
use takewhale_versioning::{Commit, FileMode, ObjectDatabase, Oid, Tree};

/// Keeps only the running hash of what is written to it.
struct HashSink(Hasher);

impl tokio::io::AsyncWrite for HashSink {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<std::io::Result<usize>> {
        self.0.update(buf);
        Poll::Ready(Ok(buf.len()))
    }

    fn poll_flush(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }

    fn poll_shutdown(self: Pin<&mut Self>, _: &mut Context<'_>) -> Poll<std::io::Result<()>> {
        Poll::Ready(Ok(()))
    }
}

/// One line per file whose content is damaged. Missing commits, trees and
/// files are left to the existence check, which reports them.
pub async fn check_contents(odb: &ObjectDatabase, commits: &[Oid]) -> Vec<String> {
    ObjectDatabase::one_pass(async {
        let mut problems = Vec::new();
        let mut seen = HashSet::new();
        for commit_oid in commits {
            let Ok(data) = odb.read(commit_oid).await else {
                continue;
            };
            let Ok(commit) = Commit::deserialize(&data) else {
                continue;
            };
            let mut trees = vec![commit.tree];
            while let Some(tree_oid) = trees.pop() {
                if !seen.insert(tree_oid) {
                    continue;
                }
                let Ok(data) = odb.read(&tree_oid).await else {
                    continue;
                };
                let Ok(tree) = Tree::deserialize(&data) else {
                    continue;
                };
                for entry in tree.iter() {
                    if entry.mode == FileMode::Directory {
                        trees.push(entry.oid);
                        continue;
                    }
                    if !seen.insert(entry.oid) || matches!(odb.exists(&entry.oid).await, Ok(false))
                    {
                        continue;
                    }
                    let mut sink = HashSink(Hasher::new());
                    let read = odb.stream_object_to(&entry.oid, &mut sink).await;
                    let problem = match read {
                        Err(e) => format!("cannot be read: {e:#}"),
                        Ok(_) => {
                            if Oid::from_bytes(sink.0.finalize()) == entry.oid {
                                continue;
                            }
                            "does not match its checksum".to_string()
                        }
                    };
                    problems.push(format!(
                        "{commit_oid}: content of '{}' {problem}",
                        entry.name
                    ));
                }
            }
        }
        problems
    })
    .await
}
