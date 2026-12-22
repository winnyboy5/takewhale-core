# Configuration Reference

This page lists every key in a repository's `.takewhale/config.toml`.
Read it when you want to change where Takewhale stores files, who you are, or which servers you use.

Every section is optional.
A missing key uses its default.
For the server's own settings, see `CONFIGURATION.md` Part 2 at the repository root.

## Where settings live

| File | Holds | Change it with |
|------|-------|----------------|
| `<repository>/.takewhale/config.toml` | Everything on this page | `takewhale config set <key> <value>` |
| `~/.takewhaleconfig` | Only `author.name` and `author.email` | `takewhale config set --global <key> <value>` |
| `takewhale-server.toml` | The server's settings | Edit the file, or run `takewhale-server init` |

The `config` command has five actions.

```bash
takewhale config get author.email
takewhale config set author.email you@example.com
takewhale config unset performance.upload_concurrency
takewhale config list
takewhale config schema
```

`config schema` shows every key you can set, with its type and default.

## Which setting wins

When two places set the same thing, the higher one in the picture wins.

```mermaid
flowchart TD
    A["Command-line flag"] --> B["Environment variable"]
    B --> C["Repository config"]
    C --> D["~/.takewhaleconfig<br/>(author only)"]
    D --> E["Built-in default"]
```

> **Warning:** An unknown key is an error, and the config does not load.
> Put your own keys under `[custom]` instead.

## What `init` writes

A new repository starts with this file.
The numbers at the top are made fresh for each repository.

```toml
cdc_seed = 2671850592580005425
repo_namespace = "my-project"
layout_version = 2
repo_id = "90e8ecee4eaad52b"
config_version = 4

[storage]
backend = "filesystem"
base_path = ".takewhale/objects"
create_dirs = true
sync = false
file_permissions = "0644"

[performance]

[author]

[remotes]

[branches]

[protected_branches]

[custom]
```

## Repository identity (top of the file)

Takewhale writes these once.
Do not edit them by hand.

| Key | What it does | Default |
|-----|--------------|---------|
| `cdc_seed` | Seed for where chunk boundaries fall. A clone copies it from the server. | Made at `init`. `0` in old repositories. |
| `repo_namespace` | Folder name for this repository inside shared storage. Never change it. | Made at `init` |
| `layout_version` | Storage layout. `2` is the current one. | `2` for new repositories, `1` if missing |
| `repo_id` | A unique id. Stops two repositories from sharing a namespace by mistake. | Made at `init` |
| `config_version` | Version of this file's format. Takewhale upgrades old files on load. | `4` |

> **Tip:** When Takewhale upgrades an old file, it keeps the original as `config.toml.bak`.

## `[author]`: your name on each version

```toml
[author]
name = "Alice Smith"
email = "alice@example.com"
```

| Key | What it does | Default |
|-----|--------------|---------|
| `name` | Your name on each saved version | not set |
| `email` | Your email on each saved version | not set |

`commit` stops with an error until both are set.
`--author`, `TAKEWHALE_AUTHOR_NAME` and `TAKEWHALE_AUTHOR_EMAIL` win over this section.
Takewhale never guesses a name.

## `[storage]`: where objects are kept

Pick a backend with `backend`.
All other keys sit directly under `[storage]`.
There is no nested table such as `[storage.s3]`.

| `backend` | Storage |
|-----------|---------|
| `filesystem` | A local folder. The default. |
| `s3` | Amazon S3 and S3-compatible services |
| `azure` | Azure Blob Storage (preview) |
| `gcs` | Google Cloud Storage |

The schema also has a `multi` backend.
It is not implemented, so a repository set to it does not open.

### Local folder

```toml
[storage]
backend = "filesystem"
base_path = ".takewhale/objects"
create_dirs = true
sync = false
file_permissions = "0644"
```

| Key | What it does | Default |
|-----|--------------|---------|
| `base_path` | Folder for objects. A relative path starts at the repository root. | `./data`. `init` writes `.takewhale/objects`. |
| `create_dirs` | Make missing folders | `true` |
| `sync` | Wait for the disk after each write. Slower, but safer after a crash. | `false` |
| `file_permissions` | Permission code for stored files | `"0644"` |

### Amazon S3 and S3-compatible services

```toml
[storage]
backend = "s3"
bucket = "my-bucket"
region = "us-east-1"
endpoint = "http://localhost:9000"
prefix = ""
access_key_id = "AKIA..."
secret_access_key = "..."
```

| Key | What it does | Default |
|-----|--------------|---------|
| `bucket` | Bucket name. The bucket must exist already. | required |
| `region` | Bucket region | required |
| `endpoint` | Address of an S3-compatible service. Leave it out, or set it to `""`, for Amazon S3. | not set |
| `prefix` | Folder inside the bucket | `""` |
| `access_key_id` | Access key | needed in practice |
| `secret_access_key` | Secret key | needed in practice |

- The `takewhale` command reads the keys from this file only.
- `takewhale-server` reads `TAKEWHALE_S3_ACCESS_KEY_ID` and `TAKEWHALE_S3_SECRET_ACCESS_KEY` first.
- Standard `AWS_*` variables are not read.

> **Warning:** This file holds secrets in plain text.
> Takewhale keeps it readable by you only, and warns if others can read it.

### Azure Blob Storage (preview)

