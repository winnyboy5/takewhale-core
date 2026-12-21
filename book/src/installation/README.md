# Install Takewhale

This page helps you pick the right way to install Takewhale. Most people use the install script or the desktop app.

Takewhale comes as two programs:

- `takewhale` is the command-line tool you use every day.
- `takewhale-server` is the server your team pushes to and pulls from.

## Pick your install path

Follow the questions to find the best way for you.

```mermaid
flowchart TD
    A{"Want a window<br/>instead of a terminal?"} -->|yes| B["Desktop app"]
    A -->|no| C{"Which system?"}
    C -->|"Linux or macOS"| D["Install script<br/>or Homebrew"]
    C -->|"Windows x64"| E["PowerShell script"]
    C -->|"Windows ARM64"| F["x64 build or<br/>build from source"]
    C -->|"Server in a container"| G["Docker image"]
    D --> H["takewhale --version"]
    E --> H
    F --> H
```

| Way | Gives you | Best for |
|-----|-----------|----------|
| [Install script](#install-script-linux-and-macos) | `takewhale` only | Quick setup on Linux and macOS |
| [Homebrew](#homebrew-linux-and-macos) | `takewhale` and `takewhale-server` | People who already use Homebrew |
| [PowerShell script](#powershell-script-windows) | `takewhale` and `takewhale-server` | Windows |
| [Download an archive](#download-an-archive) | `takewhale` and `takewhale-server` | Offline or locked-down computers |
| [Desktop app](#desktop-app) | The app, plus both programs inside it | People who prefer a window |
| [Docker](#docker) | Both programs in a container | Running a server |
| [Build from source](./from-source.md) | Both programs | Contributors and unsupported systems |

## Install script (Linux and macOS)

```bash
curl -fsSL https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.sh | VERSION=0.9.0-rc.1 sh
```

The script finds your system and chip, downloads the matching archive, and puts `takewhale` in `/usr/local/bin`. It asks for `sudo` when it needs to.

- Set `INSTALL_DIR` to install somewhere else, for example `INSTALL_DIR=$HOME/.local/bin`.
- The script installs `takewhale` only. For `takewhale-server`, use Homebrew or [download an archive](#download-an-archive).

> **Tip:** Keep `VERSION=0.9.0-rc.1` in the command. Without it, the script looks up the newest release by itself. That lookup can pick a desktop app release and fail.

## Homebrew (Linux and macOS)

```bash
brew install winnyboy5/tap/takewhale
```

This installs both `takewhale` and `takewhale-server`. The release process updates this tap. If `brew` cannot find the formula, use the install script instead.

## PowerShell script (Windows)

Open PowerShell and run:

```powershell
iwr -UseBasicParsing https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.ps1 | iex
```

The script puts `takewhale.exe` and `takewhale-server.exe` in `%LOCALAPPDATA%\Takewhale\bin` and adds that folder to your user PATH. Open a new terminal afterwards.

On Windows on ARM, the script installs the x64 build. It runs through Windows' built-in x64 emulation.

To pick the version, use the `-Version` form shown on the [Windows x64](./windows-x64.md#quick-install) page. Without it, the script looks up the newest release, which can be a desktop app release.

## Download an archive

Every release on the [GitHub Releases page](https://github.com/winnyboy5/takewhale-core/releases) has one archive per system. Each archive holds `takewhale` and `takewhale-server`. Each has a matching `.sha256` checksum file.

| System | Archive for 0.9.0-rc.1 |
|--------|------------------------|
| Linux x64 | `takewhale-0.9.0-rc.1-x86_64-linux.tar.gz` |
| Linux ARM64 | `takewhale-0.9.0-rc.1-aarch64-linux.tar.gz` |
| macOS Intel | `takewhale-0.9.0-rc.1-x86_64-macos.tar.gz` |
| macOS Apple Silicon | `takewhale-0.9.0-rc.1-aarch64-macos.tar.gz` |
| Windows x64 | `takewhale-0.9.0-rc.1-x86_64-windows.zip` |

There is no Windows ARM64 archive yet. See [Windows ARM64](./windows-arm64.md).

The download address follows this pattern:

```text
https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.0-rc.1/<archive name>
```

The pages for each system show the full steps:

- [Linux x64](./linux-x64.md)
- [Linux ARM64](./linux-arm64.md)
- [macOS Intel](./macos-intel.md)
- [macOS Apple Silicon](./macos-arm64.md)
- [Windows x64](./windows-x64.md)
- [Windows ARM64](./windows-arm64.md)

## Desktop app

The desktop app has its own releases on GitHub, with tags that start with `desktop-v`. It comes as:

| System | File |
|--------|------|
| Windows | NSIS installer (`.exe`) or MSI |
| macOS | disk image (`.dmg`) |
| Linux | `.deb` package or AppImage |

Each one has `takewhale` and `takewhale-server` inside. How you get `takewhale` in a terminal depends on the file:

- **Windows installer or MSI:** the install folder goes to the front of your user PATH.
- **Linux `.deb`:** installs `/usr/bin/takewhale`.
- **macOS `.dmg` and Linux AppImage:** choose **Add takewhale to PATH** in the app's Settings.

> **Warning:** The desktop builds are not code-signed yet. Windows, macOS and Linux each show a warning the first time. The [Desktop App](../guides/desktop-app.md#install-the-app) guide explains each warning. Only install files from the project's GitHub releases.

## Docker

The release also publishes a Docker image for Linux x64 and ARM64:

```bash
docker pull ghcr.io/winnyboy5/takewhale-core:0.9.0-rc.1
docker run --rm ghcr.io/winnyboy5/takewhale-core:0.9.0-rc.1 --version
```

The image runs `takewhale` by default, so you pass its options straight after the image name. To run the server, add `--entrypoint takewhale-server`. A release candidate gets only its exact version tag, not `latest`.

## Check that it works

```bash
takewhale --version
```

You see:

```text
takewhale 0.9.0-rc.1
```

If you also installed the server, check it too:

```bash
takewhale-server --version
```

## Storage in the cloud

You do not need any cloud setup to start. A new repository keeps its data on your own disk.

When you want cloud storage, see [Storage Backend Configuration](../guides/storage-config.md). Two things often surprise people:

- `aws configure` and `az login` do nothing for Takewhale. Keys go in the settings file.
- Google Cloud Storage is the one exception. It can use `gcloud auth application-default login`.

## Uninstall

**Install script, archive or Homebrew on Linux and macOS:**

```bash
sudo rm -f /usr/local/bin/takewhale /usr/local/bin/takewhale-server
```

If you used Homebrew, run `brew uninstall takewhale` instead.

**PowerShell script on Windows:**

```powershell
Remove-Item "$env:LOCALAPPDATA\Takewhale" -Recurse -Force
```

Then remove `%LOCALAPPDATA%\Takewhale\bin` from your user PATH in Windows Settings.

**Desktop app:** uninstall it the normal way for your system. On Windows this also removes its PATH entry.

**Docker:**

```bash
docker rmi ghcr.io/winnyboy5/takewhale-core:0.9.0-rc.1
```

## Next steps

1. Follow the [Quickstart](../quickstart.md) for your first session.
2. Read [Settings](../configuration.md) to learn where settings live.
3. If something goes wrong, see [Troubleshooting](../guides/troubleshooting.md).
