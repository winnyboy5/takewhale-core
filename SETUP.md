# Set up Takewhale

This page shows you how to install Takewhale and run a server for your team.
You need a server only to share repositories. On your own, `init`, `add`, `commit` and `log` work with no server.

To build Takewhale from source, see [DEVELOPMENT_GUIDE.md](DEVELOPMENT_GUIDE.md) instead.

Version: **0.9.0-rc.1**.

## The steps at a glance

This picture shows the order of the server setup steps on this page.

```mermaid
flowchart LR
    A["Install"] --> B["Write config"]
    B --> C["Create admin"]
    C --> D["Start server"]
    D --> E["Add a repository"]
    E --> F["Connect clients"]
```

## 1. Install the programs

### Download an archive

Each archive on [GitHub Releases](https://github.com/winnyboy5/takewhale-core/releases) holds both `takewhale` and `takewhale-server`.
A `.sha256` file sits next to each archive, so you can check the download.

| System | Archive |
|--------|---------|
| Linux x86_64 | `takewhale-0.9.0-rc.1-x86_64-linux.tar.gz` |
| Linux ARM64 | `takewhale-0.9.0-rc.1-aarch64-linux.tar.gz` |
| macOS Intel | `takewhale-0.9.0-rc.1-x86_64-macos.tar.gz` |
| macOS Apple Silicon | `takewhale-0.9.0-rc.1-aarch64-macos.tar.gz` |
| Windows x86_64 | `takewhale-0.9.0-rc.1-x86_64-windows.zip` |

On Linux x86_64:

```bash
curl -fsSL https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.0-rc.1/takewhale-0.9.0-rc.1-x86_64-linux.tar.gz \
  | sudo tar xz -C /usr/local/bin
```

On Windows, in PowerShell:

```powershell
Invoke-WebRequest -Uri "https://github.com/winnyboy5/takewhale-core/releases/download/v0.9.0-rc.1/takewhale-0.9.0-rc.1-x86_64-windows.zip" -OutFile takewhale.zip
Expand-Archive takewhale.zip -DestinationPath "$env:LOCALAPPDATA\Takewhale\bin"
[Environment]::SetEnvironmentVariable("Path", "$env:Path;$env:LOCALAPPDATA\Takewhale\bin", "User")
```

### Use an install script

The scripts install the newest release. On Linux and macOS, set `VERSION` to pick another one.

```bash
# Linux or macOS: installs the takewhale program only
curl -fsSL https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.sh | sh
```

```powershell
# Windows: unpacks the whole archive, so you get both programs
iwr -UseBasicParsing https://raw.githubusercontent.com/winnyboy5/takewhale-core/main/install.ps1 | iex
```

> **Tip:** On Linux and macOS, the script does not install `takewhale-server`. Take it from the archive.

### Use Homebrew

```bash
brew install winnyboy5/tap/takewhale
```

`packaging/apt/` and `packaging/chocolatey/` hold build recipes. They are not hosted package feeds yet.

### Use Docker

The image holds both programs. It starts `takewhale` by default.

```bash
docker pull ghcr.io/winnyboy5/takewhale-core:0.9.0-rc.1
docker run --rm ghcr.io/winnyboy5/takewhale-core:0.9.0-rc.1 --version
```

To run the server instead, set the entrypoint to `takewhale-server`.
This example is for a quick try only. It has no sign-in.

```bash
mkdir -p data
docker run --rm -p 3000:3000 -v "$PWD/data:/data" \
  -e TAKEWHALE_ALLOW_INSECURE_BIND=1 \
  --entrypoint takewhale-server \
  ghcr.io/winnyboy5/takewhale-core:0.9.0-rc.1 \
  --host 0.0.0.0 --data-dir /data/repos
```

> **Warning:** The container runs as user id 1000. That user must be able to write to the `data` folder.

## 2. Try the server with no config

`takewhale-server` starts with built-in defaults when there is no config file.

```bash
takewhale-server
```

It logs a warning that it found no `takewhale-server.toml`.

| Setting | Default |
|---------|---------|
| Port | `3000` |
| Host | `127.0.0.1` (this computer only) |
| Repository folder | `./repos` |
| Sign-in | off |
| Rate limit | off |

Flags override the config file:

| Flag | What it does | Default |
|------|--------------|---------|
| `-p`, `--port <PORT>` | Port to listen on | `3000` |
| `--host <HOST>` | Address to listen on | `127.0.0.1` |
| `--data-dir <DIR>` | Folder that holds the repositories | `./repos` |
| `-c`, `--config <FILE>` | Config file to read | `takewhale-server.toml` |

The server reads `takewhale-server.toml` from the current folder.
If you name a config file with `--config` and it is missing, the server stops with an error.

> **Warning:** With sign-in off, the server refuses to listen on any address except `127.0.0.1` or `localhost`. Set `TAKEWHALE_ALLOW_INSECURE_BIND=1` only when something else guards the server, like a proxy with its own sign-in.

## 3. Write a config and create the first admin

The `init` wizard writes `takewhale-server.toml` and creates the first admin in one step.

```bash
takewhale-server init --enable-auth
```

It asks for the host, port, data folder and the admin's name, email and password.
With `--enable-auth` it also makes a random JWT secret, keeps sign-up closed and turns on the rate limit.

To run it from a script, pass the password in the environment, never as a flag:

```bash
TAKEWHALE_ADMIN_PASSWORD='a-strong-password' \
takewhale-server init --non-interactive --enable-auth \
  --admin-username alice --admin-email alice@example.com
```

> **Tip:** `--admin-password-stdin` reads the password from stdin instead. It needs `--non-interactive`.

`init` also takes `--storage s3|gcs|azure` with `--storage-*` flags. These set the storage for new repositories.
See [CONFIGURATION.md](CONFIGURATION.md#storage-for-new-repositories).

To check cloud credentials before you start, run `takewhale-server storage-test` with the same `--storage` flags.

### A config file for real use

Here is a small `takewhale-server.toml`. Every key is described in [CONFIGURATION.md](CONFIGURATION.md).

```toml
port = 3000
host = "0.0.0.0"
repos_dir = "./repos"

enable_auth = true
jwt_secret = "replace-with-a-long-random-secret"
allow_open_registration = false

enable_rate_limiting = true

enable_tls = true
tls_cert_path = "/etc/takewhale/cert.pem"
tls_key_path = "/etc/takewhale/key.pem"
```

- The server refuses unknown keys, so a typo stops it at start-up.
- There is no `[storage]` section here. Storage is set per repository, in step 5.
- With TLS on, the server serves HTTP on `port` and HTTPS on `tls_port` (default `3443`).
- Two full examples ship in `crates/takewhale-server/`: `takewhale-server.example.toml` and `takewhale-server-production.example.toml`.

## 4. Start the server

```bash
takewhale-server --config takewhale-server.toml
```

Before it takes requests, the server checks that every repository's storage works.
A bad cloud setting stops the start-up with a clear error.
Set `TAKEWHALE_STARTUP_PROBE=0` to skip this check.

### When the server is busy

| Setting | What it limits | Default |
|---------|----------------|---------|
| `TAKEWHALE_MAX_PACK_JOBS` | Pack jobs running at once | Number of CPUs, at least 4 |
| `TAKEWHALE_UPLOAD_MEMORY_MB` | Memory held by uploads in flight, in MiB | 2048, or a quarter of the machine's memory if that is less |

Past these limits the server answers `503` with `Retry-After`, and the client tries again.

## 5. Add a repository to the server

The server does not create a repository when you push. A push to a missing repository gets `404`.

Each repository is a folder under `repos_dir`. On the server machine, create one like this:

```bash
takewhale init ./repos/design-assets
```

With sign-in on, an admin can also create one over HTTP with `POST /admin/repos`.

Each repository keeps its storage settings in its own `.takewhale/config.toml`.
A new repository stores data on the local disk. To use a cloud bucket, add a `[storage]` section:

```toml
[storage]
backend = "s3"
bucket = "my-bucket"
region = "us-east-1"
access_key_id = "minioadmin"
secret_access_key = "minioadmin"
endpoint = "http://localhost:9000"   # leave out for AWS S3
prefix = "media/"
```

Examples for Azure and Google Cloud Storage are in [CONFIGURATION.md](CONFIGURATION.md).
Working examples for each backend are in `dev-tests/qa-suite/config/backends/`.

## 6. Add users

Log in as the admin from any computer with `takewhale`:

```bash
takewhale auth login --server https://host:3443
```

Then manage users and keys:

```bash
takewhale auth admin create-user bob --role write
takewhale auth admin set-role bob admin
takewhale auth admin list-users
takewhale auth key create --name ci
```

`takewhale auth key create` prints the new key once. Keep it safe.

### Roles

| Role | What the user can do |
|------|----------------------|
| `read` | Read repositories |
| `write` | Read and push |
| `admin` | Everything, plus manage users and keys |

To limit a user to some repositories, give per-repository grants:

```bash
takewhale auth admin grant alice design-assets write
takewhale auth admin revoke-grant alice design-assets
```

A repository with at least one grant checks grants only. A repository with no grants checks the role.
Set `TAKEWHALE_GRANTS_ENFORCE=strict` to check grants everywhere.

> **Tip:** `takewhale-server admin` manages users while the server is stopped. Run `takewhale-server admin --help` to see its commands.

Users, keys and grants are saved as files in `auth_store_dir`. By default that is an `auth` folder next to `repos_dir`.

## 7. Connect a client

On each teammate's computer:

```bash
takewhale auth login --server https://host:3443
takewhale clone https://host:3443/design-assets
```

Or add the server to a repository you already have:

```bash
takewhale remote add origin https://host:3443/design-assets
takewhale push
```

Remote URLs must start with `http://` or `https://`.

The client finds a credential in this order:

1. The `TAKEWHALE_TOKEN` or `TAKEWHALE_API_KEY` environment variable.
2. `token` or `api_key` for that remote in `.takewhale/config.toml`.
3. Your system keychain, saved by `takewhale auth login`.

To lock files while you edit them, see [`book/src/cli/lock.md`](book/src/cli/lock.md).

## Read more

- [CONFIGURATION.md](CONFIGURATION.md): every client and server setting.
- [env-knobs.md](env-knobs.md): environment variables for tuning.
- [CLI_REFERENCE.md](CLI_REFERENCE.md): every command and flag.
- [book/src/reference/authentication.md](book/src/reference/authentication.md): sign-in in depth.
