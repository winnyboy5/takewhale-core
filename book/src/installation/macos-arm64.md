# macOS Apple Silicon

This page shows how to install Takewhale on a Mac with an Apple chip (M1 or newer). For other ways to install, see [Install Takewhale](./README.md).

> **Tip:** Not sure which chip you have? Run `uname -m`. It prints `arm64` on Apple Silicon. If it prints `x86_64`, see [macOS Intel](./macos-intel.md).

## Quick install

```bash
curl -fsSL https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.sh | VERSION=0.9.0-rc.1 sh
```

The script picks the build for your chip. It installs `takewhale` in `/usr/local/bin` and asks for your password when it needs to. It does not install `takewhale-server`.

## Install with Homebrew

```bash
brew install winnyboy5/tap/takewhale
```

This installs `takewhale` and `takewhale-server`. If `brew` cannot find the formula, use the install script.

## Install from the archive

1. Download the archive and its checksum:

   ```bash
   curl -fLO https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.0-rc.1/takewhale-0.9.0-rc.1-aarch64-macos.tar.gz
   curl -fLO https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.0-rc.1/takewhale-0.9.0-rc.1-aarch64-macos.tar.gz.sha256
   ```

2. Check the download. You see `OK` when it matches:

   ```bash
   shasum -a 256 -c takewhale-0.9.0-rc.1-aarch64-macos.tar.gz.sha256
   ```

3. Unpack it and copy both programs onto your PATH:

   ```bash
   tar xzf takewhale-0.9.0-rc.1-aarch64-macos.tar.gz
   sudo mkdir -p /usr/local/bin
   sudo install -m 755 takewhale takewhale-server /usr/local/bin/
   ```

4. Check that it works:

   ```bash
   takewhale --version
   ```

## If macOS blocks the program

The programs are not signed yet. If you downloaded the archive with a web browser, macOS may say it "cannot be opened because the developer cannot be verified".

Remove the download mark, then try again:

```bash
xattr -d com.apple.quarantine /usr/local/bin/takewhale /usr/local/bin/takewhale-server
```

Or open System Settings, go to Privacy & Security, and choose **Allow Anyway**.

## Desktop app

The desktop app comes as a `.dmg` disk image. It does not change your PATH by itself. Move the app to `/Applications`, open it, and choose **Add takewhale to PATH** in Settings. macOS asks for your password, then links `/usr/local/bin/takewhale`.

See [Desktop App](../guides/desktop-app.md#install-the-app) for the first-run warning.

## Tab completion

zsh is the default shell on macOS. Write the completion file to a folder in your `fpath`:

```bash
mkdir -p ~/.zfunc
takewhale completions zsh > ~/.zfunc/_takewhale
```

Then add `fpath=(~/.zfunc $fpath)` before `compinit` in `~/.zshrc`, and open a new terminal.

## What the build needs

The Apple Silicon build is made on a GitHub macOS 15 runner. It runs natively, without Rosetta. Older macOS versions and each chip model are not tested one by one.

## Troubleshooting

**"command not found" after install.** Check that `/usr/local/bin` is on your PATH:

```bash
echo "$PATH" | tr ':' '\n' | grep -x /usr/local/bin
```

If nothing prints, add `export PATH="/usr/local/bin:$PATH"` to `~/.zshrc` and open a new terminal.

**The script fails to move the file.** A new Mac may have no `/usr/local/bin` folder. Create it, then run the script again:

```bash
sudo mkdir -p /usr/local/bin
```

For more help, see [Troubleshooting](../guides/troubleshooting.md).
