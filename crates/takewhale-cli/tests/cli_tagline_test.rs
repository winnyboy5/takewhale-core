// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! #190: Takewhale is not Git, so neither its help nor its bare header may
//! call it "Git for Media Files". Both show the one tagline.

use assert_cmd::Command;

const TAGLINE: &str = "Version control for media and large files";

#[allow(deprecated)]
fn takewhale() -> Command {
    Command::cargo_bin("takewhale").unwrap()
}

#[test]
fn help_and_the_bare_header_show_the_tagline() {
    let dir = tempfile::TempDir::new().unwrap();
    for args in [&["--help"][..], &[][..]] {
        let out = takewhale()
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            text.contains(TAGLINE),
            "{args:?} must show the tagline: {text}"
        );
        assert!(
            !text.to_lowercase().contains("git for media"),
            "{args:?} must not call Takewhale Git: {text}"
        );
    }
}
