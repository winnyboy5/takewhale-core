// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy

//! Shared output formatting utilities for CLI commands.
//!
//! This module provides consistent, colored output formatting with emoji indicators
//! for all Takewhale CLI commands. It ensures a unified user experience across the
//! entire application.
//!
//! # Examples
//!
//! ```rust,ignore
//! use takewhale_cli::output;
//!
//! // Success message
//! output::success("Repository initialized successfully");
//!
//! // Error message
//! output::error("Failed to read configuration file");
//!
//! // Info message
//! output::info("Analyzing repository structure...");
//!
//! // Detail line (key-value pair)
//! output::detail("Branch", "main");
//! output::detail("Commits", "42");
//! ```

use console::style;
use serde::Serialize;
use std::sync::atomic::{AtomicBool, Ordering};

/// Version of the `--machine` stdout envelope. Bump only on incompatible change.
pub const MACHINE_CONTRACT_VERSION: u32 = 1;

static MACHINE_MODE: AtomicBool = AtomicBool::new(false);
static VERBOSE: AtomicBool = AtomicBool::new(false);
static QUIET: AtomicBool = AtomicBool::new(false);

/// The global `-v` (main sets it once). Commands with a local `-v` OR theirs in.
pub fn set_verbose(on: bool) {
    VERBOSE.store(on, Ordering::Relaxed);
}

pub fn verbose() -> bool {
    VERBOSE.load(Ordering::Relaxed)
}

/// The global `-q`, for code shared by commands that has no flag of its own.
pub fn set_quiet(on: bool) {
    QUIET.store(on, Ordering::Relaxed);
}

pub fn quiet() -> bool {
    QUIET.load(Ordering::Relaxed)
}

/// #216: how a label names an id: 7 hex digits, the full id with `-v`. An id
/// inside a command to paste, or in "(was ...)" after a delete, is printed in
/// full without this: it may be the last trace of that commit.
pub fn short_id(hex: &str, verbose: bool) -> &str {
    if verbose || self::verbose() || hex.len() <= 7 {
        hex
    } else {
        &hex[..7]
    }
}

pub fn set_machine_mode(on: bool) {
    MACHINE_MODE.store(on, Ordering::Relaxed);
}

/// `--machine`: stdout carries exactly one JSON envelope, human output is silent.
pub fn machine_mode() -> bool {
    MACHINE_MODE.load(Ordering::Relaxed)
}

/// A prompt was reached in machine mode: the caller (a GUI) must collect the
/// input itself and re-run the command with it supplied.
#[derive(Debug)]
pub struct NeedsInput(pub String);

impl std::fmt::Display for NeedsInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "input required: {}", self.0)
    }
}

impl std::error::Error for NeedsInput {}

/// Call before any interactive prompt; errors with `NeedsInput` in machine mode.
pub fn ensure_interactive(what: &str) -> anyhow::Result<()> {
    if machine_mode() {
        return Err(NeedsInput(what.to_string()).into());
    }
    Ok(())
}

/// A y/N prompt can run: dialoguer reads stdin and draws on stderr, so both
/// must be terminals. Checking stdin alone lets a console-stdin run with
/// redirected output reach dialoguer, which fails with a bare "not a terminal".
pub fn can_prompt() -> bool {
    use std::io::IsTerminal;
    std::io::stdin().is_terminal() && std::io::stderr().is_terminal()
}

/// Call before a dialoguer prompt that has another way in: with no terminal
/// the command stops and `hint` names that way (#116), instead of dialoguer's
/// bare "not a terminal".
pub fn require_prompt(hint: &str) -> anyhow::Result<()> {
    if !can_prompt() {
        anyhow::bail!("Not a terminal; {hint}.");
    }
    Ok(())
}

/// Ask before `operation` throws away uncommitted work in `files`, unless
/// `yes` or there is nothing to lose (#208). Machine mode gives `needs_input`
/// (callers that already asked pass `--yes`); with no terminal the command
/// refuses and names `--yes`. Lists at most 10 files.
pub fn confirm_discard(
    yes: bool,
    files: &[std::path::PathBuf],
    operation: &str,
    note: &str,
) -> anyhow::Result<()> {
    confirm_loss(
        yes,
        files,
        operation,
        "discard uncommitted changes to",
        "discard these files",
        "Discard these changes? This cannot be undone.",
        note,
    )
}

