// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #216: commit, branch create and tag create print one style: the ✅ line
//! with a short id (7 hex), the full id with -v.

use assert_cmd::Command;
use std::fs;
use tempfile::TempDir;

fn tw(dir: &std::path::Path, args: &[&str]) -> String {
    let out = Command::cargo_bin("takewhale")
        .unwrap()
        .current_dir(dir)
        .env("TAKEWHALE_AUTHOR_NAME", "T")
        .env("TAKEWHALE_AUTHOR_EMAIL", "t@example.com")
        .args(args)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// The id after `marker` on the line that has it.
fn id_after(text: &str, marker: &str) -> String {
    let line = text
        .lines()
        .find(|l| l.contains(marker))
        .unwrap_or_else(|| panic!("no {marker:?} in {text}"));
    line.split(marker).nth(1).unwrap().trim().to_string()
}

#[test]
fn create_lines_share_one_style_and_a_short_id() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    tw(d, &["init", "-q", "."]);
    fs::write(d.join("a.txt"), "a").unwrap();
    tw(d, &["add", "a.txt"]);
    let c = tw(d, &["commit", "-m", "one"]);
    assert!(c.contains("✅ Created commit "), "{c}");
    let id = id_after(&c, "Created commit ");
    assert_eq!(id.len(), 7, "{c}");
    let b = tw(d, &["branch", "create", "b"]);
    assert_eq!(id_after(&b, "Created branch 'b' at "), id, "{b}");
    let t1 = tw(d, &["tag", "create", "v1"]);
    assert!(t1.contains("✅ Created lightweight tag 'v1' at "), "{t1}");
    assert_eq!(id_after(&t1, "tag 'v1' at "), id, "{t1}");
    // -v gives the full id.
    let full = tw(d, &["branch", "create", "c", "-v"]);
    let long = id_after(&full, "Created branch 'c' at ");
    assert_eq!(long.len(), 64, "{full}");
    assert!(long.starts_with(&id));
    // The short id works as a revision.
    tw(d, &["branch", "create", "d", &id]);
}

#[test]
fn cherry_pick_prints_a_seven_digit_id() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    tw(d, &["init", "-q", "."]);
    fs::write(d.join("a.txt"), "a").unwrap();
    tw(d, &["add", "a.txt"]);
    tw(d, &["commit", "-m", "one"]);
    tw(d, &["branch", "switch", "-c", "side"]);
    fs::write(d.join("b.txt"), "b").unwrap();
    tw(d, &["add", "b.txt"]);
    tw(d, &["commit", "-m", "two"]);
    tw(d, &["branch", "switch", "main"]);
    let out = tw(d, &["cherry-pick", "side"]);
    for marker in [
        "Starting cherry-pick on branch at ",
        "Applying commit ",
        "Created commit ",
    ] {
        assert_eq!(id_after(&out, marker).len(), 7, "{out}");
    }
}

/// Run a printed `takewhale ...` command exactly as printed.
fn run_printed(d: &std::path::Path, command: &str) -> String {
    let words: Vec<&str> = command.split_whitespace().collect();
    assert_eq!(words[0], "takewhale", "{command}");
    tw(d, &words[1..])
}

/// A label carries 7 digits; a command to paste carries the whole id, and
/// brings the commit back when run as printed.
#[test]
fn labels_are_seven_digits_and_undo_commands_carry_the_full_id() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    tw(d, &["init", "-q", "."]);
    fs::write(d.join("a.txt"), "a").unwrap();
    tw(d, &["add", "a.txt"]);
    let c = tw(d, &["commit", "-m", "one", "-v"]);
    let one = id_after(&c, "Created commit ");

    let b = tw(d, &["branch", "create", "b"]);
    assert_eq!(id_after(&b, "Created branch 'b' at "), one[..7], "{b}");
    let g = tw(d, &["tag", "create", "v1"]);
    assert_eq!(id_after(&g, "tag 'v1' at "), one[..7], "{g}");
    let g = tw(d, &["tag", "delete", "--yes", "v1"]);
    assert!(g.contains(&format!("(was {one})")), "{g}");

    fs::write(d.join("a.txt"), "b").unwrap();
    tw(d, &["add", "a.txt"]);
    let c = tw(d, &["commit", "-m", "two", "-v"]);
    let two = id_after(&c, "Created commit ");

    let gone = tw(d, &["branch", "delete", "b"]);
    let line = format!("(was {one}); undo: takewhale branch create b {one}");
    assert!(gone.contains(&line), "{gone}");
    run_printed(d, &id_after(&gone, "undo: "));

    let r = tw(d, &["reset", "--hard", "b", "-v"]);
    assert!(r.contains(&format!("Resetting to {one}")), "{r}");
    assert!(r.contains(&format!("HEAD is now at {one}")), "{r}");
    let back = run_printed(d, &id_after(&r, "undo: "));
    assert!(
        back.contains(&format!("HEAD is now at {}", &two[..7])),
        "{back}"
    );
    assert_eq!(fs::read_to_string(d.join("a.txt")).unwrap(), "b");
}

