# Environment Variables

This page lists the environment variables that Takewhale reads.
Use them to set your identity in scripts, sign in from a build machine, or tune speed and memory.

An environment variable wins over `config.toml` when both set the same thing.
This page covers the variables most people need.
The full list, with the release that added each one, is [`env-knobs.md`](https://github.com/winnyboy5/takewhale-core/blob/main/env-knobs.md) at the repository root.

## Which setting wins

The diagram shows the order Takewhale uses. The first match wins.

```mermaid
flowchart LR
    A["Command-line flag"] --> B["Environment variable"]
    B --> C["Repository config"]
    C --> D["~/.takewhaleconfig<br/>(author only)"]
    D --> E["Built-in default"]
```

## Everyday variables

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_AUTHOR_NAME` | Your name on each saved version | not set |
| `TAKEWHALE_AUTHOR_EMAIL` | Your email on each saved version | not set |
| `TAKEWHALE_TOKEN` | Bearer token sent to the server. Wins over every other credential. | not set |
| `TAKEWHALE_API_KEY` | API key sent as `X-API-Key`. Used only when `TAKEWHALE_TOKEN` is not set. | not set |
| `TAKEWHALE_NO_KEYRING` | Any value turns off the system keychain for credentials | not set |
| `TAKEWHALE_REPO` | Repository folder to use. `-C <path>` sets it for you. | not set |
| `TAKEWHALE_REPO_NAMESPACE` | Folder name for this repository inside shared storage | `repo_namespace` in config, else the folder name |

`commit --author "Name <email>"` wins over the two author variables.
See [Authentication](./authentication.md#how-the-client-finds-your-credential) for the full credential order.

## Logs

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_LOG` | Log filter for the `takewhale` command, for example `debug`. Wins over `RUST_LOG`. Logs go to stderr. | not set (quiet) |
| `RUST_LOG` | Log filter for `takewhale-server` | `takewhale_server=debug,tower_http=debug,takewhale_storage=warn` |
| `TAKEWHALE_LOG_FORMAT` | Log format: `full`, `pretty`, `compact` or `json`. The `--log-format` flag wins over it. | `full` (server), `pretty` (command line) |

> **Tip:** When a command seems stuck, run it again with `TAKEWHALE_LOG=debug` first.

```bash
TAKEWHALE_LOG=debug takewhale push
TAKEWHALE_LOG_FORMAT=json takewhale add file.psd
```

## Storage credentials

Most storage credentials come from `.takewhale/config.toml`, not from the environment.
Standard `AWS_*` and `AZURE_STORAGE_*` variables are not read.

| Backend | Where the credential comes from |
|---------|---------------------------------|
| `s3` | `access_key_id` and `secret_access_key` in `[storage]`. On `takewhale-server`, `TAKEWHALE_S3_ACCESS_KEY_ID` and `TAKEWHALE_S3_SECRET_ACCESS_KEY` win. |
| `azure` | The `auth` table in `[storage]` only |
| `gcs` | `credentials_path` in `[storage]`, else Application Default Credentials, which read `GOOGLE_APPLICATION_CREDENTIALS` |

See [Configuration](./config.md#storage-where-objects-are-kept) for the `[storage]` keys.

## Push, pull and clone

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_UPLOAD_CONCURRENCY` | Chunks sent at once on `push` | `32` |
| `TAKEWHALE_DOWNLOAD_CONCURRENCY` | Chunks fetched at once. Setting it makes both paths use the same number. | `32` per chunk, `24` for pack reads |
| `TAKEWHALE_HTTP_POOL_MAX` | Idle connections kept per server. Keep it at 128 or less on Windows. | `64` |
| `TAKEWHALE_CLONE_OVERLAP` | Write files while large files still download. `0` waits for the download. | `1` (on) |
| `TAKEWHALE_PUSH_PIPELINE` | Send several objects at once on `push`. `0` sends one at a time. | `1` (on) |
| `TAKEWHALE_PUSH_OBJECT_CONCURRENCY` | Objects sent at once when the push pipeline is on | `8` |
| `TAKEWHALE_PULL_PIPELINE` | Fetch manifests and chunks at the same time | `1` (on) |
| `TAKEWHALE_PULL_MANIFEST_CONCURRENCY` | Manifests fetched at once | `8` |
| `TAKEWHALE_FETCH_BRANCH_CONCURRENCY` | Branches fetched at once by `fetch --all` | `4` |
| `TAKEWHALE_PUSH_DEADLINE_SECS` | Longest time a `push` may go without sending any data; a slow push that keeps sending is not stopped | `600` |
| `TAKEWHALE_PULL_DEADLINE_SECS` | Longest time a `pull`, `fetch` or `clone` may go without receiving any data; a slow download that keeps receiving is not stopped | `600` |
| `TAKEWHALE_DOWNLOAD_DIRECT_DISABLE` | `1` sends all downloads through the server instead of straight from storage | `0` (off) |
| `TAKEWHALE_STRONG_VERIFY` | `1` re-hashes every pushed chunk after the transfer | `0` (off) |

### Timeouts and retries

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_CONNECT_TIMEOUT_SECS` | Time allowed to connect to the server. `0` uses the system default. | `10` |
| `TAKEWHALE_CONTROL_READ_TIMEOUT_SECS` | Time with no bytes before a small request fails. `0` turns it off. | `300` |
| `TAKEWHALE_DATA_READ_TIMEOUT_SECS` | Time with no bytes before a data transfer fails. A slow but moving transfer is fine. | `300` |
| `TAKEWHALE_SHORT_REQUEST_DEADLINE_SECS` | Time a small request gets to answer before a fresh retry. `0` turns it off. | `30` |
| `TAKEWHALE_SHORT_REQUEST_ATTEMPTS` | Fresh retries for a small request before a last, unlimited try | `6` |
| `TAKEWHALE_RETRY_BUDGET_SECS` | Total time to keep retrying one pack upload or safe request. `0` turns it off. | `120` |
| `TAKEWHALE_CHUNK_GET_SEND_RETRIES` | Retries for a chunk download that never connected | `8` |
| `TAKEWHALE_RATE_LIMIT_RETRIES` | Retries after a `429` answer | `10` |
| `TAKEWHALE_RATE_LIMIT_MAX_WAIT_SECS` | Longest wait after one `429`, whatever `Retry-After` says | `60` |

## Add and chunking

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_HASH_PARALLEL` | Hash large files on several threads. `0` hashes on one. | `1` (on) |
| `TAKEWHALE_ADD_MAX_INFLIGHT_BYTES` | Bytes of files processed at once by `add` | `536870912` (512 MiB) |
| `TAKEWHALE_ADD_INFLIGHT_MB` | MiB of chunks waiting to be written, per file | `128` |
| `TAKEWHALE_ADD_COMPRESS_CONCURRENCY` | Large chunks compressed at once, across all files | CPU cores, from 2 to 16 |
| `TAKEWHALE_CHUNK_WRITE_CONCURRENCY` | Threads that write chunks during `add` | CPU cores, from 2 to 16 |
| `TAKEWHALE_CHUNK_CACHE_BYTES` | Chunks kept in memory so a similar chunk can be stored as a difference | `134217728` (128 MiB) |
| `TAKEWHALE_ODB_CACHE_MB` | MiB of objects kept in memory | `512` |
| `TAKEWHALE_CDC_SEED` | Seed for chunk boundaries. Wins over `cdc_seed` in config. | `cdc_seed` in config |
| `TAKEWHALE_CONTAINER_CHUNK_CAP_MB` | Files over this size skip the format-aware chunkers. `0` removes the cap. Does not apply to MP4 and MOV. | `100` |
| `TAKEWHALE_VIDEO_CHUNKER` | `cdc` or `0` turns off frame-aligned chunking for MP4, MOV, M4V, M4A and 3GP | frame-aligned |
| `TAKEWHALE_STREAM_CUTS` | Cut PDF, AI, FIG, Sketch, XD and IDML files at their inner streams. `0` turns it off. | `1` (on) |
| `TAKEWHALE_CHUNK_BLEND`, `TAKEWHALE_CHUNK_STL`, `TAKEWHALE_CHUNK_PLY` | Format-aware chunking for each type. `0` turns one off. | `1` (on) |
| `TAKEWHALE_CHUNK_FBX` | `1` turns on format-aware FBX chunking. It is off because it measured worse. | off |
| `TAKEWHALE_AUDIO_TIER` | Smaller chunks for MP3 and OGG. `0` turns it off. | `1` (on) |
| `TAKEWHALE_CODEC_DETECT` | Detect the codec inside video files to choose compression. `0` turns it off. | `1` (on) |
| `TAKEWHALE_TENSOR_DELTA` | `1` stores `.safetensors` versions as byte-plane differences. Experimental. | off |
| `TAKEWHALE_PHASH` | Image fingerprints to find similar images. `0` turns it off. | `1` (on) |
| `TAKEWHALE_PHASH_MAX_MB` | Largest image, in MiB, that gets a fingerprint | `64` |
| `TAKEWHALE_CHECKOUT_PARALLELISM` | Threads that write files on checkout. `1` writes one at a time. | CPU cores, at most 8 |
| `TAKEWHALE_STAT_CACHE` | `0` makes `status` re-hash every file each time | `1` (on) |
| `TAKEWHALE_MEDIA_META` | Show `media:` lines in `status`. `0` hides them. | `1` (on) |

## Packs

A pack bundles many chunks into one stored file.

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_CLOUD_PACKS` | Send chunks in packs. `0` sends them one by one. | `1` (on) |
| `TAKEWHALE_PACK_BYTES` | Largest pack, in bytes | `67108864` (64 MiB) |
| `TAKEWHALE_PACK_CHUNKS` | Most chunks in one pack | `1024` |
| `TAKEWHALE_METADATA_PACK_BYTES` | Most object content in one pack of versions, folder lists and small files that `push` sends, in bytes. A larger object goes in a pack of its own. Keep it below 2 GiB: the server refuses larger requests | `1073741824` (1 GiB) |
| `TAKEWHALE_PACK_UPLOAD_CONCURRENCY` | Packs uploaded at once | `8` |
| `TAKEWHALE_PACK_BUILDER_CONCURRENCY` | Packs built at once | `2` |
| `TAKEWHALE_REPACK_CHUNKS` | `gc --repack` bundles loose chunks into packs. `0` turns it off. | `1` (on) |

## Cloud storage

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_STAGED_UPLOAD` | Use multipart upload for large chunks. `0` uses single uploads. | `1` (on) |
| `TAKEWHALE_MPU_THRESHOLD_BYTES` | Smallest chunk that uses multipart upload | `16777216` (16 MiB) |
| `TAKEWHALE_MPU_PART_SIZE` | Part size for S3 multipart upload, from 5 MiB to 5 GiB | worked out from the size |
| `TAKEWHALE_AZURE_PUT_BLOCK_CONCURRENCY` | Blocks uploaded at once per Azure file | `8` |
| `TAKEWHALE_GCS_DISABLE_PRESIGN` | Any value sends all GCS transfers through the server | not set |
| `TAKEWHALE_GCS_UPLOAD_CONCURRENCY` | GCS uploads at once through the server | `4` |

## Server (`takewhale-server`)

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_JWT_SECRET` | Secret that signs tokens. Wins over `jwt_secret` in the server config. | not set |
| `TAKEWHALE_ADMIN_PASSWORD` | Password for the first admin made by `takewhale-server init` | not set |
| `TAKEWHALE_ALLOW_INSECURE_BIND` | `1` lets a server with sign-in off listen on the network | `0` (off) |
| `TAKEWHALE_GRANTS_ENFORCE` | When repository grants apply: unset, `strict` or `0` | not set (per repository) |
| `TAKEWHALE_AUTH_PERSIST` | `0` keeps accounts in memory only | `1` (on) |
| `TAKEWHALE_LOCKS_ENFORCE` | Refuse a push that changes a file someone else locked. `0` turns it off. | `1` (on) |
| `TAKEWHALE_MAX_PACK_JOBS` | Pack downloads and uploads run at once. More get `503` with `Retry-After`. | CPU count, at least 4 |
| `TAKEWHALE_UPLOAD_MEMORY_MB` | MiB of upload bodies held at once. Whole-file browse downloads have a second budget of the same size. More get `503` with `Retry-After`. | 2048, or a quarter of memory if less |
| `TAKEWHALE_PACK_WORKERS` | Writes at once while the server unpacks a push | `8` |
| `TAKEWHALE_S3_ACCESS_KEY_ID`, `TAKEWHALE_S3_SECRET_ACCESS_KEY` | S3 keys for served repositories. They win over the config file. | not set |
| `TAKEWHALE_METRICS_ADDR` | `host:port` for the metrics endpoint | not set (no metrics) |
| `TAKEWHALE_STARTUP_PROBE` | Check repository health at start. `0` skips it. | `1` (on) |
| `TAKEWHALE_MAX_LOGIN_FAILURES` | Failed logins in a row before an account is locked | `5` |
| `TAKEWHALE_LOGIN_LOCKOUT_SECS` | How long a lockout lasts | `900` |

## Clean-up (gc)

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_NO_AUTO_GC` | Any value turns off automatic clean-up for this command | not set |
| `TAKEWHALE_GC_GRACE_SECS` | `gc` keeps unused objects newer than this. `0` turns it off. | `3600` |
| `TAKEWHALE_GC_REFLOG_HORIZON_DAYS` | History log entries older than this no longer keep objects alive | `90` |
| `TAKEWHALE_REFLOG_MAX` | Most history log entries kept per branch | `1000` |

## Tag signing

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_SIGN` | `1` signs annotated tags with an SSH key | `0` (off) |
| `TAKEWHALE_SIGN_KEY` | SSH key used to sign and check tags | `~/.ssh/id_ed25519` |

## Variables that do nothing

These names appeared in older docs. They are no longer read by any code:
`TAKEWHALE_APP_*`, `TAKEWHALE_LOG_LEVEL`, `TAKEWHALE_METRICS_ENABLED`, `TAKEWHALE_METRICS_PORT`, `TAKEWHALE_COMPRESSION_ENABLED`, `TAKEWHALE_COMPRESSION_LEVEL`, `TAKEWHALE_MAX_CONCURRENCY`, `TAKEWHALE_BUFFER_SIZE`, `TAKEWHALE_HTTPS_ENABLED`, `TAKEWHALE_AUTH_ENABLED`, `RUST_LOG_FORMAT` and `GCS_EMULATOR_HOST`.

Set the matching key in `takewhale-server.toml` instead.

## See also

- [Configuration Reference](./config.md)
- [Storage Backend Configuration](../guides/storage-config.md)
- [Development Setup](../contributing/development.md) — variables for running the test suite