/// [`confirm_discard`] with the wording spelled out: the list reads
/// `"{operation} would {loss}:"`, a non-terminal is told to "pass --yes to
/// {act}", and a terminal is asked `question`.
pub fn confirm_loss(
    yes: bool,
    files: &[std::path::PathBuf],
    operation: &str,
    loss: &str,
    act: &str,
    question: &str,
    note: &str,
) -> anyhow::Result<()> {
    if yes || files.is_empty() {
        return Ok(());
    }
    ensure_interactive(&format!("{operation} confirmation (pass --yes)"))?;
    let mut list = String::new();
    for f in files.iter().take(10) {
        list.push_str(&format!("  {}\n", f.display()));
    }
    if files.len() > 10 {
        list.push_str(&format!("  ... and {} more\n", files.len() - 10));
    }
    // `note`: more to say about the files, empty or ending in a newline.
    let what = format!("{operation} would {loss}:\n{list}{note}");
    if !can_prompt() {
        anyhow::bail!("{what}Not a terminal; pass --yes to {act}.");
    }
    eprint!("{what}");
    let confirmed = dialoguer::Confirm::new()
        .with_prompt(question)
        .default(false)
        .interact()?;
    if !confirmed {
        anyhow::bail!("cancelled; nothing was changed");
    }
    Ok(())
}

static SECRET_STDIN: AtomicBool = AtomicBool::new(false);

/// `--secret-stdin` (requires `--machine`): secret prompts read one line each
/// from stdin instead of failing with `needs_input`.
pub fn set_secret_stdin(on: bool) {
    SECRET_STDIN.store(on, Ordering::Relaxed);
}

/// `--secret-stdin` was given: the caller is supplying a passphrase.
pub fn secret_stdin() -> bool {
    SECRET_STDIN.load(Ordering::Relaxed)
}

/// The only way a secret (passphrase, password, recovery code) enters the
/// process in machine mode: never argv, never env. With `--secret-stdin`,
/// reads exactly one line from stdin (trailing newline stripped) into a
/// zeroizing buffer; without it, `Ok(None)` so the caller falls through to
/// its prompt, which fails with `needs_input` in machine mode.
pub fn read_secret_line(
    what: &str,
) -> anyhow::Result<Option<takewhale_security::Zeroizing<String>>> {
    use std::io::BufRead;
    if !SECRET_STDIN.load(Ordering::Relaxed) {
        return Ok(None);
    }
    let mut line = takewhale_security::Zeroizing::new(String::new());
    let n = std::io::stdin()
        .lock()
        .read_line(&mut line)
        .map_err(|e| CodedError::new("invalid_args", format!("reading {what} from stdin: {e}")))?;
    if n == 0 {
        return Err(CodedError::new(
            "invalid_args",
            format!("--secret-stdin given but stdin was empty ({what})"),
        )
        .into());
    }
    while line.ends_with(['\n', '\r']) {
        line.pop();
    }
    Ok(Some(line))
}

/// An error that carries its own envelope code (e.g. `invalid_args`).
#[derive(Debug)]
pub struct CodedError {
    pub code: &'static str,
    pub message: String,
    /// Goes under `details` in the `--machine` envelope.
    pub details: Option<String>,
}

impl CodedError {
    pub fn new(code: &'static str, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            details: None,
        }
    }

    pub fn with_details(mut self, details: impl Into<String>) -> Self {
        self.details = Some(details.into());
        self
    }
}

impl std::fmt::Display for CodedError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for CodedError {}

/// A remote name the config does not know. Coded so the app can offer "Add remote".
pub fn remote_missing(config_error: String) -> anyhow::Error {
    CodedError::new(
        "remote_missing",
        format!("{config_error}.\n\nAdd it with: takewhale remote add <name> <url>"),
    )
    .into()
}