/// #216: `gc` on a clean repository prints one summary line; the phases
/// and the statistics table come with -v.
#[test]
fn gc_prints_one_line_by_default_and_the_table_with_v() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    tw(d, &["init", "-q", "."]);
    fs::write(d.join("a.txt"), "a").unwrap();
    tw(d, &["add", "a.txt"]);
    tw(d, &["commit", "-m", "one"]);
    let out = tw(d, &["gc"]);
    let lines: Vec<&str> = out.lines().filter(|l| !l.trim().is_empty()).collect();
    assert_eq!(lines.len(), 1, "{out}");
    assert!(lines[0].starts_with("✅ gc: checked "), "{out}");
    assert!(lines[0].contains("removed 0, freed 0 bytes"), "{out}");
    let dry = tw(d, &["gc", "--dry-run"]);
    assert!(dry.contains("would remove 0, would free 0 bytes"), "{dry}");
    let v = tw(d, &["gc", "-v"]);
    assert!(v.contains("Building reachability graph"), "{v}");
    assert!(v.contains("=== GC Statistics ==="), "{v}");
}

/// The lines that only name a commit use the short id too.
#[test]
fn show_compare_and_status_lines_use_a_short_id() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    tw(d, &["init", "-q", "."]);
    fs::write(d.join("a.txt"), "a").unwrap();
    tw(d, &["add", "a.txt"]);
    let one = id_after(&tw(d, &["commit", "-m", "one", "-v"]), "Created commit ");
    fs::write(d.join("a.txt"), "b").unwrap();
    tw(d, &["add", "a.txt"]);
    let two = id_after(&tw(d, &["commit", "-m", "two", "-v"]), "Created commit ");
    tw(d, &["tag", "create", "v1"]);
    fs::write(d.join("a.txt"), "c").unwrap();
    tw(d, &["stash", "push"]);

    let check = |args: &[&str], full: &str| {
        let out = tw(d, args);
        assert!(out.contains(&full[..7]), "{args:?}: {out}");
        assert!(!out.contains(&full[..8]), "{args:?}: {out}");
    };
    check(&["tag", "show", "v1"], &two);
    check(&["branch", "show", "main"], &two);
    check(&["diff", &one, &two], &one);
    check(&["diff", &one, &two], &two);
    // A stash is a commit of its own, so only the length of its id is known.
    let shown = tw(d, &["stash", "show"]);
    assert_eq!(id_after(&shown, "Commit: ").len(), 7, "{shown}");

    // HEAD holding an id directly is a detached HEAD.
    fs::copy(
        d.join(".takewhale/refs/heads/main"),
        d.join(".takewhale/HEAD"),
    )
    .unwrap();
    check(&["status"], &two);
    check(&["status", "-sb"], &two);
}

/// A listing and the other id lines follow `-v` too.
#[test]
fn branch_list_and_revert_show_the_full_id_with_v() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    tw(d, &["init", "-q", "."]);
    fs::write(d.join("a.txt"), "a").unwrap();
    tw(d, &["add", "a.txt"]);
    let c = tw(d, &["commit", "-m", "one", "-v"]);
    let full = id_after(&c, "Created commit ");
    let list = tw(d, &["branch", "list", "-v"]);
    assert!(list.contains(&full), "{list}");
    for args in [&["log", "--oneline", "-v"][..], &["reflog", "-v"]] {
        let out = tw(d, args);
        assert!(out.contains(&full), "{args:?}: {out}");
    }
    fs::write(d.join("a.txt"), "b").unwrap();
    tw(d, &["add", "a.txt"]);
    tw(d, &["commit", "-m", "two"]);
    let r = tw(d, &["revert", "HEAD", "-v"]);
    assert_eq!(id_after(&r, "Created revert commit: ").len(), 64, "{r}");
}

/// Printing an id never needs storage: a tag is written or deleted when object
/// storage cannot be opened.
#[test]
fn tag_create_and_delete_do_not_need_storage() {
    let t = TempDir::new().unwrap();
    let d = t.path();
    tw(d, &["init", "-q", "."]);
    fs::write(d.join("a.txt"), "a").unwrap();
    tw(d, &["add", "a.txt"]);
    let c = tw(d, &["commit", "-m", "one", "-v"]);
    let id = id_after(&c, "Created commit ");
    // An S3 store with no credentials: every open of it fails.
    fs::write(
        d.join(".takewhale/config.toml"),
        "[storage]\nbackend = \"s3\"\nbucket = \"my-bucket\"\nregion = \"us-east-1\"\n",
    )
    .unwrap();
    let g = tw(d, &["tag", "create", "v1"]);
    assert_eq!(id_after(&g, "tag 'v1' at "), id[..7], "{g}");
    let g = tw(d, &["tag", "delete", "--yes", "v1"]);
    assert!(g.contains(&format!("(was {id})")), "{g}");
    tw(d, &["tag", "create", "v2", "--quiet"]);
    tw(d, &["--machine", "tag", "delete", "--yes", "v2"]);
}
