# Linux ARM64

This page shows how to install Takewhale on 64-bit ARM Linux. Examples are a Raspberry Pi with a 64-bit system, or an ARM cloud server. For other ways to install, see [Install Takewhale](./README.md).

> **Note:** You need a 64-bit system. Run `uname -m`. It must print `aarch64` or `arm64`. There is no build for 32-bit ARM.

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

1. Download the archive and its checksum:

   ```bash
   curl -fLO https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.0-rc.1/takewhale-0.9.0-rc.1-aarch64-linux.tar.gz
   curl -fLO https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.0-rc.1/takewhale-0.9.0-rc.1-aarch64-linux.tar.gz.sha256
   ```

2. Check the download. You see `OK` when it matches:

   ```bash
   sha256sum -c takewhale-0.9.0-rc.1-aarch64-linux.tar.gz.sha256
   ```

3. Unpack it and copy both programs onto your PATH:

   ```bash
   tar xzf takewhale-0.9.0-rc.1-aarch64-linux.tar.gz
   sudo install -m 755 takewhale takewhale-server /usr/local/bin/
   ```

4. Check that it works:

   ```bash
   takewhale --version
   ```

## Small devices with little memory

On a device with 1 to 2 GB of memory, lower how much Takewhale does at once. Run these inside your repository:

```bash
takewhale config set performance.upload_concurrency 4
takewhale config set performance.download_concurrency 4
```

You can also make the in-memory caches smaller with environment variables:

```bash
export TAKEWHALE_ODB_CACHE_MB=256
export TAKEWHALE_CHUNK_CACHE_BYTES=134217728
```

`TAKEWHALE_ODB_CACHE_MB` defaults to 512. `TAKEWHALE_CHUNK_CACHE_BYTES` sets the cache `add` uses to store similar chunks as small differences. A smaller cache can save less space. See [Environment Variables](../reference/environment.md).

## What the build needs

The ARM64 build is cross-compiled on Ubuntu 22.04. It uses your system's C library (glibc). A distribution of the same age or newer is the safe choice.

It has not been tested on specific boards or cloud servers. Raspberry Pi, AWS Graviton and other ARM machines should work, but they are not checked one by one.

## Troubleshooting

**"Illegal instruction" or "cannot execute binary file".** You are probably on a 32-bit system. Check with `uname -m`, and install a 64-bit system if it does not print `aarch64`.

**"command not found" after install.** Check that `/usr/local/bin` is on your PATH. See the same tip on the [Linux x64](./linux-x64.md#troubleshooting) page.

For tab completion, see [Linux x64](./linux-x64.md#tab-completion). The steps are the same.