/// An operation (rebase, cherry-pick) stopped on conflicts. Carries the paths
/// so machine mode can report them; the message is what human mode prints.
#[derive(Debug)]
pub struct ConflictStop {
    pub message: String,
    pub paths: Vec<String>,
    /// The commit being replayed when it stopped.
    pub commit: Option<String>,
}

impl std::fmt::Display for ConflictStop {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ConflictStop {}

/// Envelope error code for a failed command.
pub fn error_code(err: &anyhow::Error) -> &'static str {
    if err.chain().any(|c| c.is::<NeedsInput>()) {
        "needs_input"
    } else if let Some(c) = err.chain().find_map(|c| c.downcast_ref::<CodedError>()) {
        c.code
    } else {
        "error"
    }
}

#[derive(Serialize)]
struct OkEnvelope<'a, T: Serialize> {
    v: u32,
    ok: bool,
    data: &'a T,
    /// Auto-gc is due: the app runs `gc --auto` as its own op next.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    gc_due: bool,
}

static GC_DUE: AtomicBool = AtomicBool::new(false);

/// Machine mode: auto-gc came due, so the next success envelope says so
/// instead of the command scanning the whole repository itself.
pub fn set_gc_due() {
    GC_DUE.store(true, Ordering::Relaxed);
}

#[derive(Serialize)]
struct ErrBody<'a> {
    code: &'a str,
    message: &'a str,
    /// The raw error chain, only when `message` is a rewritten plain sentence.
    #[serde(skip_serializing_if = "Option::is_none")]
    details: Option<&'a str>,
}

#[derive(Serialize)]
struct ErrEnvelope<'a> {
    v: u32,
    ok: bool,
    error: ErrBody<'a>,
}

/// Print the success envelope as one stdout line.
pub fn emit_ok<T: Serialize>(data: &T) -> anyhow::Result<()> {
    let line = serde_json::to_string(&OkEnvelope {
        v: MACHINE_CONTRACT_VERSION,
        ok: true,
        data,
        gc_due: GC_DUE.load(Ordering::Relaxed),
    })?;
    println!("{line}");
    Ok(())
}

/// Print the failure envelope as one stdout line.
pub fn emit_err(code: &str, message: &str) {
    emit_err_details(code, message, None);
}

/// [`emit_err`] plus the raw chain under `details`.
pub fn emit_err_details(code: &str, message: &str, details: Option<&str>) {
    let line = serde_json::to_string(&ErrEnvelope {
        v: MACHINE_CONTRACT_VERSION,
        ok: false,
        error: ErrBody {
            code,
            message,
            details,
        },
    })
    .expect("error envelope serializes");
    println!("{line}");
}

/// Print a success message with green checkmark emoji.
///
/// # Examples
///
/// ```rust,ignore
/// output::success("Repository initialized successfully");
/// // Output: ✅ Repository initialized successfully
/// ```
pub fn success(msg: &str) {
    if machine_mode() {
        return;
    }
    println!("{} {}", style("✅").green().bold(), msg);
}

/// Print an error message to stderr with red X emoji.
///
/// # Examples
///
/// ```rust,ignore
/// output::error("Failed to connect to remote");
/// // Output (stderr): ❌ Failed to connect to remote
/// ```
pub fn error(msg: &str) {
    if machine_mode() {
        return;
    }
    eprintln!("{} {}", style("❌").red().bold(), msg);
}

/// Print an informational message with cyan info emoji.
///
/// # Examples
///
/// ```rust,ignore
/// output::info("Scanning for media files...");
/// // Output: ℹ️  Scanning for media files...
/// ```
pub fn info(msg: &str) {
    if machine_mode() {
        return;
    }
    println!("{} {}", style("ℹ️").cyan(), msg);
}

/// Print a warning message with yellow warning emoji.
///
/// # Examples
///
/// ```rust,ignore
/// output::warning("Large file detected (>100MB)");
/// // Output: ⚠️  Large file detected (>100MB)
/// ```
pub fn warning(msg: &str) {
    if machine_mode() {
        return;
    }
    println!("{} {}", style("⚠️").yellow(), msg);
}

