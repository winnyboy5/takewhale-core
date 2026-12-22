// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #213: common git forms that Takewhale spells differently print a one-line
//! tip naming the Takewhale command, or say the form is not supported.

use assert_cmd::Command;
use predicates::prelude::*;

fn takewhale() -> Command {
    Command::cargo_bin("takewhale").unwrap()
}

fn tip(args: &[&str], want: &str) {
    takewhale()
        .args(args)
        .assert()
        .failure()
        .stderr(predicate::str::contains(want));
}

#[test]
fn branch_delete_and_rename_flags_point_to_the_subcommands() {
    for flag in ["-d", "-D", "--delete"] {
        tip(
            &["branch", flag, "x"],
            "tip: to delete a branch: takewhale branch delete <name> (add -D to force)",
        );
    }
    // bare `branch -d` is rewritten to `branch list -d` before parsing;
    // the tip reads the args as typed. A global flag first still counts.
    tip(
        &["branch", "-d"],
        "tip: to delete a branch: takewhale branch delete <name>",
    );
    tip(
        &["branch", "-q", "-d", "x"],
        "tip: to delete a branch: takewhale branch delete <name>",
    );
    for flag in ["-m", "-M", "--move"] {
        tip(
            &["branch", flag, "a", "b"],
            "tip: to rename a branch: takewhale branch rename [<old>] <new>",
        );
    }
}

#[test]
fn rm_mv_clean_and_amend_say_what_to_do_instead() {
    tip(
        &["rm", "f"],
        "tip: takewhale has no rm: delete the file, then save the removal with takewhale add <path>",
    );
    tip(
        &["mv", "a", "b"],
        "tip: takewhale has no mv: move the file, then stage both paths with takewhale add <old> <new>",
    );
    tip(
        &["clean"],
        "tip: takewhale has no clean: to delete new files, use takewhale restore --delete-new -- <files>",
    );
    tip(
        &["commit", "--amend"],
        "tip: commit --amend is not supported: save the fix as a new version with takewhale commit",
    );
}

#[test]
fn machine_mode_puts_the_tip_in_the_error_message() {
    takewhale()
        .args(["--machine", "branch", "-d", "x"])
        .assert()
        .failure()
        .stdout(predicate::str::contains("invalid_args"))
        .stdout(predicate::str::contains("takewhale branch delete <name>"));
}

#[test]
fn other_usage_errors_get_no_git_tip() {
    takewhale()
        .args(["branch", "--nope"])
        .assert()
        .failure()
        .stderr(predicate::str::contains("tip: to delete").not())
        .stderr(predicate::str::contains("takewhale has no").not());
}

/// #211: a bare name after `tag`, `lock` or `branch` no longer creates
/// anything; all three refuse it the same way and name the `create` form.
#[test]
fn bare_names_after_tag_lock_and_branch_create_nothing() {
    let t = tempfile::TempDir::new().unwrap();
    takewhale()
        .args(["init", "-q", "."])
        .current_dir(t.path())
        .assert()
        .success();
    std::fs::write(t.path().join("a.txt"), "a").unwrap();
    for args in [&["add", "a.txt"][..], &["commit", "-m", "one"]] {
        takewhale()
            .args(args)
            .env("TAKEWHALE_AUTHOR_NAME", "T")
            .env("TAKEWHALE_AUTHOR_EMAIL", "t@example.com")
            .current_dir(t.path())
            .assert()
            .success();
    }
    for (cmd, want) in [
        ("tag", "tip: to make a tag: takewhale tag create <name>"),
        (
            "branch",
            "tip: to make a branch: takewhale branch create <name>",
        ),
        ("lock", "tip: to lock a file: takewhale lock create <path>"),
    ] {
        let name = if cmd == "lock" { "a.txt" } else { "v2" };
        takewhale()
            .args([cmd, name])
            .current_dir(t.path())
            .assert()
            .code(2)
            .stderr(predicate::str::contains(want));
    }
    takewhale()
        .args(["tag", "list"])
        .current_dir(t.path())
        .assert()
        .success()
        .stdout(predicate::str::contains("v2").not());
}

/// A typo of a verb keeps clap's own suggestion and gets no "create" tip;
/// global flags with values before nothing else still list.
#[test]
fn verb_typos_get_no_create_tip_and_flags_still_list() {
    let t = tempfile::TempDir::new().unwrap();
    takewhale()
        .args(["init", "-q", "."])
        .current_dir(t.path())
        .assert()
        .success();
    takewhale()
        .args(["tag", "delte", "v1"])
        .current_dir(t.path())
        .assert()
        .code(2)
        .stderr(predicate::str::contains("delete"))
        .stderr(predicate::str::contains("tag create").not());
    takewhale()
        .args(["tag", "-C", t.path().to_str().unwrap()])
        .assert()
        .success();
}

/// #211: the tip survives global flags that take a value, spelled either way.
#[test]
fn create_tip_skips_global_flags_and_their_values() {
    let t = tempfile::TempDir::new().unwrap();
    takewhale()
        .args(["init", "-q", "."])
        .current_dir(t.path())
        .assert()
        .success();
    let dir = t.path().to_str().unwrap();
    let attached = format!("-C{dir}");
    let long = format!("--repository={dir}");
    let grouped = format!("-qC{dir}");
    for flags in [
        &["-C", dir][..],
        &["--repository", dir],
        &["--color", "never"],
        &["--log-format", "json"],
        &[attached.as_str()],
        &[long.as_str()],
        &["--color=never"],
        &["--log-format=json"],
        &["-qv"],
        &["-qC", dir],
        &[grouped.as_str()],
    ] {
        for (cmd, want) in [
            ("tag", "takewhale tag create <name>"),
            ("lock", "takewhale lock create <path>"),
        ] {
            takewhale()
                .arg(cmd)
                .args(flags)
                .arg("v2")
                .current_dir(t.path())
                .assert()
                .code(2)
                .stderr(predicate::str::contains(want));
        }
    }
    takewhale()
        .args(["--machine", "tag", "v2"])
        .current_dir(t.path())
        .assert()
        .code(2)
        .stdout(predicate::str::contains("takewhale tag create <name>"));
}
