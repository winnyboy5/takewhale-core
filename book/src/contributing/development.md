# Development Setup

This page shows how to set up your computer to work on Takewhale. You build the code, run the tests and learn what the git hooks check.

For a deeper guide, see [DEVELOPMENT_GUIDE.md](https://github.com/winnyboy5/takewhale-core/blob/main/DEVELOPMENT_GUIDE.md) in the repository.

## What you need

| Tool | Version | Needed for |
|------|---------|------------|
| Rust | 1.97.1, pinned in `rust-toolchain.toml` | Everything |
| Git | any recent | Getting the code |
| C compiler and linker | see [Build from Source](../installation/from-source.md#what-you-need) | Everything |
| Docker | any recent | Storage integration tests only |
| Node.js and pnpm | Node 22 or newer, pnpm 10 | The desktop app only |

`rust-toolchain.toml` also installs `rustfmt` and `clippy`. rustup reads the file by itself, so you do not pick the Rust version by hand.

## Get the code and build

```bash
git clone https://github.com/winnyboy5/takewhale-core.git
cd takewhale-core
cargo build --workspace --exclude takewhale-desktop
```

This builds `target/debug/takewhale` and `target/debug/takewhale-server`. Leave out `--exclude takewhale-desktop` only when you have the desktop app's extra tools set up. See [Work on the desktop app](#work-on-the-desktop-app).

The first build also installs the git hooks. See [Git hooks](#git-hooks).

## Where the code lives

| Folder | What it holds |
|--------|---------------|
| `crates/takewhale-cli` | The `takewhale` command |
| `crates/takewhale-server` | The `takewhale-server` program |
| `crates/takewhale-versioning` | Objects, commits, branches, chunks and packs |
| `crates/takewhale-storage` | Disk and cloud storage backends |
| `crates/takewhale-protocol` | Push, pull and clone over HTTP |
| `crates/takewhale-compression` | Compression by file type |
| `crates/takewhale-media` | Reading PSD, video, audio and 3D files |
| `crates/takewhale-config` | The settings files |
| `crates/takewhale-security` | Encryption and key handling |
| `crates/takewhale-observability` | Logging and tracing |
| `crates/takewhale-metrics` | Prometheus metrics |
| `crates/takewhale-test-utils` | Shared test helpers |
| `crates/takewhale-desktop` | The desktop app shell (Tauri) |
| `ui/` | The desktop app's screens (Vue) |
| `book/` | This book |
| `dev-tests/` | Test harnesses, including the QA suite |

## Run the tests

```bash
cargo test --workspace --exclude takewhale-desktop
```

Useful variations:

| Command | What it does |
|---------|--------------|
| `cargo test -p takewhale-config` | Tests one crate |
| `cargo test --workspace --exclude takewhale-desktop -- --nocapture` | Shows test output |
| `RUST_TEST_THREADS=2 cargo test --workspace --exclude takewhale-desktop` | Uses less memory |

> **Tip:** Tests run one thread per CPU by default. On a computer with 8 GB of memory or less, set `RUST_TEST_THREADS=2`. Also set `CARGO_BUILD_JOBS=1` if the build itself runs out of memory.

### Storage integration tests

These tests are marked `#[ignore]` and need storage emulators in Docker. CI runs them like this:

1. Start the emulators:

   ```bash
   docker compose -f docker-compose.test.yml up -d
   ```

2. Run the tests:

   ```bash
   export AWS_ACCESS_KEY_ID=minioadmin AWS_SECRET_ACCESS_KEY=minioadmin
   export AWS_ENDPOINT_URL=http://localhost:9000 AWS_REGION=us-east-1
   export GCS_EMULATOR_HOST=http://localhost:4443
   cargo test -p takewhale-storage --tests -- --ignored minio::tests
   cargo test -p takewhale-server --tests -- --ignored
   ```

3. Stop the emulators:

   ```bash
   docker compose -f docker-compose.test.yml down -v
   ```

CI also runs one Azure test against the Azurite emulator. It sets `AZURE_STORAGE_CONNECTION_STRING` to Azurite's public development key. See the `integration-tests` job in `.github/workflows/ci.yml`.

### Check the oldest supported Rust

CI checks that the code still builds with Rust 1.97:

```bash
cargo +1.97 check --workspace --exclude takewhale-desktop --all-features
```

## Git hooks

The hooks are installed by `husky-rs` when you build. They live in `.husky/`.

| Hook | When it runs | What it checks |
|------|--------------|----------------|
| `pre-commit` | Before each commit | `cargo fmt --check`, `cargo clippy` with warnings as errors, license headers, no file over 5 MB, no conflict markers, no likely secrets |
| `commit-msg` | After you write the message | [Conventional Commits](./README.md#commit-messages) format, first line 72 characters or fewer |
| `pre-push` | Before each push | `cargo test --workspace` |

- To skip the hooks for one work-in-progress commit, use `git commit --no-verify`.
- To build without installing the hooks, set `NO_HUSKY_HOOKS=1`.

> **Note:** The `pre-commit` clippy run and the `pre-push` tests cover the whole workspace, including the desktop app. Set up the desktop tools, or expect those hooks to fail on the desktop crate.

### If the hooks do not run

`git commit` may fail with `cannot exec '.husky/pre-commit'`. There are two usual causes:

- **Windows line endings.** The hook files got CRLF endings.
- **Lost execute bit.** The file system dropped the `+x` permission.

This fixes both:

```bash
sed -i 's/\r//' .husky/pre-commit .husky/pre-push .husky/commit-msg
chmod +x .husky/pre-commit .husky/pre-push .husky/commit-msg
git update-index --chmod=+x .husky/pre-commit .husky/pre-push .husky/commit-msg
```

`.gitattributes` keeps LF endings for `.husky/*` from then on.

## Code quality checks

Run these before you open a pull request. They match CI.

| Check | Command |
|-------|---------|
| Format | `cargo fmt --all` |
| Lint | `cargo clippy --workspace --exclude takewhale-desktop --all-targets --all-features -- -D warnings` |
| Security advisories | `cargo audit` |
| Dependency policy | `cargo deny check` |
| Unused dependencies | `cargo machete --with-metadata` |
| Docs build | `RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps` |

`cargo audit`, `cargo deny` and `cargo machete` are separate tools. Install them with `cargo install` if you want to run them yourself.

To check license headers the same way CI does:

```bash
git ls-files '*.rs' | while IFS= read -r f; do
  grep -q "SPDX-License-Identifier: BUSL-1.1" "$f" || echo "MISSING: $f"
done
```

## Work on the desktop app

The desktop app is a Tauri app. Its screens live in `ui/`.

1. On Linux, install the system libraries CI uses:

   ```bash
   sudo apt-get install -y libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf
   ```

2. Install the screen code's packages:

   ```bash
   pnpm --dir ui install --frozen-lockfile
   ```

3. Run the screen checks and tests:

   ```bash
   pnpm --dir ui typecheck
   pnpm --dir ui test
   ```

4. Build the screens, then check and test the desktop crate:

   ```bash
   pnpm --dir ui build
   cargo clippy -p takewhale-desktop --all-targets -- -D warnings
   cargo test -p takewhale-desktop
   ```

See the [Desktop App](../guides/desktop-app.md) guide for what the app does.

## Where to make common changes

**A new command.**

1. Add a file in `crates/takewhale-cli/src/commands/`.
2. Register it in `crates/takewhale-cli/src/commands/mod.rs`.
3. Add it to the `Commands` list in `crates/takewhale-cli/src/main.rs` and wire up the match arm.
4. Add a page under `book/src/cli/` and link it in `book/src/SUMMARY.md`.

**A new storage backend.**

1. Implement the `StorageBackend` trait in `crates/takewhale-storage`.
2. Add the backend to the `StorageConfig` list in `crates/takewhale-config/src/schema.rs`.
3. Add integration tests marked `#[ignore]`, with an emulator if one exists.
4. Document it under `book/src/architecture/`.

A few helpers to reuse:

- Find the repository root with `takewhale_cli::repo::find_repo_root()`. It respects `-C` and `TAKEWHALE_REPO`.
- Load settings with `takewhale_config::schema::Config::load(&repo_root).await`.
- Use `dunce::canonicalize` instead of `std::fs::canonicalize`. It avoids the `\\?\` prefix on Windows.
- Show progress with `ProgressTracker` from `crates/takewhale-cli/src/progress.rs`.

## Build this book

The book uses mdBook with the mdbook-mermaid plugin for diagrams.

```bash
cargo install mdbook mdbook-mermaid
cd book
mdbook serve
```

Then open `http://localhost:3000`. Changes to `book/` on `main` are published by the `docs.yml` workflow.

## Working in WSL2

Keep the code on the Linux side, for example `~/projects/takewhale-core`. On a Windows drive such as `/mnt/c`, Cargo can miss file changes. A WSL2 build makes Linux programs. Build `takewhale.exe` from a Windows terminal.

## Get help

- [GitHub Issues](https://github.com/winnyboy5/takewhale-core/issues)
- [Architecture Overview](../architecture/README.md)