/// Print a detail line with key-value formatting.
///
/// The key is displayed in regular text, and the value is highlighted in cyan.
/// This is useful for displaying configuration details or status information.
///
/// # Examples
///
/// ```rust,ignore
/// output::detail("Repository path", "/home/user/project");
/// output::detail("Initial branch", "main");
/// output::detail("Storage backend", "local");
/// // Output:
/// //   Repository path: /home/user/project
/// //   Initial branch: main
/// //   Storage backend: local
/// ```
pub fn detail(key: &str, value: &str) {
    if machine_mode() {
        return;
    }
    println!("  {}: {}", key, style(value).cyan());
}

/// Print a header message with film emoji (for Takewhale branding).
///
/// # Examples
///
/// ```rust,ignore
/// output::header("Initializing Takewhale repository...");
/// // Output: 🎬 Initializing Takewhale repository...
/// ```
pub fn header(msg: &str) {
    if machine_mode() {
        return;
    }
    println!("{} {}", style("🎬").green().bold(), msg);
}

/// Print a progress indicator message.
///
/// # Examples
///
/// ```rust,ignore
/// output::progress("Compressing media files...");
/// // Output: 🔄 Compressing media files...
/// ```
pub fn progress(msg: &str) {
    if machine_mode() {
        return;
    }
    println!("{} {}", style("🔄").cyan(), msg);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_output_functions_compile() {
        // Compile-time verification that all output functions exist
        // These don't actually test output, just ensure the API is correct
        let _ = success;
        let _ = error;
        let _ = info;
        let _ = warning;
        let _ = detail;
        let _ = header;
        let _ = progress;
    }

    #[test]
    fn needs_input_maps_to_its_code_even_with_context() {
        let plain = anyhow::anyhow!("boom");
        assert_eq!(error_code(&plain), "error");
        let needs = anyhow::Error::from(NeedsInput("passphrase".into())).context("unlocking");
        assert_eq!(error_code(&needs), "needs_input");
    }
}

/// Error text is printed to a terminal, logs and the desktop app. Drop
/// `user:password@` and any `?query` / `#fragment` (presigned URLs carry their
/// signature there) from every URL in it, and every control character (a
/// server controls part of this text). Newlines stay.
pub fn scrub(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(i) = rest.find("://") {
        let (head, tail) = rest.split_at(i + 3);
        out.push_str(head);
        let end = tail
            .find(|c: char| c.is_whitespace() || matches!(c, ')' | '"' | '\'' | '>' | '<'))
            .unwrap_or(tail.len());
        let url = &tail[..end];
        let (authority, path) = url.split_at(url.find('/').unwrap_or(url.len()));
        let host = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
        // With no path, the query sits right after the host.
        let host = host.split(['?', '#']).next().unwrap_or(host);
        let path = path.split(['?', '#']).next().unwrap_or(path);
        out.push_str(host);
        out.push_str(path);
        rest = &tail[end..];
    }
    out.push_str(rest);
    out.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect()
}

