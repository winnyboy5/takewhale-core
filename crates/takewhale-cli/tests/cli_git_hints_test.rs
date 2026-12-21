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
