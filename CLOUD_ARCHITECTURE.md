# Run the server with cloud storage

This page explains how to run `takewhale-server` with your files kept in a
cloud bucket. Read it when you set up a shared server for a team.

It covers the open-source server in this repository only. For every config
key, see [CONFIGURATION.md](CONFIGURATION.md).

## The deployment picture

The picture shows one team's setup. The server handles sign-in, history and
locks. Large data goes straight between each computer and the bucket.

```mermaid
flowchart LR
    APP["Desktop app or CLI"] -->|"push, pull, clone"| SRV["takewhale-server"]
    SRV --> DIR["Data folder"]
    SRV --> BKT["Storage bucket"]
    APP -.->|"signed links, when allowed"| BKT
    SRV --> MET["Metrics, optional"]
```

- **Data folder:** holds repositories, users, access rules and locks.
- **Storage bucket:** holds the chunks and packs. It can also be a local
  folder.
- **Signed links:** the server gives the client a short-lived link. The client
  then uploads or downloads straight from the bucket.

## One server per data folder

You run one `takewhale-server` for each data folder. The server locks its
data folder (`repos_dir`) and its sign-in folder (`auth_store_dir`) at start.
A second server on the same folders refuses to start.

This matters because users, access rules, locks and sign-out state live inside
each server process. Two servers on one folder would overwrite each other
without an error.

To serve more repositories, run more servers. Give each one its own data folder
and send each repository to one server.

> **Warning:** `TAKEWHALE_ALLOW_MULTI_INSTANCE=1` turns the refusal into a
> warning. It does not make sharing a folder safe.

Several servers sharing one data folder or one set of users is not supported.

## Storage services

Each repository picks its storage in the `[storage]` part of its config.

| Service | `backend` value | Where the keys come from |
|---------|-----------------|--------------------------|
| Local folder | `filesystem` | No keys needed. |
| AWS S3 | `s3` | On the server: `TAKEWHALE_S3_ACCESS_KEY_ID` and `TAKEWHALE_S3_SECRET_ACCESS_KEY` first, then the config file. |
| MinIO and other S3-compatible services | `s3`, with `endpoint` set | Same as AWS S3. |
| Azure Blob Storage | `azure` | The config file only: account key, connection string, SAS token or the local emulator. |
| Google Cloud Storage | `gcs` | A service-account file (`credentials_path`), or Application Default Credentials. |

Things to know:

- Standard AWS variables such as `AWS_ACCESS_KEY_ID` are not read.
- Azure sign-in with a managed identity is not supported.
- The config schema has a `multi` backend. It is not implemented. A repository
  that uses it fails to open.
- Storage tiers such as cold or archive are set in your bucket's own rules.
  Takewhale has no tiering of its own.

### Signed links for each service

| Service | Signed links |
|---------|--------------|
| AWS S3, MinIO, S3-compatible | Yes |
| Azure Blob Storage | Yes |
| Google Cloud Storage | Yes, when the credentials can sign. Otherwise the server stops with an error. Set `TAKEWHALE_GCS_DISABLE_PRESIGN` to send all transfers through the server instead. |

When a link is not available, the client sends the data through the server.

## How a push and a pull move data

The picture shows a push. A pull works the same way in reverse.

```mermaid
sequenceDiagram
    participant C as Client
    participant S as Server
    participant B as Bucket
    C->>S: Which chunks are missing?
    S-->>C: The missing list
    C->>S: Ask for upload links
    S-->>C: Signed links
    C->>B: Upload packs
    C->>S: Update the branch
```

1. The client asks which chunks the server does not have yet
   (`/{repo}/chunks/check`).
2. The client bundles the missing chunks into packs. A pack holds up to 1,024
   chunks and up to 64 MiB.
3. The server gives signed upload links (`/{repo}/packs/upload-urls`). Large
   packs use multipart upload.
4. The client uploads the packs, then the server updates the branch
   (`/{repo}/refs/update`).

On a pull, the client reads only the parts of each pack it needs, with range
requests.

## Checks after upload

The server makes sure a pushed pack arrived whole. Where the storage service
already confirmed a checksum at upload, the server skips reading the pack back.

| Service | Checksum used | Read-back after push |
|---------|---------------|----------------------|
| AWS S3 | Full-object CRC64NVME | Skipped |
| Google Cloud Storage | crc32c, compared with the client's value | Skipped when it matches |
| Azure Blob Storage | None that can be used | Always runs |
| MinIO and other S3-compatible | Off unless `TAKEWHALE_S3_ATTEST` turns it on | Always runs |

Every chunk is still checked against its hash each time it is read. A skipped
read-back never lets bad data through.

- `TAKEWHALE_PACK_ATTEST_SKIP_READBACK=0` always reads packs back.
- `TAKEWHALE_PACK_SCRUB_INTERVAL_SECS` sets how often the server checks one
  confirmed pack in the background.

