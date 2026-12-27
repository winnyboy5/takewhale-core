# Storage Backend Configuration

This page shows how to choose where a repository keeps its data: on disk or in a cloud bucket.
Use it when you set up a server, or when a repository should store its data in the cloud.

A **storage backend** is the place where Takewhale keeps the stored versions of your files.

## Where the setting lives

Each repository has its own storage setting. It is the `[storage]` section in that repository's `.takewhale/config.toml`.
The diagram shows the four backends.

```mermaid
flowchart LR
    R["Repository config: [storage]"] --> F["filesystem (default)"]
    R --> S["s3: Amazon S3 or MinIO"]
    R --> A["azure: Azure Blob"]
    R --> G["gcs: Google Cloud"]
```

On a server, each hosted repository is a folder in the server's `repos_dir`. The server reads that repository's own `[storage]` section.
The server file `takewhale-server.toml` has no `[storage]` section. It can have a `[default_storage]` section. That is used for new repositories created through the admin API.

For every key, see the [Configuration Reference](../reference/config.md).

## Local folder (default)

You need to set nothing. `takewhale init` writes this:

```toml
[storage]
backend = "filesystem"
base_path = ".takewhale/objects"
create_dirs = true
sync = false
file_permissions = "0644"
```

`create_dirs`, `sync` and `file_permissions` are accepted, but the filesystem backend does not read them today.
It always creates missing folders, and it always flushes each write to disk before it finishes.

## Amazon S3

```toml
[storage]
backend = "s3"
bucket = "my-media-bucket"
region = "us-east-1"
prefix = "repos/my-project"
access_key_id = "AKIAIOSFODNN7EXAMPLE"
secret_access_key = "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY"
```

Without `endpoint`, Takewhale talks to `https://s3.<region>.amazonaws.com`.

Where the keys come from:

- The `takewhale` command reads the keys from this file only.
- `takewhale-server` also reads `TAKEWHALE_S3_ACCESS_KEY_ID` and `TAKEWHALE_S3_SECRET_ACCESS_KEY`. These win over the file and keep the secret out of it.
- `AWS_ACCESS_KEY_ID`, `AWS_SECRET_ACCESS_KEY` and `AWS_SESSION_TOKEN` are not read. There is no IAM role or instance profile support.

> **Warning:** This file holds a secret. Keep it out of version control and limit who can read it.

## MinIO and other S3-compatible services

Use the `s3` backend and add an `endpoint`:

```toml
[storage]
backend = "s3"
bucket = "my-media-bucket"
region = "us-east-1"
prefix = ""
access_key_id = "minioadmin"
secret_access_key = "minioadmin"
endpoint = "http://localhost:9000"
```

The bucket must already exist. Takewhale never creates one. With the MinIO client:

```bash
mc alias set local http://localhost:9000 minioadmin minioadmin
mc mb local/my-media-bucket
```

## Azure Blob Storage

```toml
[storage]
backend = "azure"
container = "media-container"
prefix = ""
auth = { type = "account_key", account_name = "mystorageaccount", account_key = "..." }
```

The `auth` block holds exactly one way to sign in. Pick it with `type`:

| `type` | Fields |
|---|---|
| `account_key` | `account_name`, `account_key` |
| `connection_string` | `value` |
| `sas` | `account_name`, `token` |
| `emulator` | none. For the local Azurite emulator |

```toml
auth = { type = "connection_string", value = "DefaultEndpointsProtocol=https;AccountName=mystorageaccount;AccountKey=base64key==;EndpointSuffix=core.windows.net" }
```

The `AZURE_STORAGE_*` environment variables are not read.
An older flat form, with `account_name` and `account_key` directly under `[storage]`, is converted the first time the repository opens.

## Google Cloud Storage

```toml
[storage]
backend = "gcs"
bucket = "my-gcs-bucket"
project_id = "my-gcp-project"
prefix = ""
```

To use a service account file, set `credentials_path`. Leave it out to use Application Default Credentials.
These read `GOOGLE_APPLICATION_CREDENTIALS`:

```bash
export GOOGLE_APPLICATION_CREDENTIALS=/path/to/service-account.json
```

There is no supported setting for a local GCS emulator.

## Test the keys before you use them

`takewhale-server storage-test` writes, reads and deletes a small test object:

```bash
takewhale-server storage-test --help
```

The desktop app's **Test connection** button does the same.

## Tune transfer speed

These `[performance]` keys control parallel transfers:

```toml
[performance]
upload_concurrency = 32     # chunks uploaded at once during push
download_concurrency = 32   # chunks downloaded at once (pack reads use 24)
pack_workers = 8            # server-side pack-write workers
```

Set them with `takewhale config set performance.<name> <n>`.
Each one has an environment variable: `TAKEWHALE_UPLOAD_CONCURRENCY`, `TAKEWHALE_DOWNLOAD_CONCURRENCY` and `TAKEWHALE_PACK_WORKERS`.
If both are set, the environment variable wins.

`max_concurrency`, `[performance.connection_pool]` and `[performance.timeouts]` were removed in 0.4.0. They are ignored.

## Related pages

- [Configuration Reference](../reference/config.md)
- [Environment Variables](../reference/environment.md)
- [Architecture: Storage Backends](../architecture/storage-backends.md)
- [Large File Optimization](../advanced/large-files.md)
