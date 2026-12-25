# Takewhale Configuration Reference

This page lists every setting for the `takewhale` program and for
`takewhale-server`. Read it when you want to change how Takewhale stores files,
signs in, or runs the server.

There are three places to set things:

1. **The repository config:** `.takewhale/config.toml` inside each repository.
2. **The server config:** `takewhale-server.toml` for the server.
3. **Environment variables:** listed in [env-knobs.md](env-knobs.md).

## Which setting wins

When two places set the same thing, the higher one in this picture wins.

```mermaid
flowchart TD
    A["Command-line flag"] --> B["Environment variable"]
    B --> C["Repository config"]
    C --> D["User-wide config<br/>(author only)"]
    D --> E["Built-in default"]
```

For example, the author name comes from `--author`, then
`TAKEWHALE_AUTHOR_NAME`, then the repository config, then `~/.takewhaleconfig`.
Server flags like `--port` win over `takewhale-server.toml`.

---

# Part 1: The repository config

## Where it lives

```
<repository>/.takewhale/config.toml
```

`takewhale init` and `takewhale clone` write it. Change values with
`takewhale config`:

```bash
takewhale config set author.email you@example.com
takewhale config get author.email
takewhale config list
takewhale config schema
takewhale config unset performance.upload_concurrency
```

`config schema` shows every key you can set, with its type and default.

> **Warning:** Unknown keys are an error. A typo stops the config from loading.
> Put your own keys under `[custom]` instead.

## What `init` writes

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

The numbers at the top are made fresh for each repository.

## Repository identity (top of the file)

Takewhale writes these once. Do not edit them by hand.

| Key | What it does | Default |
|-----|--------------|---------|
| `cdc_seed` | Seed for where chunk boundaries fall. Clones copy it from the server | made at `init` (`0` in old repositories) |
| `repo_namespace` | Folder name for this repository inside a shared bucket. Never change it | made at `init` |
| `layout_version` | Storage layout. `2` is the current one | `2` for new repositories, `1` if missing |
| `repo_id` | A unique id. Stops two repositories from sharing a namespace by mistake | made at `init` |
| `config_version` | Version of this file's format. Takewhale upgrades old files on load | `4` |

> **Tip:** When Takewhale upgrades an old config, it keeps the original as
> `config.toml.bak`.

## `[author]`: your name on each version

| Key | What it does | Default |
|-----|--------------|---------|
| `name` | Your name on versions, merges, tags and locks | not set |
| `email` | Your email on versions, merges and tags | not set |

`commit`, `merge`, annotated `tag`, `revert`, `rebase`, `cherry-pick` and
`lock create` refuse to run without a name and email. The error code is
`author_missing`. Nothing is guessed from `$USER`.

Set your name once for all repositories with `--global`. It saves to
`~/.takewhaleconfig`. Only `author.name` and `author.email` can go there.

```bash
takewhale config set --global author.name "Your Name"
takewhale config set --global author.email you@example.com
```

## `[storage]`: where objects are kept

Pick a backend with `backend`. All other keys sit directly under `[storage]`.
There is no nested table.

### Local folder (the default)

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
| `base_path` | Folder for objects. A relative path starts at the repository root | `./data` (`init` writes `.takewhale/objects`) |
| `create_dirs` | Make missing folders | `true` |
| `sync` | Wait for the disk after each write. Slower, safer | `false` |
| `file_permissions` | Permission code for stored files | `"0644"` |

> **Note:** `create_dirs`, `sync` and `file_permissions` are checked and saved,
> but nothing uses them yet. Changing them has no effect today.

### Amazon S3, MinIO and other S3-compatible services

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
| `bucket` | Bucket name. The bucket must exist already | required |
| `region` | Bucket region | required |
| `endpoint` | Address of MinIO or another S3-compatible service. Leave it out for AWS | not set |
| `prefix` | Folder inside the bucket | `""` |
| `access_key_id` | Access key | needed in practice |
| `secret_access_key` | Secret key | needed in practice |

Where the keys come from:

- **The `takewhale` program** reads them from this file only.
- **`takewhale-server`** reads `TAKEWHALE_S3_ACCESS_KEY_ID` and
  `TAKEWHALE_S3_SECRET_ACCESS_KEY` first, then this file. If a key is in
  neither place, the error names both.
- `AWS_ACCESS_KEY_ID` and other standard AWS variables are not read.

The keys need `s3:GetObject`, `s3:PutObject`, `s3:DeleteObject` and
`s3:ListBucket` on the bucket.

