# Linux x64

This page shows how to install Takewhale on a 64-bit Intel or AMD Linux computer. For other ways to install, see [Install Takewhale](./README.md).

## Quick install

```bash
curl -fsSL https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.sh | VERSION=0.9.0-rc.1 sh
```

This installs `takewhale` in `/usr/local/bin`. It does not install `takewhale-server`. Use Homebrew or the archive below if you need the server too.

## Install with Homebrew

```bash
brew install winnyboy5/tap/takewhale
```

This installs `takewhale` and `takewhale-server`.

## Install from the archive

Use this when you want both programs, or when you want to check the download first.

1. Download the archive and its checksum:

   ```bash
   curl -fLO https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.0-rc.1/takewhale-0.9.0-rc.1-x86_64-linux.tar.gz
   curl -fLO https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.0-rc.1/takewhale-0.9.0-rc.1-x86_64-linux.tar.gz.sha256
   ```

2. Check the download. You see `OK` when it matches:

   ```bash
   sha256sum -c takewhale-0.9.0-rc.1-x86_64-linux.tar.gz.sha256
   ```

3. Unpack it and copy both programs onto your PATH:

   ```bash
   tar xzf takewhale-0.9.0-rc.1-x86_64-linux.tar.gz
   sudo install -m 755 takewhale takewhale-server /usr/local/bin/
   ```

4. Check that it works:

   ```bash
   takewhale --version
   ```

## Linux packages

There is no APT, DNF, RPM or AUR package for the command-line tools. Use the script, Homebrew or the archive.

The desktop app has its own `.deb` package, which also installs `/usr/bin/takewhale`. See [Desktop App](../guides/desktop-app.md#install-the-app).

## Tab completion

Takewhale can write tab-completion scripts for bash, zsh, fish, elvish and PowerShell.

For bash:

```bash
mkdir -p ~/.local/share/bash-completion/completions
takewhale completions bash > ~/.local/share/bash-completion/completions/takewhale
```

For zsh, write the file to a folder in your `fpath`:

```bash
mkdir -p ~/.zfunc
takewhale completions zsh > ~/.zfunc/_takewhale
```

Then add `fpath=(~/.zfunc $fpath)` before `compinit` in `~/.zshrc`.

For fish:

```bash
mkdir -p ~/.config/fish/completions
takewhale completions fish > ~/.config/fish/completions/takewhale.fish
```

Open a new terminal to use them.

## What the build needs

The release build is made on Ubuntu 22.04. It uses your system's C library (glibc). A distribution of the same age or newer is the safe choice. Other distributions are not tested one by one.

## Troubleshooting

**"command not found" after install.** Check that `/usr/local/bin` is on your PATH:

```bash
echo "$PATH" | tr ':' '\n' | grep -x /usr/local/bin
```

If nothing prints, add `export PATH="/usr/local/bin:$PATH"` to `~/.bashrc` and open a new terminal.

**"Permission denied" during install.** The script needs `sudo` to write to `/usr/local/bin`. Or install to your own folder:

```bash
mkdir -p ~/.local/bin
curl -fsSL https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.sh | VERSION=0.9.0-rc.1 INSTALL_DIR="$HOME/.local/bin" sh
```

For more help, see [Troubleshooting](../guides/troubleshooting.md).
