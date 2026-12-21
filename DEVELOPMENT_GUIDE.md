# Takewhale development guide

This page shows you how to build, run and test Takewhale from source.
Use it when you want to change the code. To install a release instead, see [SETUP.md](SETUP.md).

Version: **0.9.0-rc.1**.

## What you need

- **Rust 1.97.1.** `rust-toolchain.toml` pins it, so `rustup` picks it up for you. The minimum is 1.97.
- **A C toolchain.** On Debian or Ubuntu: `build-essential`, `pkg-config` and `libssl-dev`. On macOS: `xcode-select --install`.
- **Docker** (optional). You need it only to test against local cloud storage.
- **Node 22 or newer and pnpm** (optional). You need them only for the desktop app.

## Build

```bash
git clone https://github.com/winnyboy5/takewhale-core.git
cd takewhale-core
cargo build -p takewhale-cli -p takewhale-server
```

This builds `target/debug/takewhale` and `target/debug/takewhale-server`.

> **Note:** A plain `cargo build` also builds the desktop shell. On Linux that needs extra system libraries. See [Work on the desktop app](#work-on-the-desktop-app).

For optimized programs, add `--release`. The build takes longer, and the programs land in `target/release/`.

Check that it works:

```bash
./target/debug/takewhale --version
```

> **Tip:** On a machine with 8 GB of memory, build one crate at a time with `-p`.

## How the crates fit together

The picture shows the main crates. An arrow points from a crate to a crate it uses.

```mermaid
flowchart TD
    CLI["takewhale-cli"] --> PROTO["takewhale-protocol"]
    CLI --> MEDIA["takewhale-media"]
    SRV["takewhale-server"] --> PROTO
    PROTO --> VER["takewhale-versioning"]
    VER --> COMP["takewhale-compression"]
    VER --> STORE["takewhale-storage"]
    COMP --> SEC["takewhale-security"]
    CLI --> CFG["takewhale-config"]
    SRV --> CFG
    DESK["takewhale-desktop"] -.->|"runs the program"| CLI
```

- `takewhale-cli` and `takewhale-server` also use versioning, storage, compression and security directly.
- Both programs use `takewhale-observability` for logs. The server also uses `takewhale-metrics`.
- `takewhale-desktop` uses no other `takewhale-*` crate. It starts the `takewhale` program instead.
- `takewhale-test-utils` is for tests only.

What each crate does is in [ARCHITECTURE.md](ARCHITECTURE.md#the-crates).

## Where things are

| Path | What is there |
|------|---------------|
| `crates/` | The 13 Rust crates |
| `ui/` | The desktop app's window (Vue 3, Vite) |
| `book/` | The user guide (mdBook) |
| `dev-tests/qa-suite/` | The QA suite (PowerShell) |
| `scripts/` | Helper scripts: version bump, test services, test runner |
| `packaging/` | Homebrew, apt and Chocolatey recipes |
| `.husky/` | Git hooks |
| `.github/workflows/` | CI, release, desktop release, docs and CLA workflows |

## Run Takewhale on your machine

### Use it alone

```bash
mkdir /tmp/tw-play && cd /tmp/tw-play
/path/to/takewhale-core/target/debug/takewhale init
/path/to/takewhale-core/target/debug/takewhale config set author.name "Dev"
/path/to/takewhale-core/target/debug/takewhale config set author.email dev@example.com
echo "hello" > a.txt
/path/to/takewhale-core/target/debug/takewhale add a.txt
/path/to/takewhale-core/target/debug/takewhale commit -m "First version"
/path/to/takewhale-core/target/debug/takewhale log
```

### Run a local server

1. Make a folder and a repository for the server:

   ```bash
   mkdir -p /tmp/tw-dev && cd /tmp/tw-dev
   /path/to/takewhale-core/target/debug/takewhale init ./repos/demo
   ```

2. Start the server. It listens on `127.0.0.1:3000` with sign-in off:

   ```bash
   /path/to/takewhale-core/target/debug/takewhale-server --data-dir ./repos
   ```

3. In another terminal, push to it from your play repository:

   ```bash
   cd /tmp/tw-play
   /path/to/takewhale-core/target/debug/takewhale remote add origin http://127.0.0.1:3000/demo
   /path/to/takewhale-core/target/debug/takewhale push origin main
   ```

4. Clone it somewhere else to check:

   ```bash
   /path/to/takewhale-core/target/debug/takewhale clone http://127.0.0.1:3000/demo /tmp/tw-clone
   ```

To set up sign-in and cloud storage, follow [SETUP.md](SETUP.md).

> **Note:** `dev-tests/dev-server/` is ignored by Git. A fresh clone does not have it. Make your own folder as above.

### Turn on debug logs

```bash
TAKEWHALE_LOG=debug ./target/debug/takewhale push
```

Use `--log-format json` for logs a program can read.

## Test

Run every Rust test:

```bash
cargo test --workspace
```

This is what the pre-push hook runs. It can use a lot of memory. To use less, limit the test threads:

```bash
RUST_TEST_THREADS=2 cargo test --workspace
```

Run one crate's tests:

```bash
cargo test -p takewhale-versioning
```

Run the same checks CI runs:

```bash
cargo fmt --all -- --check
cargo clippy --workspace --exclude takewhale-desktop --all-targets --all-features -- -D warnings
cargo test --workspace --exclude takewhale-desktop --all-features
```

### Test against local cloud storage

`docker-compose.yml` starts local copies of cloud storage:

| Service | What it acts as | Port |
|---------|-----------------|------|
| `minio` | S3 (it runs Silo, a MinIO fork) | `9000`, console `9001` |
| `azurite` | Azure Blob Storage | `10000` |
| `gcs-emulator` | Google Cloud Storage | `4443` |

Each service has a small `-init` helper that creates the test buckets.

Start and stop them with the scripts:

```bash
./scripts/start-test-services.sh
./scripts/stop-test-services.sh
```

These scripts call the `docker-compose` command. With only the newer `docker compose` plugin, run `docker compose up -d` and `docker compose down` instead.

To start only MinIO, use `docker compose -f docker-compose.minio.yml up -d`.
The user and password are both `minioadmin`.

The tests that need these services are marked `#[ignore]`. Run them on purpose:

```bash
cargo test -p takewhale-storage --tests -- --ignored minio::tests
```

### The QA suite

The QA suite checks whole workflows from the outside. It is written in PowerShell.

```powershell
./dev-tests/qa-suite/scripts/run_all.ps1
./dev-tests/qa-suite/scripts/run_all.ps1 -Phases 12,05
```

- With no `-Phases`, it runs the standard phases and ends with the report (phase `09`).
- A phase name matches by its start, so `07` runs every `07_*.ps1` script.
- CI runs phases `12` (safety) and `05` (branching) on Windows.

### Benchmarks

Benchmarks live in `crates/*/benches/`. Run one crate's benchmarks with:

```bash
cargo bench -p takewhale-compression
```

Published numbers are in [BENCHMARKS.md](BENCHMARKS.md).

## Git hooks

Takewhale uses `husky-rs`. `cargo build` installs the hooks from `.husky/` for you.

| Hook | What it checks |
|------|----------------|
| `pre-commit` | `cargo fmt --check`, `cargo clippy -D warnings`, license header, files over 5 MB, conflict markers, secrets |
| `commit-msg` | Conventional Commits format, subject line of 72 characters or less |
| `pre-push` | `cargo test --workspace` |

- To skip hook install, build with `NO_HUSKY_HOOKS=1 cargo build`.
- To skip the hooks once, use `git commit --no-verify`. Use this only for work in progress.

If Git says `cannot exec '.husky/pre-commit'`, the file has Windows line endings or no run permission:

```bash
sed -i 's/\r//' .husky/pre-commit .husky/commit-msg .husky/pre-push
chmod +x .husky/pre-commit .husky/commit-msg .husky/pre-push
```

## Work on the desktop app

The desktop app is `crates/takewhale-desktop` (Tauri 2) plus `ui/` (Vue 3, Vite, Pinia, Reka UI).
How it works is in [ARCHITECTURE.md](ARCHITECTURE.md#the-desktop-app).

### Get ready

1. Install the UI packages:

   ```bash
   pnpm --dir ui install
   ```

2. On Linux, install the system libraries Tauri needs:

   ```bash
   sudo apt-get install -y libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf
   ```

   On Windows you need the WebView2 runtime. Windows 11 has it already.

3. Build the CLI. The app looks for `takewhale` next to its own program, or at `TAKEWHALE_DESKTOP_CLI`:

   ```bash
   cargo build -p takewhale-cli
   ```

### Run it

Run the window alone in a browser, at `http://localhost:5173`:

```bash
pnpm --dir ui dev
```

Run the full app. Tauri starts the UI dev server for you:

```bash
cd crates/takewhale-desktop
../../ui/node_modules/.bin/tauri dev
```

The debug app is built into `target/debug/`, next to the debug CLI, so it finds the CLI there.

### Build an installer on your machine

The installer carries `takewhale` and `takewhale-server` inside it.
Tauri wants them in `crates/takewhale-desktop/binaries/`, named with your target triple.

```bash
cargo build --release -p takewhale-cli -p takewhale-server
TRIPLE=$(rustc -vV | sed -n 's/^host: //p')
mkdir -p crates/takewhale-desktop/binaries
cp target/release/takewhale "crates/takewhale-desktop/binaries/takewhale-$TRIPLE"
cp target/release/takewhale-server "crates/takewhale-desktop/binaries/takewhale-server-$TRIPLE"
cd crates/takewhale-desktop
../../ui/node_modules/.bin/tauri build --bundles deb --config tauri.bundle.conf.json
```

- On Windows, add `.exe` to each name and use `--bundles nsis` or `--bundles msi`.
- On macOS, use `--bundles dmg`.
- `binaries/` is ignored by Git.

### Test it

| Command | What it tests |
|---------|---------------|
| `cargo test -p takewhale-desktop` | The Rust shell: engine, argument checks, cancel |
| `pnpm --dir ui test` | Vue unit tests (Vitest) |
| `pnpm --dir ui typecheck` | TypeScript types (`vue-tsc`) |
| `pnpm --dir ui e2e` | Playwright with a mocked backend |
| `pnpm --dir ui e2e:real` | Playwright against the real app |

### Keep the TypeScript types up to date

The `--machine` answers have TypeScript types in `ui/src/api/generated/`.
After you change a report struct in the CLI, write the types again and commit them with your change:

```bash
cargo test -p takewhale-cli --bins export_bindings
```

CI fails if these files are out of date.

## Fix common problems

| Problem | What to do |
|---------|------------|
| `takewhale: No such file or directory` | Run `cargo build` first |
| Rust says the version is too old | Run `rustup update`. You need 1.97 or newer. |
| Tests use too much memory | Use `RUST_TEST_THREADS=2` |
| The server will not start on `0.0.0.0` | Turn sign-in on, or see the warning in [SETUP.md](SETUP.md#2-try-the-server-with-no-config) |
| A push gets `404` | Create the repository on the server first |
| A push gets `503` | The server is busy. The client tries again by itself. |

## Read more

- [CONTRIBUTING.md](CONTRIBUTING.md): how to send a change.
- [ARCHITECTURE.md](ARCHITECTURE.md): how Takewhale works inside.
- [env-knobs.md](env-knobs.md): environment variables for tuning.
- [RELEASING.md](RELEASING.md): how a release is made.