```toml
[storage]
backend = "azure"
container = "media-container"
prefix = ""
auth = { type = "account_key", account_name = "mystorageaccount", account_key = "..." }
```

| Key | What it does | Default |
|-----|--------------|---------|
| `container` | Container name | required |
| `prefix` | Folder inside the container | `""` |
| `auth` | How to sign in. See the four types below. | required |

| `auth` type | Fields |
|-------------|--------|
| `account_key` | `account_name`, `account_key` |
| `connection_string` | `value` |
| `sas` | `account_name`, `token` |
| `emulator` | none. For the local Azurite emulator. |

- Azure keys come from this file only.
- `account_name` and `account_key` go inside `auth`, never directly under `[storage]`.
- An older file with them directly under `[storage]` is upgraded on first open, when the upgrade is clear.

### Google Cloud Storage

```toml
[storage]
backend = "gcs"
bucket = "my-gcs-bucket"
project_id = "my-gcp-project"
prefix = ""
```

| Key | What it does | Default |
|-----|--------------|---------|
| `bucket` | Bucket name. The bucket must exist already. | required |
| `project_id` | Google Cloud project id | required |
| `credentials_path` | Service-account JSON file | not set: uses Application Default Credentials |
| `prefix` | Folder inside the bucket | `""` |

Application Default Credentials read `GOOGLE_APPLICATION_CREDENTIALS` or a `gcloud auth application-default login` session.

## Compression has no settings

Takewhale picks the compression from the file type.
There is no `[compression]` section and no key for it.
See [File Formats](./file-formats.md) for what each type gets.

## `[performance]`: speed settings

All three keys are empty by default.
An environment variable wins over each key.
With neither, Takewhale uses a built-in number.

| Key | What it does | Order used |
|-----|--------------|------------|
| `upload_concurrency` | Chunks sent at once on `push` | `TAKEWHALE_UPLOAD_CONCURRENCY`, this key, then 32 |
| `download_concurrency` | Chunks fetched at once on `pull` and `fetch` | `TAKEWHALE_DOWNLOAD_CONCURRENCY`, this key, then 32 (24 for pack reads) |
| `pack_workers` | Server writes at once while it unpacks a push | `TAKEWHALE_PACK_WORKERS`, this key, then 8 |

More speed settings are environment variables.
See [Environment Variables](./environment.md).

## `[remotes.<name>]`: servers you push to

```toml
[remotes.origin]
url = "http://media-server.example.com/my-project"
```

| Key | What it does | Default |
|-----|--------------|---------|
| `url` | Server address. Starts with `http://` or `https://`. | required |
| `fetch` | A different address for fetching | same as `url` |
| `push` | A different address for pushing | same as `url` |
| `token` | Sign-in token | not set |
| `api_key` | API key, stored in plain text in this file | not set |

`takewhale remote add --token` and `takewhale config set remotes.<name>.token` save the token in the system keychain, not in this file.
With `TAKEWHALE_NO_KEYRING` set, they fail with `keychain_unavailable`.
A `token` you type into the file by hand is still read.

See [Authentication](./authentication.md#how-the-client-finds-your-credential) for the order Takewhale uses.

## `[branches.<name>]`: tracking

```toml
[branches.main]
remote = "origin"
merge = "refs/heads/main"
```

`takewhale push -u origin main` writes this for you.

## `[protected_branches.<name>]`: protection

```toml
[protected_branches.main]
prevent_deletion = true
```

| Key | What it does | Default |
|-----|--------------|---------|
| `prevent_deletion` | Stop the branch from being deleted or renamed | `true` |

Protection does not block force pushes.
An old `prevent_force_push` key is accepted and ignored.

## `[custom]`: your own keys

```toml
[custom]
studio_pipeline_id = "vfx-42"
```

Takewhale keeps these keys and never reads them.

## Settings that were removed

These sections did nothing and are gone.
An old file that has them still loads with a warning.
Takewhale drops them when it saves the file.

- `[app]`, `[observability]`, `[security]` (removed in `config_version` 4)
- `[performance.cache]` and `performance.buffer_size` (removed in `config_version` 4)
- `[compression]`, `[performance.connection_pool]` and `[performance.timeouts]` (never read)

| Removed key | Use this instead |
|-------------|------------------|
| `[security] cors_origins` | `cors_allowed_origins` in `takewhale-server.toml` |
| `[security.rate_limiting]` | `enable_rate_limiting`, `rate_limit_rps`, `rate_limit_burst` in `takewhale-server.toml` |
| `[security] tls_cert_path`, `tls_key_path` | The same keys in `takewhale-server.toml` |
| `[security] auth_enabled` | `enable_auth` in `takewhale-server.toml` |
| `[security] api_key` | `api_key` under `[remotes.<name>]`, or `TAKEWHALE_API_KEY` |
| `[observability]` logging | `TAKEWHALE_LOG` and `RUST_LOG` |
| `[observability.metrics]` | `TAKEWHALE_METRICS_ADDR` |
| `[performance.cache]` | `TAKEWHALE_ODB_CACHE_MB` |

At-rest encryption is per repository, with `takewhale key init`.

## See also

- [Environment Variables](./environment.md)
- [Authentication](./authentication.md)
- [Storage Backend Configuration](../guides/storage-config.md)
- [Security](../architecture/security.md)
