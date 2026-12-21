# Contribute to Takewhale

This page shows you how to send a change to Takewhale, from your first build to a merged pull request.
Read the licensing part first. Every outside pull request needs it.

## Licensing and the CLA

Takewhale is [source available under BUSL-1.1](LICENSE). It is also offered under a [commercial licence](LICENSE-COMMERCIAL.md).

Offering the same code under two sets of terms works only while one party holds the rights to all of it.
So **every outside pull request needs agreement to the [Contributor License Agreement](CLA.md)** before it can be merged.

- A bot asks you on the pull request. To agree, post this comment: `I have read the CLA and I hereby sign it.`
- You keep your copyright. You may reuse your own contribution anywhere.
- The CLA lets the project ship your contribution under both licences.

Every `.rs` file must start with these two lines:

```rust
// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy
```

CI checks this on every tracked `.rs` file. The pre-commit hook checks the files you stage.

Questions about licensing: **licensing@takewhale.com**. See also [NOTICE-PROVENANCE.md](NOTICE-PROVENANCE.md).

## Code of conduct

Please read and follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## From change to merge

This picture shows the path of one change.

```mermaid
flowchart LR
    A["Branch"] --> B["Change code"]
    B --> C["Test locally"]
    C --> D["Commit"]
    D --> E["Open PR"]
    E --> F["CI and review"]
    F --> G["Merge"]
```

## 1. Get the code

1. Fork the repository on GitHub.
2. Clone your fork and add the main repository as `upstream`:

   ```bash
   git clone https://github.com/YOUR_USERNAME/takewhale-core.git
   cd takewhale-core
   git remote add upstream https://github.com/winnyboy5/takewhale-core.git
   ```

3. Build the two programs:

   ```bash
   cargo build -p takewhale-cli -p takewhale-server
   ```

What you need installed, and how to run things, is in [DEVELOPMENT_GUIDE.md](DEVELOPMENT_GUIDE.md).

## 2. Make a branch

```bash
git fetch upstream
git checkout -b fix/short-name upstream/main
```

## 3. Change the code

- Write a test that fails first, then make it pass.
- Keep each change small and about one thing.
- Format with `cargo fmt`. Fix every `cargo clippy` warning.
- Use `Result` for errors, not `panic!`. Explain any `unsafe` block.
- Write `///` doc comments for public items.
- Update the docs when behaviour, commands or flags change.
- Add a line to `CHANGELOG.md` under `[Unreleased]` when users will notice the change.

Where the code lives is in [ARCHITECTURE.md](ARCHITECTURE.md).

## 4. Test before you commit

Run the same checks as CI:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --exclude takewhale-desktop --all-targets --all-features -- -D warnings
cargo test --workspace --exclude takewhale-desktop --all-features
```

If you changed the desktop app, also run:

```bash
pnpm --dir ui typecheck
pnpm --dir ui test
cargo test -p takewhale-desktop
```

> **Tip:** If tests use too much memory, run them with `RUST_TEST_THREADS=2`.

## 5. Commit

Commit messages use the [Conventional Commits](https://www.conventionalcommits.org/) format.
The `commit-msg` hook checks it.

```text
type(scope): what changed
```

- `scope` is optional. It uses lower-case letters, digits, `-` and `_`.
- The first line must be 72 characters or less.

| Type | Use it for |
|------|------------|
| `feat` | A new feature |
| `fix` | A bug fix |
| `docs` | Docs only |
| `style` | Formatting only |
| `refactor` | Code changes that keep behaviour the same |
| `perf` | Speed or memory improvements |
| `test` | Tests only |
| `build` | Build system or dependencies |
| `ci` | CI workflows |
| `chore` | Other upkeep |
| `revert` | Undo an earlier commit |

Examples:

```bash
git commit -m "fix(cli): keep Windows paths in lock list"
git commit -m "docs: explain partial clone"
```

The Git hooks run on their own. They are listed in [DEVELOPMENT_GUIDE.md](DEVELOPMENT_GUIDE.md#git-hooks).

## 6. Open a pull request

1. Push your branch to your fork:

   ```bash
   git push origin fix/short-name
   ```

2. Open a pull request against `main`. The template asks for:
   - **What this changes**, and why.
   - **How it was verified.** Say what you ran and what it proved. "Tests pass" is not enough.
   - The checklist: CLA, license header, format, clippy, tests, docs, changelog.
3. Agree to the CLA when the bot asks.
4. Answer review comments. Push fixes to the same branch.

## What CI checks

CI runs on pushes and pull requests to `main` and `develop`.

| Job | What it does |
|-----|--------------|
| Test | Builds and tests on Linux, macOS and Windows |
| Lint | `cargo fmt` and `cargo clippy -D warnings` |
| License Check | The header on every `.rs` file |
| Security Audit | `cargo audit` on dependencies |
| Dependency Policy | `cargo deny` checks licenses, bans and sources |
| Integration Tests | Tests against local MinIO and Azurite |
| MSRV Check | Builds with Rust 1.97 |
| Unused Dependencies | `cargo machete` |
| Code Coverage | `cargo tarpaulin`, which does not block a merge |
| QA Suite | QA phases `12` (safety) and `05` (branching) on Windows |
| Desktop | UI types, unit tests, Playwright tests and bundle builds on three systems |

## Work on the docs

The user guide is an mdBook in `book/`. It uses `mdbook-mermaid` for diagrams.

```bash
mdbook serve book
```

Then open `http://localhost:3000`.
Follow the style rules already used on the root pages: short sentences, numbered steps and small diagrams.

To read the Rust API docs:

```bash
cargo doc --workspace --no-deps --open
```

## Get help

- Report bugs and ask questions in [Issues](https://github.com/winnyboy5/takewhale-core/issues).
- Maintainers make releases. How is in [RELEASING.md](RELEASING.md).

Thank you for helping.