> **Warning:** This file holds secrets in plain text. Takewhale keeps
> `config.toml` readable by you only (mode 0600 on Unix, an owner-only ACL on
> Windows). It warns if you make it readable by others.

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
| `auth` | How to sign in. See the four types below | required |

The `auth` types are:

- `account_key` with `account_name` and `account_key`
- `connection_string` with `value`
- `sas` with `account_name` and `token`
- `emulator` with no fields, for the local Azurite emulator

Azure keys come from this file only.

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
| `bucket` | Bucket name. The bucket must exist already | required |
| `project_id` | Google Cloud project id | required |
| `credentials_path` | Service-account JSON file | not set: uses Application Default Credentials |
| `prefix` | Folder inside the bucket | `""` |

> **Warning:** Since 0.4.0, the server stops at startup if its GCS
> credentials cannot sign direct-upload links. This happens with some
> Application Default Credentials. To fix it, give the service account the
> `iam.serviceAccounts.signBlob` permission, or point
> `GOOGLE_APPLICATION_CREDENTIALS` at a service-account key file. To send all
> transfers through the server on purpose, set
> `TAKEWHALE_GCS_DISABLE_PRESIGN=1`. That path makes many more requests.

The schema also has a `multi` backend. It is not implemented. A repository
set to it fails to open.

## Compression has no settings

Takewhale picks the compression from the file type. There is no setting for
it. [SUPPORTED_FORMATS.md](SUPPORTED_FORMATS.md) shows what each type gets.

`takewhale gc --repack` stores older versions as differences. That also has no
setting. It only runs when you ask for `gc --repack`.

## `[performance]`: speed settings

All three keys are empty by default. A key you set wins. An empty key falls
back to an environment variable, then to a built-in number.

| Key | What it does | Order used |
|-----|--------------|------------|
| `upload_concurrency` | Chunks sent at once on `push` | this key, then `TAKEWHALE_UPLOAD_CONCURRENCY`, then 32 |
| `download_concurrency` | Chunks fetched at once on `pull` and `fetch` | this key, then `TAKEWHALE_DOWNLOAD_CONCURRENCY`, then 32 (24 for pack reads) |
| `pack_workers` | Server writes at once while it unpacks a push | this key, then `TAKEWHALE_PACK_WORKERS`, then 8 |

More speed settings are environment variables. See [env-knobs.md](env-knobs.md).

## `[remotes.<name>]`: servers you push to

```toml
[remotes.origin]
url = "http://media-server.example.com/my-project"
```

| Key | What it does | Default |
|-----|--------------|---------|
| `url` | Server address. Must start with `http://` or `https://` | required |
| `fetch` | A different address for fetching | same as `url` |
| `push` | A different address for pushing | same as `url` |
| `token` | Sign-in token | not set |
| `api_key` | API key. Stored in plain text in this file | not set |

`takewhale config set remotes.origin.token` and `takewhale remote add --token`
save the token in your OS keychain, not in this file. A `token` you type into
the file by hand is still read.

### How the sign-in is found

Takewhale looks in three places, in this order:

```mermaid
flowchart TD
    A["Need a sign-in"] --> B{"TAKEWHALE_TOKEN or<br/>TAKEWHALE_API_KEY set?"}
    B -->|"Yes"| C["Use it"]
    B -->|"No"| D{"token or api_key<br/>in config.toml?"}
    D -->|"Yes"| E["Use it"]
    D -->|"No"| F{"Saved in the<br/>OS keychain?"}
    F -->|"Yes"| G["Use it"]
    F -->|"No"| H["No sign-in"]
```

- A `token` wins over an `api_key` in the same place.
- After a request works, a sign-in from the config file is copied into the
  keychain.
- A sign-in from `TAKEWHALE_TOKEN` or `TAKEWHALE_API_KEY` is never copied. So a
  script cannot overwrite your own saved sign-in.
- If the server answers 401 to a keychain sign-in, Takewhale forgets it and
  tries the next place.
- `TAKEWHALE_NO_KEYRING` turns the keychain off.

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

## `[custom]`: your own keys

```toml
[custom]
studio_pipeline_id = "vfx-42"
```

Takewhale keeps these keys and never reads them.

## Settings that were removed

`config_version` 4 removed `[app]`, `[observability]`, `[security]`,
`[performance.cache]` and `performance.buffer_size`. Version 0.4.0 removed
`[compression]`. None of them did anything. Takewhale drops them when it
upgrades an old file.

