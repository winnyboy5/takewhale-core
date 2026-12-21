//! #216: commit, branch create and tag create print one style: the ✅ line
//! with a short id (12 hex, safe to paste back), the full id with -v.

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
    assert_eq!(id.len(), 12, "{c}");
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
