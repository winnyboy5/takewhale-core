# Takewhale

> Version control for media and large files.

[![CI](https://github.com/winnyboy5/takewhale-core/workflows/CI/badge.svg)](https://github.com/winnyboy5/takewhale-core/actions)
[![License: BUSL-1.1](https://img.shields.io/badge/License-BUSL--1.1-blue.svg)](LICENSE)
[![Rust Version](https://img.shields.io/badge/rust-1.97+-orange.svg)](https://www.rust-lang.org)

Takewhale saves versions of big files: video, images, audio, 3D models, design
files and machine-learning data. It is its own system. It is not built on Git
and it does not speak the Git protocol.

## Who it is for

- **Studios and artists** who work with large media files and need history,
  branches and file locks.
- **Game, VFX and design teams** who share assets through a server they run
  themselves.
- **ML teams** who keep versions of model weights and datasets.

## Version

**0.9.1-rc.1** is a release candidate in preparation. The GA and QA-LIVE test
runs for 0.9.1-rc.1 are still pending. See the [CHANGELOG](CHANGELOG.md) for
what changed.

The previous release is **0.9.0-rc.1** (December 27, 2026). Before it,
**0.8.0-rc.1** (December 1, 2026) passed two SCALE QA campaigns (330 gates each: 329 pass, 0 failures, 1 skip) and the live desktop
campaign `qalive-080rc1-2` (85 cases, all pass).

> **Warning:** Takewhale is under active development. Large breaking changes
> may happen before version 1.0.

## Quick start

You need no server to start. Run these five lines in a folder that holds your
files:

```bash
takewhale init
takewhale config set author.name "Your Name"
takewhale config set author.email you@example.com
takewhale add --all
takewhale commit -m "First version"
```

Run `takewhale log` to see the version you saved.

## How it fits together

The picture shows the three programs and where your files go.

```mermaid
flowchart LR
    APP["Desktop app"] --> CLI["takewhale (CLI)"]
    CLI -->|"push, pull, clone"| SRV["takewhale-server"]
    SRV --> DISK["Local folder"]
    SRV --> CLOUD["Cloud bucket"]
    CLI -.->|"direct upload, when allowed"| CLOUD
```

- **`takewhale`** is the command-line program. It works on your computer.
- **`takewhale-server`** shares repositories with your team. It is optional.
- **The desktop app** runs the same `takewhale` program for every action.
- **Storage** can be a local folder, AWS S3, MinIO and other S3-compatible
  services, Azure Blob Storage or Google Cloud Storage. Backblaze B2 and
  DigitalOcean Spaces are untested.

## What it does

- **Splits big files into chunks.** A chunk that did not change is stored once.
- **Compresses by file type.** Files that are already compressed, like JPEG or
  MP4, are stored as they are.
- **Stores only the chunks that changed.** A small edit costs about one chunk,
  around 1 MB in our tests. Storing older versions as smaller differences is
  not working yet ([#254](https://github.com/winnyboy5/takewhale-core/issues/254)).
- **Branches, merges, tags, stash, rebase, cherry-pick and bisect**, all
  offline.
- **Partial clone.** `takewhale clone --partial` leaves large files on the
  server until you need them.
- **File locks** on the server, so two people do not edit the same file.
- **At-rest encryption**, turned on per repository with `takewhale key init`.
- **Sign-in** with passwords, tokens and API keys, plus per-repository access.

Measured storage savings and speeds are in [BENCHMARKS.md](BENCHMARKS.md).
How each file type is handled is in [SUPPORTED_FORMATS.md](SUPPORTED_FORMATS.md).

## Install

### Pre-built programs

Download an archive for your system from
[GitHub Releases](https://github.com/winnyboy5/takewhale-core/releases).
Each archive holds `takewhale` and `takewhale-server`, plus a `.sha256` file.

| System | Archive |
|--------|---------|
| Linux x86_64 | `takewhale-0.9.1-rc.1-x86_64-linux.tar.gz` |
| Linux ARM64 | `takewhale-0.9.1-rc.1-aarch64-linux.tar.gz` |
| macOS Intel | `takewhale-0.9.1-rc.1-x86_64-macos.tar.gz` |
| macOS Apple Silicon | `takewhale-0.9.1-rc.1-aarch64-macos.tar.gz` |
| Windows x86_64 | `takewhale-0.9.1-rc.1-x86_64-windows.zip` |

On Linux x86_64:

```bash
curl -fsSL https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.1-rc.1/takewhale-0.9.1-rc.1-x86_64-linux.tar.gz \
  | sudo tar xz -C /usr/local/bin
```

On Linux or macOS, the install script installs the `takewhale` program only:

```bash
curl -fsSL https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.sh | VERSION=0.9.1-rc.1 sh
```

Keep `VERSION=0.9.1-rc.1` in the command. Without it, the script looks up the
newest release, which can be a desktop app release.

There is no Windows ARM64 archive. On Windows, see the
[install guide](book/src/installation/README.md) for the PowerShell script.

### Docker

```bash
docker pull ghcr.io/winnyboy5/takewhale-core:0.9.1-rc.1
docker run --rm ghcr.io/winnyboy5/takewhale-core:0.9.1-rc.1 --version
```

The image runs `takewhale` by default. [SETUP.md](SETUP.md) shows how to run
the server in Docker.

### From source

You need Rust 1.97 or newer.

```bash
git clone https://github.com/winnyboy5/takewhale-core.git
cd takewhale-core
cargo build --release --locked --bin takewhale --bin takewhale-server
```

The programs are in `target/release/`. Naming the two programs skips the
desktop app, which needs extra system libraries.

### Desktop app (preview)

The desktop app has five areas:

- **Files:** see every file, tick **Include** on your changes, write a message
  and press **Save version**.
- **History:** versions, compare and tags.
- **Branches:** branches, merge, sync and stash.
- **Team:** file locks, remote files and a **Server** page that runs a server on
  your computer.
- **Settings:** your name, storage, maintenance, security and advanced tools.

Release candidates are not code-signed. Windows, macOS and Linux warn on first
run. The [desktop app guide](book/src/guides/desktop-app.md) shows how to
install it.

## Share with your team

A server holds the shared copy of each repository. The quickest path is a
server on your own computer, without sign-in. Make the server's config, make
an empty repository in its folder, then start it:

```bash
takewhale-server init --non-interactive --data-dir ./repos
takewhale init --bare repos/my-project
takewhale-server --config takewhale-server.toml
```

Then, inside your own repository:

```bash
takewhale remote add origin http://127.0.0.1:3000/my-project
takewhale push -u origin main
```

> **Tip:** Without sign-in, the server only listens on your own computer. For a
> team, turn sign-in on with `takewhale-server init --enable-auth`.
> [SETUP.md](SETUP.md) walks you through it.

## Learn more

| Read this | When you want to |
|-----------|------------------|
| [The Takewhale book](book/src/introduction.md) | Learn step by step |
| [Quick start guide](book/src/quickstart.md) | Try a full workflow |
| [CLI_REFERENCE.md](CLI_REFERENCE.md) | Look up a command |
| [SETUP.md](SETUP.md) | Install and run a server |
| [CONFIGURATION.md](CONFIGURATION.md) | Change a setting |
| [env-knobs.md](env-knobs.md) | Tune with environment variables |
| [ARCHITECTURE.md](ARCHITECTURE.md) | See how it works inside |
| [USE_CASES.md](USE_CASES.md) | See example team workflows |
| [DEVELOPMENT_GUIDE.md](DEVELOPMENT_GUIDE.md) | Build and test Takewhale |
| [CONTRIBUTING.md](CONTRIBUTING.md) | Send a change |

## License

Takewhale is source available under the [Business Source License 1.1](LICENSE).
It is not open source. Each version changes to the AGPL v3 (or later) four
years after it is published. [LICENSE-COMMERCIAL.md](LICENSE-COMMERCIAL.md)
explains when you need a commercial license.

## Contact

- Issues: https://github.com/winnyboy5/takewhale-core/issues
- Email: hello@takewhale.com