## Security

| Part | What Takewhale uses |
|------|---------------------|
| Encryption at rest | AES-256-GCM on your computer, before upload. Turn it on per repository with `takewhale key init`. |
| Repository keys on the server | Kept only when `[encryption]` is enabled, wrapped by the server's master key file. |
| Connection | TLS through rustls, when `enable_tls = true`. |
| Sign-in | Passwords (bcrypt), sign-in tokens (JWT) and API keys. |
| Too many requests | Optional rate limit (`enable_rate_limiting`). |
| Too much load | `503` with `Retry-After` when pack jobs or upload memory are full. |
| Failed sign-ins | The account locks after 5 failures in a row, for 15 minutes. |

> **Warning:** The server refuses to listen on a non-local address while
> sign-in is off. Turn on `enable_auth` for any shared server.

## Server settings

The server reads `takewhale-server.toml`. Command flags override it.

```toml
# takewhale-server.toml
port = 3000
host = "0.0.0.0"
repos_dir = "/var/lib/takewhale/repos"
enable_auth = true

enable_tls = true
tls_port = 3443
tls_cert_path = "/certs/server.crt"
tls_key_path = "/certs/server.key"
```

| Flag | What it does | Default |
|------|--------------|---------|
| `--config <FILE>` | Config file to read | `takewhale-server.toml` |
| `--port <PORT>` | Port to listen on | `3000` |
| `--host <HOST>` | Address to listen on | `127.0.0.1` |
| `--data-dir <DIR>` | Folder for repositories | `./repos` |

Run `takewhale-server init` to write the file and create the first admin.
Run `takewhale-server storage-test` to check your storage keys.

### Environment variables for the server

| Variable | What it does |
|----------|--------------|
| `TAKEWHALE_JWT_SECRET` | Secret for sign-in tokens. Wins over `jwt_secret` in the file. |
| `TAKEWHALE_S3_ACCESS_KEY_ID` | S3 access key. |
| `TAKEWHALE_S3_SECRET_ACCESS_KEY` | S3 secret key. |
| `TAKEWHALE_METRICS_ADDR` | `host:port` for the metrics page. |
| `TAKEWHALE_MAX_PACK_JOBS` | Pack jobs at once. Default: the CPU count, at least 4. |
| `TAKEWHALE_UPLOAD_MEMORY_MB` | Memory for upload bodies. Default: a quarter of the machine's memory, at most 2048. |
| `GOOGLE_APPLICATION_CREDENTIALS` | Service-account file for Google Cloud Storage. |

The full list is in [env-knobs.md](env-knobs.md).

## Run the server in Docker

The image holds both `takewhale` and `takewhale-server`. It runs `takewhale`
by default, so set the entry point to the server.

```yaml
services:
  takewhale:
    image: ghcr.io/winnyboy5/takewhale-core:0.9.0-rc.1
    entrypoint: ["takewhale-server"]
    command: ["--config", "/etc/takewhale/takewhale-server.toml",
              "--host", "0.0.0.0", "--data-dir", "/data"]
    ports:
      - "3000:3000"
      - "9090:9090"
    environment:
      TAKEWHALE_JWT_SECRET: "replace-with-a-long-random-secret"
      TAKEWHALE_METRICS_ADDR: "0.0.0.0:9090"
    volumes:
      - ./config:/etc/takewhale
      - takewhale-data:/data

volumes:
  takewhale-data:
```

Put a `takewhale-server.toml` with `enable_auth = true` in `./config`.

## Monitoring

Set `TAKEWHALE_METRICS_ADDR` to start a Prometheus page at `/metrics` on that
address. It is off by default.

The server records these metrics:

| Metric | Type | What it counts |
|--------|------|----------------|
| `takewhale_operation_total` | Counter | Finished operations |
| `takewhale_operation_duration_seconds` | Histogram | How long operations take |

`/health` and `/healthz` answer on the main port, for load balancer checks.

## Backups

Takewhale does not copy data between buckets or regions. Use your storage
service's own versioning, replication or backups. Back up the data folder too,
because it holds users, access rules and locks.

## Tune speed and memory

Most settings are environment variables. The ones that matter most for cloud
storage:

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_UPLOAD_CONCURRENCY` | `32` | Chunk uploads at once from the client |
| `TAKEWHALE_PACK_UPLOAD_CONCURRENCY` | `8` | Pack uploads at once from the client |
| `TAKEWHALE_PACK_WORKERS` | `8` | Server writes at once while unpacking a push |
| `TAKEWHALE_CONTROL_READ_TIMEOUT_SECS` | `300` | Seconds with no bytes before a request fails |

See [env-knobs.md](env-knobs.md) for every variable.
