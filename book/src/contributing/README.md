# How to Contribute

This page explains how a change gets into Takewhale, from your first edit to a release. Read it before you open a pull request.

The full rules are in [CONTRIBUTING.md](https://github.com/winnyboy5/takewhale-core/blob/main/CONTRIBUTING.md) in the repository.

## From change to release

This picture shows the path every change takes.

```mermaid
flowchart LR
    A["Make a change<br/>on a branch"] --> B["Local checks<br/>(git hooks)"]
    B --> C["Open a<br/>pull request"]
    C --> D["CI tests<br/>+ CLA check"]
    D --> E["Review<br/>and merge"]
    E --> F["Version tag"]
    F --> G["Release build"]
```

## Before you start: the CLA

Takewhale is source available under BUSL-1.1 and is also sold under a commercial license. To offer both, the project needs your permission to use your code under both.

So every outside pull request needs you to accept the [Contributor License Agreement](https://github.com/winnyboy5/takewhale-core/blob/main/CLA.md). A bot asks you on the pull request. You reply with one comment.

You keep your copyright. Questions about licensing go to licensing@takewhale.com.

## Steps for a pull request

1. Fork the repository on GitHub and clone your fork.
2. Set up your computer. See [Development Setup](./development.md).
3. Create a branch for your change:

   ```bash
   git checkout -b feature/your-change
   ```

4. Make your change. Add or update tests for it.
5. Run the checks yourself:

   ```bash
   cargo fmt --all
   cargo clippy --workspace --exclude takewhale-desktop --all-targets --all-features -- -D warnings
   cargo test --workspace --exclude takewhale-desktop
   ```

6. Commit with a message in the required format. See [Commit messages](#commit-messages).
7. Push your branch and open a pull request against `main`.
8. Answer review comments by pushing more commits to the same branch.

## Commit messages

Commit messages follow [Conventional Commits](https://www.conventionalcommits.org/). A git hook checks the first line.

```text
type(scope): what changed
```

- **type** is one of: `feat`, `fix`, `docs`, `style`, `refactor`, `perf`, `test`, `build`, `ci`, `chore`, `revert`.
- **scope** is optional. It uses lower-case letters, numbers, `-` or `_`.
- The first line is 72 characters or fewer.

Examples:

```text
feat: add chunked upload support
fix(cli): resolve Windows path handling
docs: explain the install paths
```

## Every source file needs a license header

Each `.rs` file starts with these two lines:

```rust
// SPDX-License-Identifier: BUSL-1.1
// Copyright (C) 2025-2026 Aswin Krishnamoorthy
```

The git hook and CI both check this.

## What CI checks on a pull request

| Check | What it runs |
|-------|--------------|
| Test | Build and `cargo test` on Linux, macOS and Windows |
| Lint | `cargo fmt --check` and `cargo clippy` with warnings as errors |
| License Check | The BUSL-1.1 header in every `.rs` file |
| Security Audit | `cargo audit` |
| Dependency Policy | `cargo deny` |
| Integration Tests | Storage tests against MinIO, Azurite and a GCS emulator |
| MSRV Check | `cargo check` with Rust 1.97 |
| Unused Dependencies | `cargo machete` |
| Code Coverage | `cargo tarpaulin` |
| QA Suite | End-to-end safety and branching checks |
| Desktop | Builds the desktop app bundles |

CI runs on pull requests to `main` and `develop`.

## Code of Conduct

Everyone who takes part follows the [Code of Conduct](./code-of-conduct.md).

## More pages

- [Development Setup](./development.md): build, test and git hooks.
- [Making a Release](./releases.md): how maintainers publish a version.