| Removed key | Use this instead |
|-------------|------------------|
| `[security] cors_origins` | `cors_allowed_origins` in `takewhale-server.toml` |
| `[security.rate_limiting]` | `enable_rate_limiting`, `rate_limit_rps`, `rate_limit_burst` in `takewhale-server.toml` |
| `[security] auth_enabled` | `enable_auth` in `takewhale-server.toml` |
| `[security] api_key` | `api_key` under `[remotes.<name>]`, or `TAKEWHALE_API_KEY` |
| `[observability]` logging | `TAKEWHALE_LOG` and `RUST_LOG` |
| `[observability.metrics]` | `TAKEWHALE_METRICS_ADDR` |

---

# Part 2: The server config

## Where it lives

The server reads `takewhale-server.toml` from the folder it starts in.

- If that file is missing, the server uses built-in defaults and logs a warning.
- If you name a file with `-c` or `--config` and it is missing, the server
  stops with an error.
- Unknown keys are an error. The server config has no `[storage]` table.

`takewhale-server init` writes this file for you.

## Server settings

| Key | What it does | Default |
|-----|--------------|---------|
| `port` | HTTP port | `3000` |
| `host` | Address to listen on | `"127.0.0.1"` |
| `repos_dir` | Folder that holds the served repositories | `"./repos"` |
| `enable_tls` | Turn HTTPS on | `false` |
| `tls_port` | HTTPS port | `3443` |
| `tls_cert_path` | Certificate file (PEM) | not set |
| `tls_key_path` | Private key file (PEM) | not set |
| `tls_self_signed` | Make a self-signed certificate. For testing only | `false` |
| `tls_min_version` | Lowest TLS version: `"1.2"` or `"1.3"` | `"1.3"` |
| `enable_auth` | Turn sign-in on | `false` |
| `jwt_secret` | Secret for sign-in tokens. Needed when sign-in is on | not set |
| `allow_open_registration` | Let anyone register. New accounts get the Read role | `false` |
| `auth_store_dir` | Folder for users, keys and grants | an `auth/` folder next to `repos_dir` |
| `enable_rate_limiting` | Limit requests per address | `false` |
| `rate_limit_rps` | Requests per second | `1000` |
| `rate_limit_burst` | Short burst allowance | `2000` |
| `cors_allowed_origins` | Allowed web origins, exact match | not set: no CORS headers |
| `presigned_url_ttl_seconds` | How long a direct-upload link stays valid | `43200` (12 hours) |
| `verify_content_on_complete` | Check direct uploads against their hash, in the background | `true` |
| `log_format` | Log style: `full`, `pretty`, `compact` or `json` | `"full"` |
| `default_storage` | Storage for new repositories made through the admin API | not set |
| `[encryption] enabled` | Accept encrypted repositories | `false` |
| `[encryption] master_key_path` | Master key file. Needed when encryption is on | not set |

> **Warning:** Keep `rate_limit_rps` high. A push sends about one request per
> chunk, so a low limit blocks normal pushes.

`TAKEWHALE_JWT_SECRET` wins over `jwt_secret`. The server warns if both are set
and differ.

## Server flags

| Flag | What it does |
|------|--------------|
| `-p, --port <PORT>` | Overrides `port` |
| `--host <HOST>` | Overrides `host` |
| `--data-dir <PATH>` | Overrides `repos_dir` |
| `-c, --config <PATH>` | Which config file to read. Default `takewhale-server.toml` |
| `--exit-on-stdin-eof` | Stop when standard input closes. The desktop app uses this |

## Storage for each served repository

Each served repository is a normal Takewhale repository at
`<repos_dir>/<name>`. The server reads that repository's own `[storage]` table
on each request. Use the snippets in Part 1.

## Storage for new repositories

With sign-in on, admins make repositories with `takewhale remote repos create`.
By default, each one keeps its objects in its own folder. Set
`default_storage` to use a bucket instead:

```toml
[default_storage]
backend = "s3"
bucket = "my-media-bucket"
region = "us-east-1"
endpoint = "http://localhost:9000"
prefix = ""
access_key_id = "..."
secret_access_key = "..."
```

- You can leave out the two keys if the server has `TAKEWHALE_S3_ACCESS_KEY_ID`
  and `TAKEWHALE_S3_SECRET_ACCESS_KEY` set.
- GCS takes `bucket`, `project_id` and an optional `credentials_path`.
- Azure takes `container`, an optional `prefix` and an `auth` table.
- Existing repositories do not change.

> **Warning:** Deleting a repository does not delete its cloud data. The answer
> says `storage_retained: true`. Remove the objects from the bucket yourself.