/// A stored remote URL as it may be printed. Unlike [`scrub`], the whole value
/// is known to be one URL, so no character in it ends it. Userinfo, query and
/// fragment are dropped; a URL without them is printed as stored.
pub fn bare_url(url: &str) -> String {
    let shown = match url::Url::parse(url) {
        Ok(mut u) if u.has_host() => {
            if u.username().is_empty()
                && u.password().is_none()
                && u.query().is_none()
                && u.fragment().is_none()
            {
                url.to_string()
            } else {
                // Neither can fail for a URL with a host.
                let _ = u.set_username("");
                let _ = u.set_password(None);
                u.set_query(None);
                u.set_fragment(None);
                u.to_string()
            }
        }
        // A local path, `user@host:path` or a broken URL.
        _ => match url.split_once("://") {
            // `u:pa://ss@h`, `h?t=x&next=http://y`: what looks like the scheme
            // holds a password or a query.
            Some((scheme, _)) if scheme.contains([':', '?', '@', '#']) => "...".to_string(),
            // Where a broken URL's secret ends cannot be told: show none of it.
            Some((scheme, rest)) if rest.contains(['@', '?', '#']) => format!("{scheme}://..."),
            Some(_) => url.to_string(),
            None => {
                let (slashes, rest) = url.split_at(if url.starts_with("//") { 2 } else { 0 });
                let rest = match rest.rsplit_once('@') {
                    // `user:password@host`. `C:\...` is a drive, not a user.
                    Some((userinfo, host))
                        if userinfo.split_once(':').is_some_and(|(user, rest)| {
                            !(user.contains(['/', '\\'])
                                || user.len() == 1 && rest.starts_with(['/', '\\']))
                        }) =>
                    {
                        host
                    }
                    _ => rest,
                };
                // A query can carry a token. `\\?\C:\...` is a Windows path.
                let rest = match rest.split_once('?') {
                    Some((before, _)) if !url.starts_with('\\') => before,
                    _ => rest,
                };
                format!("{slashes}{rest}")
            }
        },
    };
    shown.chars().filter(|c| !c.is_control()).collect()
}

#[cfg(test)]
mod scrub_tests {
    use super::{bare_url, scrub};

    #[test]
    fn bare_url_hides_secrets_that_end_a_url_in_free_text() {
        for (stored, shown) in [
            ("https://u:pa)ss@h/r", "https://h/r"),
            ("https://u:pa'ss@h/r", "https://h/r"),
            ("https://h/r?token=a)b", "https://h/r"),
            ("https://u:pa<ss>@h:9/r#frag", "https://h:9/r"),
            // Not a URL: no part of the password may show.
            ("https://u:pa/ss@h/r", "https://..."),
            ("https://u:pa#ss@h/r", "https://..."),
            ("https://h:x/r?token=a@b", "https://..."),
            ("u:pa)ss@h:r", "h:r"),
        ] {
            assert_eq!(bare_url(stored), shown, "{stored}");
        }
    }

    #[test]
    fn bare_url_hides_secrets_in_a_value_without_a_scheme() {
        let wrong: Vec<_> = [
            ("host:path?token=made-up", "host:path"),
            ("git@host:r?token=made-up", "git@host:r"),
            ("u:made-up?ss@h:r", "h:r"),
            ("//u:made-up@h/r", "//h/r"),
            ("//h/r?token=made-up", "//h/r"),
            ("u:pa://made-up@h", "..."),
            ("h/r?token=made-up&next=http://x", "..."),
        ]
        .into_iter()
        .filter(|(stored, shown)| bare_url(stored) != *shown)
        .map(|(stored, _)| (stored, bare_url(stored)))
        .collect();
        assert!(wrong.is_empty(), "{wrong:?}");
    }

    #[test]
    fn bare_url_keeps_a_clean_value_as_stored() {
        for stored in [
            "http://Example.com:80",
            "https://h/a@b",
            "file:///srv/repos/a",
            "git@host:team/repo",
            "//server/share/a@b",
            "../repos/a@b",
            r"C:\repos\a#1",
            r"D:\a@b",
            r"C:\repo@2",
            "D:/a@b",
        ] {
            assert_eq!(bare_url(stored), stored);
        }
    }

    #[test]
    fn drops_credentials() {
        assert_eq!(
            scrub("error sending request for url (https://bob:s3cret@host:9/r/info)"),
            "error sending request for url (https://host:9/r/info)"
        );
    }

    #[test]
    fn drops_presigned_query_and_fragment() {
        assert_eq!(
            scrub(
                "failed: https://b.s3.example.com/k/o?X-Amz-Signature=abc123&X-Amz-Credential=AKIA#frag now"
            ),
            "failed: https://b.s3.example.com/k/o now"
        );
        assert_eq!(scrub("(https://host:9?token=zzz)"), "(https://host:9)");
    }

    #[test]
    fn drops_control_characters_but_keeps_newlines() {
        assert_eq!(scrub("plain \u{1b}[31mred\nnext"), "plain [31mred\nnext");
        assert_eq!(scrub("no url here"), "no url here");
    }
}
