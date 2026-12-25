// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! `--help` must describe what the command really does. Found by the 0.9 docs
//! truth-up: `lock` help promised a `$USER` fallback the code never uses, and
//! `--continue` was hidden from the help of every command that stops on a
//! conflict, though `merge --help`'s own examples use it.

use assert_cmd::Command;

#[allow(deprecated)]
fn help(args: &[&str]) -> String {
    let out = Command::cargo_bin("takewhale")
        .unwrap()
        .args(args)
        .arg("--help")
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?} --help failed");
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn lock_help_does_not_promise_a_user_name_fallback() {
    for args in [&["lock", "create"][..], &["lock", "unlock"][..]] {
        let text = help(args);
        assert!(
            !text.contains("$USER"),
            "{args:?} help must not promise a $USER fallback: {text}"
        );
    }
    let create = help(&["lock", "create"]);
    assert!(
        create.contains("~/.takewhaleconfig"),
        "lock create help must name the user-wide author: {create}"
    );
    assert!(
        create.contains("never guessed"),
        "lock create help must say the owner is never guessed: {create}"
    );
}

#[test]
fn commands_that_stop_on_a_conflict_list_continue() {
    // The options list, not just the examples at the end, must show it.
    // `pull --continue` stays hidden: it only exists to point you at `merge --continue`.
    for cmd in ["merge", "rebase", "cherry-pick", "revert"] {
        let text = help(&[cmd]);
        let listed = text
            .lines()
            .any(|l| l.trim_start().starts_with("--continue"));
        assert!(listed, "{cmd} options must list --continue: {text}");
    }
}

/// #212: `switch` works like `checkout`, and both are named in the help.
#[test]
#[allow(deprecated)]
fn switch_and_checkout_are_listed_and_switch_switches() {
    let dir = tempfile::TempDir::new().unwrap();
    let p = dir.path();
    let run = |args: &[&str]| {
        Command::cargo_bin("takewhale")
            .unwrap()
            .env("TAKEWHALE_AUTHOR_NAME", "T")
            .env("TAKEWHALE_AUTHOR_EMAIL", "t@example.com")
            .args(args)
            .current_dir(p)
            .output()
            .unwrap()
    };
    assert!(run(&["init", "-q"]).status.success());
    std::fs::write(p.join("a.txt"), "a").unwrap();
    assert!(run(&["add", "a.txt"]).status.success());
    assert!(run(&["commit", "-m", "one"]).status.success());
    assert!(run(&["branch", "create", "side"]).status.success());
    let out = run(&["switch", "side"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(
        std::fs::read_to_string(p.join(".takewhale/HEAD"))
            .unwrap()
            .contains("side")
    );
    assert!(
        run(&["switch", "-c", "third"]).status.success(),
        "switch -c creates and switches"
    );
    // A global option's value is not read as the command.
    assert!(
        run(&["--log-format", "json", "switch", "side"])
            .status
            .success()
    );
    assert!(
        run(&["branch", "checkout", "main"]).status.success(),
        "branch checkout still works"
    );
    for text in [
        help(&[]),
        String::from_utf8_lossy(&run(&[]).stdout).into_owned(),
    ] {
        assert!(
            text.contains("checkout") && text.contains("switch"),
            "help must name checkout and switch: {text}"
        );
    }
}

/// #219: a subcommand's help leads with its own options; the options every
/// command shares come after, under "Global options", and include --machine.
#[test]
fn subcommand_help_puts_global_options_last() {
    for args in [
        &["tag", "--help"][..],
        &["tag", "create", "--help"],
        &["branch", "delete", "--help"],
        &["status", "--help"],
        &["add", "--help"],
    ] {
        let out = Command::cargo_bin("takewhale")
            .unwrap()
            .args(args)
            .output()
            .unwrap();
        let help = String::from_utf8_lossy(&out.stdout);
        let global = help
            .find("Global options:")
            .unwrap_or_else(|| panic!("{args:?}: no Global options heading:\n{help}"));
        let tail = &help[global..];
        for flag in ["--machine", "--repository", "--color", "--log-format"] {
            assert!(
                tail.contains(flag),
                "{args:?}: {flag} not under Global options:\n{help}"
            );
        }
        let head = &help[..global];
        assert!(
            !head.contains("--machine"),
            "{args:?}: --machine before the command's own options:\n{help}"
        );
        assert!(
            !head.contains("--log-format"),
            "{args:?}: --log-format before the command's own options:\n{help}"
        );
    }
}
