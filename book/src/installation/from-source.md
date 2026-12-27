# Build from Source

This page shows how to build `takewhale` and `takewhale-server` from the source code. Do this when there is no ready-made build for your system, or when you want to work on Takewhale itself.

## What you need

| Tool | Version | Why |
|------|---------|-----|
| Rust | 1.97.1 (pinned) | Builds the code |
| Git | any recent | Gets the code |
| A C compiler and linker | see below | Some libraries include C code |

The repository pins Rust 1.97.1 in `rust-toolchain.toml`. If you use [rustup](https://rustup.rs), it downloads that version by itself the first time you build. The oldest Rust that works is 1.97.

Install rustup:

```bash
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
```

Then add the C tools for your system:

| System | Command |
|--------|---------|
| Debian or Ubuntu | `sudo apt install build-essential` |
| Fedora or RHEL | `sudo dnf install gcc` |
| macOS | `xcode-select --install` |
| Windows | Visual Studio Build Tools with "Desktop development with C++" |

## Build the two programs

```bash
git clone https://github.com/winnyboy5/takewhale-core.git
cd takewhale-core
cargo build --release --locked --bin takewhale --bin takewhale-server
```

The programs land in `target/release/`:

- `takewhale` and `takewhale-server` on Linux and macOS
- `takewhale.exe` and `takewhale-server.exe` on Windows

> **Note:** Plain `cargo build` at the top of the repository also builds the desktop app. The desktop app needs extra system libraries and a web front end. Name the two programs, as above, to skip it. See [Development Setup](../contributing/development.md) to build the desktop app.

## Install them

**Linux and macOS.** Install into `~/.cargo/bin`, which rustup already put on your PATH:

```bash
cargo install --path crates/takewhale-cli --locked
cargo install --path crates/takewhale-server --locked
```

Or copy the built programs:

```bash
sudo install -m 755 target/release/takewhale target/release/takewhale-server /usr/local/bin/
```

**Windows.** Copy the programs to a folder and add it to your user PATH:

```powershell
$dest = "$env:LOCALAPPDATA\Takewhale\bin"
New-Item -ItemType Directory -Force -Path $dest | Out-Null
Copy-Item target\release\takewhale.exe $dest
Copy-Item target\release\takewhale-server.exe $dest
$userPath = [Environment]::GetEnvironmentVariable("Path", "User")
[Environment]::SetEnvironmentVariable("Path", "$userPath;$dest", "User")
```

Open a new terminal afterwards.

## Check the build

```bash
takewhale --version
takewhale-server --version
```

Both print `0.9.0-rc.1` for this release.

## Build for another system

| Target | How |
|--------|-----|
| Linux ARM64, from Linux x64 | Install [cross](https://github.com/cross-rs/cross), then `cross build --release --target aarch64-unknown-linux-gnu --bin takewhale --bin takewhale-server` |
| macOS Apple Silicon, from an Intel Mac | `rustup target add aarch64-apple-darwin`, then `cargo build --release --target aarch64-apple-darwin --bin takewhale --bin takewhale-server` |
| macOS Intel, from Apple Silicon | `rustup target add x86_64-apple-darwin`, then `cargo build --release --target x86_64-apple-darwin --bin takewhale --bin takewhale-server` |
| Windows ARM64 | Build on a Windows ARM64 computer. See [Windows ARM64](./windows-arm64.md). |

`cross` cannot build for Windows. Build Windows programs on Windows.

With `--target`, the programs land in `target/<target>/release/`.

## Building inside WSL2

Keep the code on the Linux side, for example in `~/projects/takewhale-core`. On a Windows drive such as `/mnt/c`, Cargo can miss file changes.

A build inside WSL2 makes Linux programs. To make `takewhale.exe`, build from a Windows terminal.

## Next steps

- [Quickstart](../quickstart.md): your first session.
- [Development Setup](../contributing/development.md): run the tests and work on the code.