`takewhale-server init` can write this table for you with `--storage s3`,
`gcs` or `azure` and the `--storage-*` flags:

| Flag | For | What it sets |
|------|-----|--------------|
| `--storage <KIND>` | all | `filesystem` (default), `s3`, `gcs` or `azure` |
| `--storage-bucket <NAME>` | s3, gcs | Bucket name |
| `--storage-region <REGION>` | s3 | Region |
| `--storage-endpoint <URL>` | s3 | Address of MinIO or another S3-compatible service |
| `--storage-prefix <PREFIX>` | all cloud | Folder inside the bucket |
| `--storage-container <NAME>` | azure | Container name |
| `--storage-account <NAME>` | azure | Storage account name |
| `--storage-project <ID>` | gcs | Project id |
| `--storage-secret-stdin` | all cloud | Read keys from standard input as `name=value` lines |

The secret lines are `access-key-id` and `secret-access-key` (S3),
`credentials-path` (GCS), or `connection-string` or `account-key` (Azure).

Check a bucket before you use it. `storage-test` writes, reads and deletes a
small test object:

```bash
printf 'access-key-id=KEY\nsecret-access-key=SECRET\n' | \
  takewhale-server storage-test --storage s3 --storage-bucket media \
    --storage-endpoint http://localhost:9000 --storage-secret-stdin
```

It prints `{"ok":true}` and exits with 0, or prints the error and exits with 1.

## How upload checks work

Direct uploads go from your computer straight to the bucket. The server never
sees those bytes, so it reads them back to check them.

1. The server records the pack as unchecked and answers the push at once.
2. A background worker checks one pack at a time.
3. A pack that is not checked yet is never handed out as a direct download
   link. Reads go through the server, which checks each chunk as it reads.

The settings for this are `TAKEWHALE_PACK_VERIFY_PACK_CONCURRENCY` (default 1),
`TAKEWHALE_PACK_VERIFY_CONCURRENCY` (default 16) and
`TAKEWHALE_PACK_VERIFY_BUDGET_SECS` (default 300). Uploads through the server
itself are always checked.

> **Warning:** Turning `verify_content_on_complete` off means the server only
> checks that an object exists, not what it holds.

## Limits on busy work

The server limits its most costly work, so a busy moment does not use up its
memory. When a request cannot get a share within about a second, the server
answers `503` with `Retry-After`. The `takewhale` program waits and tries
again by itself.

| Variable | What it limits | Default |
|----------|----------------|---------|
| `TAKEWHALE_MAX_PACK_JOBS` | Pack builds and unpacks running at once | the CPU count, at least 4 |
| `TAKEWHALE_UPLOAD_MEMORY_MB` | Memory for upload bodies in flight, in MiB | 2048, or a quarter of the machine's memory if that is less |

Both are new in 0.9.0-rc.1. A value of `0` or text that is not a number uses
the default.

---

# Part 3: Environment variables

Environment variables win over the config files. The ones most people need:

| Variable | Used by | What it does |
|----------|---------|--------------|
| `TAKEWHALE_TOKEN` | client | Sign-in token. Wins over everything else |
| `TAKEWHALE_API_KEY` | client | API key. Used when no token is set |
| `TAKEWHALE_NO_KEYRING` | client | Do not use the OS keychain |
| `TAKEWHALE_AUTHOR_NAME`, `TAKEWHALE_AUTHOR_EMAIL` | client | Your name and email |
| `TAKEWHALE_LOG` | client | Log filter, like `debug`. Falls back to `RUST_LOG` |
| `TAKEWHALE_LOG_FORMAT` | both | Log style |
| `TAKEWHALE_JWT_SECRET` | server | Secret for sign-in tokens |
| `TAKEWHALE_S3_ACCESS_KEY_ID`, `TAKEWHALE_S3_SECRET_ACCESS_KEY` | server | S3 keys |
| `TAKEWHALE_ALLOW_INSECURE_BIND` | server | `1` allows a public address with sign-in off |
| `TAKEWHALE_METRICS_ADDR` | server | `host:port` for a Prometheus `/metrics` endpoint |
| `TAKEWHALE_MAX_PACK_JOBS` | server | Pack jobs at once. See [Limits on busy work](#limits-on-busy-work) |
| `TAKEWHALE_UPLOAD_MEMORY_MB` | server | Upload memory in MiB. See [Limits on busy work](#limits-on-busy-work) |
| `TAKEWHALE_GCS_DISABLE_PRESIGN` | server | Send GCS transfers through the server |

The full list, with every default, is in [env-knobs.md](env-knobs.md).
