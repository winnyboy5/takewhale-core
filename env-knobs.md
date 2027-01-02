# Environment variables

This page lists every `TAKEWHALE_*` environment variable that Takewhale reads.
You need it when you want to tune speed or memory, debug a problem, or run
Takewhale in a script or on a server.

Most people never set any of these. The defaults are chosen to be safe.

## How a value is chosen

Some settings can come from more than one place. The picture shows the order.
The first place that has a value wins.

```mermaid
flowchart LR
    F["Command flag"] --> E["Environment variable"]
    E --> C["Config file"]
    C --> D["Built-in default"]
```

- Most variables on this page have no flag and no config key. For them, the
  variable wins, and the default is used when it is not set.
- Where a flag or config key also exists, the row says so.

## Set a variable

You set a variable for one command, or for a whole shell session.

```bash
# One command only
TAKEWHALE_LOG=debug takewhale status

# The whole session
export TAKEWHALE_UPLOAD_CONCURRENCY=16
takewhale push
```

On Windows PowerShell, use `$env:TAKEWHALE_LOG = "debug"`.

## Rules for values

- **On/off values:** `1` means on and `0` means off. Unset means the default.
- **"Any value":** some rows say "any value". Then setting the variable at all
  turns it on, even to `0`.
- **Bad values:** most number variables fall back to the default when the
  value is not a number or is `0`. A row says so when this is different.
- **When it is read:** a variable is read when the program starts. Restart the
  server after you change one.

## Server load limits

These two protect a shared server from running out of CPU or memory. When a
limit is full, the server answers `503` with `Retry-After`. The client waits
and tries again.

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_MAX_PACK_JOBS` | the CPU count, at least 4 | How many pack jobs run at once. A pack job builds or unpacks a pack for `GET` or `POST /objects/pack`. |
| `TAKEWHALE_UPLOAD_MEMORY_MB` | a quarter of the machine's memory, at most 2048 | Total MiB of upload bodies the server holds in memory at once. Counted from `Content-Length` before any byte is read. |

> **Tip:** On Linux the memory size comes from `MemTotal` in `/proc/meminfo`.
> If it cannot be read, the default is 2048.

## Save files: add, chunks and differences

These change how `takewhale add` splits, compresses and stores files.

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_ADD_MAX_INFLIGHT_BYTES` | `536870912` (512 MiB) | Memory budget for all files processed at once by `add`. |
| `TAKEWHALE_ADD_INFLIGHT_MB` | `128` | Memory budget, in MiB, for chunks of one file waiting to be written. Slow storage then slows the reader instead of using more memory. |
| `TAKEWHALE_ADD_COMPRESS_CONCURRENCY` | CPU cores, from 2 to 16 | How many large chunks `add` compresses at once, shared by all files. |
| `TAKEWHALE_ADD_COMPRESS_BLOCKING` | `1` (on) | Compresses large chunks on a separate thread pool. `0` compresses them inline. |
| `TAKEWHALE_ADD_COMPRESS_BLOCKING_THRESHOLD` | `262144` (256 KiB) | Chunk size above which that thread pool is used. |
| `TAKEWHALE_HASH_PARALLEL` | `1` (on) | Hashes files of 5 MiB or more in parallel. `0` hashes one part at a time. |
| `TAKEWHALE_CHUNK_WRITE_CONCURRENCY` | CPU count, from 2 to 16 | Threads that write chunks during `add`. There is no config key for this. |
| `TAKEWHALE_CHUNK_CACHE_BYTES` | `134217728` (128 MiB) | Memory for recent chunks, so a similar chunk can be stored as a difference. Smaller saves memory but can store more data. |
| `TAKEWHALE_CDC_SEED` | the repository's `cdc_seed` setting | Seeds where chunk borders fall. `0` uses the old unseeded borders. |
| `TAKEWHALE_CODEC_DETECT` | `1` (on) | Detects each chunk's file type to pick its compression. `0` treats every chunk as unknown. |
| `TAKEWHALE_DELTA_ENABLED` | unset (differences on) | `0` or `false` stops `add` storing chunks as differences. Same as `add --no-delta`. `push` reads it too when it re-chunks old versions. |
| `TAKEWHALE_DELTA_LEVEL` | `9` | Compression level for differences. Valid from 1 to 22. A number outside that range logs a warning and uses 9. A value that is not a number uses 9 without a warning. It was 19 before 0.9.1: 19 stores less (about 1 % in a 9.7 GB import, 4 to 9 % for a 357 MB PSD with its versions) but takes about half as long again and more memory (#239). Pieces over 3 MiB get a window that covers the whole piece at any level, and below level 12 a 2^22 hash table (2^23 over 6 MiB, and at levels 10 and 11), so they keep their savings (#239). |
| `TAKEWHALE_SIMILARITY_SEED_MAX_CHUNKS` | `256` | Most chunks scanned when looking for a similar chunk. |
| `TAKEWHALE_PHASH` | `1` (on) | Computes an image fingerprint to find similar images. `0` turns off image differences. |
| `TAKEWHALE_PHASH_MAX_MB` | `64` | Images larger than this many MiB get no fingerprint. |
| `TAKEWHALE_TENSOR_DELTA` | `0` (off) | `1` stores new `.safetensors` versions as byte differences from the last one. Experimental. Builds older than 0.6.0-rc.1 cannot read them. |
| `TAKEWHALE_VIDEO_CHUNKER` | frame-aligned | Chunker for MP4, MOV, M4V, M4A and 3GP. By default chunks follow video frames. `cdc` or `0` uses plain chunking. |
| `TAKEWHALE_CONTAINER_CHUNK_CAP_MB` | `100` | Files larger than this many MiB skip format-aware chunking and use plain chunking. `0` removes the cap. Does not apply to MP4, MOV, M4V, M4A or 3GP. |
| `TAKEWHALE_STREAM_CUTS` | `1` (on) | Cuts chunks at internal borders of PDF, Illustrator, Figma, Sketch, XD and IDML files. `0` uses plain chunking. |
| `TAKEWHALE_CHUNK_BLEND` | `1` (on) | Format-aware chunking for Blender `.blend` files. `0` turns it off. |
| `TAKEWHALE_CHUNK_STL` | `1` (on) | Format-aware chunking for STL files. `0` turns it off. |
| `TAKEWHALE_CHUNK_PLY` | `1` (on) | Format-aware chunking for PLY files. `0` turns it off. |
| `TAKEWHALE_CHUNK_FBX` | `0` (off) | `1` turns on format-aware chunking for FBX files. Off because it stored more than plain chunking in tests. |
| `TAKEWHALE_AUDIO_TIER` | `1` (on) | Audio-aware chunking. `0` uses plain chunking. |

## Check out files and see status

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_CHECKOUT_PARALLELISM` | CPU count, at most 8 | Threads that write files during checkout. `1` writes one file at a time. |
| `TAKEWHALE_CHECKOUT_READAHEAD_BYTES` | `16777216` (16 MiB) | How much of each file is read ahead during checkout. |
| `TAKEWHALE_ODB_CACHE_MB` | `512` | Size, in MiB, of the in-memory object cache. |
| `TAKEWHALE_STAT_CACHE` | `1` (on) | `status` skips files whose size, time and identity did not change. `0` re-hashes every tracked file. |
| `TAKEWHALE_MEDIA_META` | `1` (on) | Shows `media: …` lines in `status` for media files. `0` hides them. |
| `TAKEWHALE_REFLOG_MAX` | `1000` | Most history-log entries kept per branch. |

## Push: send versions to a server

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_UPLOAD_CONCURRENCY` | `32` | Most chunk and difference uploads at once. A push plans all its large files together and sends each chunk once. |
| `TAKEWHALE_STAGED_UPLOAD` | `1` (on) | Uses multipart upload for large chunks on S3 and MinIO. `0` sends each chunk in one request. |
| `TAKEWHALE_MPU_THRESHOLD_BYTES` | `16777216` (16 MiB) | Smallest chunk or pack that uses multipart upload. |
| `TAKEWHALE_MPU_PART_SIZE` | worked out from the size, between 5 MiB and 5 GiB | Part size for multipart upload. Values outside 5 MiB to 5 GiB are ignored. |
| `TAKEWHALE_STRONG_VERIFY` | `0` (off) | `1` re-hashes every pushed chunk after upload. `push --repair` always does this. |
| `TAKEWHALE_PUSH_DEADLINE_SECS` | `600` | Longest time a push may go without sending any data, in seconds. A slow push that keeps sending is not stopped. |
| `TAKEWHALE_PRESIGN_BATCH` | `512` | Chunk IDs per request when asking the server for upload links. |

## Pull, fetch and clone: get versions from a server

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_DOWNLOAD_CONCURRENCY` | `32` per chunk, `24` for packs | Most chunk downloads at once. Setting it makes both paths use your value. |
| `TAKEWHALE_PULL_PIPELINE` | `1` (on) | Fetches file lists and chunks at the same time. |
| `TAKEWHALE_PULL_MANIFEST_CONCURRENCY` | `8` | File lists fetched at once when the pipeline is on. |
| `TAKEWHALE_FETCH_BRANCH_CONCURRENCY` | `4` | Branches fetched at once. |
| `TAKEWHALE_FETCH_DOWNLOAD_CONCURRENCY` | download concurrency shared across branches | Chunk downloads at once for each branch in `fetch --all`. |
| `TAKEWHALE_CLONE_OVERLAP` | `1` (on) | Writes files while large media is still downloading. `0` waits for the download to finish. |
| `TAKEWHALE_STREAM_CHUNK_TO_DISK` | `1` (on) | Writes each downloaded chunk straight to disk instead of memory. |
| `TAKEWHALE_DECOMPRESS_BLOCKING` | `1` (on) | Decompresses large chunks on a separate thread pool. |
| `TAKEWHALE_DECOMPRESS_BLOCKING_THRESHOLD` | `262144` (256 KiB) | Chunk size above which that thread pool is used. |
| `TAKEWHALE_RANGE_PARALLEL` | `4` | Parallel range requests for one large chunk. Capped at 16. |
| `TAKEWHALE_RANGE_PARALLEL_THRESHOLD` | `4194304` (4 MiB) | Chunk size above which parallel range requests start. |
| `TAKEWHALE_DOWNLOAD_DIRECT_DISABLE` | `0` (off) | `1` sends every download through the server instead of straight from storage. |
| `TAKEWHALE_404_FALLBACK_DELAY_MS` | `500` | Wait, in ms, before using the server after a storage link answers 404. |
| `TAKEWHALE_PULL_DEADLINE_SECS` | `600` | Longest time a download may go without receiving any data, in seconds. A slow download that keeps receiving data is not stopped. The error names the phase. |
| `TAKEWHALE_BITMAP` | `1` (on) | Uses a bitmap index to find which objects to send. `0`, `false` or `off` walks history instead. |

## Network timeouts and retries

These decide how long the client waits and how often it tries again.

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_CONNECT_TIMEOUT_SECS` | `10` | Time to open a connection, in seconds. |
| `TAKEWHALE_CONTROL_READ_TIMEOUT_SECS` | `300` | Seconds with no bytes received before a server request fails. Each new byte resets it. |
| `TAKEWHALE_DATA_READ_TIMEOUT_SECS` | `300` | The same, for data transfers. `0` turns it off. |
| `TAKEWHALE_SHORT_REQUEST_DEADLINE_SECS` | `30` | Time a small request such as `GET /info/refs` gets to answer before it is retried. |
| `TAKEWHALE_SHORT_REQUEST_ATTEMPTS` | `6` | Tries a small request gets on a fresh connection before one last try. |
| `TAKEWHALE_RETRY_BUDGET_SECS` | `120` | Time spent retrying one pack upload or safe server request. |
| `TAKEWHALE_CHUNK_GET_SEND_RETRIES` | `8` | Retries for a chunk download whose request never got through. |
| `TAKEWHALE_RATE_LIMIT_RETRIES` | `10` | Retries after the server answers `429` (too many requests). |
| `TAKEWHALE_RATE_LIMIT_MAX_WAIT_SECS` | `60` | Longest wait after one `429`, even if the server asks for more. |
| `TAKEWHALE_HTTP_POOL_MAX` | `64` | Most idle connections kept open per host. On Windows keep it at 128 or less. |
| `TAKEWHALE_AUTH_TIMEOUT_SECS` | `60` | Timeout for `takewhale auth` requests. Connect is capped at 15 seconds. `0` means no timeout. |

## Cloud packs

A pack bundles many chunks into one stored file. This makes push and pull
faster on cloud storage.

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_CLOUD_PACKS` | `1` (on) | Uses packs for push and pull. `0` sends chunks one by one. |
| `TAKEWHALE_PACK_BYTES` | `67108864` (64 MiB) | Largest size of one pack. |
| `TAKEWHALE_PACK_CHUNKS` | `1024` | Most chunks in one pack. |
| `TAKEWHALE_METADATA_PACK_BYTES` | `1073741824` (1 GiB) | Most object content in one pack of versions, folder lists and small files that `push` sends to the server. A larger object goes in a pack of its own. The server refuses a request over 2 GiB. |
| `TAKEWHALE_PACK_BUILDER_CONCURRENCY` | `2` | Packs built at once on the client. |
| `TAKEWHALE_PACK_UPLOAD_CONCURRENCY` | `8` | Most packs uploaded at once from the client. Uploads also stay within 128 MiB of packs at once (a larger pack goes alone). |
| `TAKEWHALE_PACK_PROXY_BATCH` | `1` (on) | Fetches small chunks in batches through the server. `0` turns it off. |
| `TAKEWHALE_PACK_RANGE_COALESCE_MAX_GAP` | `1048576` (1 MiB) | Largest gap between chunks that are joined into one read. |
| `TAKEWHALE_PACK_RANGE_COALESCE_MAX_BYTES` | `8388608` (8 MiB) | Largest joined read from a pack. |
| `TAKEWHALE_PACK_RANGE_GET_RETRY_BUDGET_SECS` | `120` | Time spent retrying one pack read. After that, only that pack falls back to single chunks. |
| `TAKEWHALE_REPACK_CHUNKS` | `1` (on) | `gc --repack` bundles loose chunks into packs. |
| `TAKEWHALE_PACK_WORKERS` | `8` | Server writes at once while unpacking a pushed pack. Order: this variable, then `[performance] pack_workers`, then 8. |

## Storage services

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_REPO_NAMESPACE` | the repository's `repo_namespace`, else the folder name | Prefix for this repository's objects in shared storage. |
| `TAKEWHALE_S3_ACCESS_KEY_ID` | unset | Server S3 access key. Wins over `access_key_id` in the config. |
| `TAKEWHALE_S3_SECRET_ACCESS_KEY` | unset | Server S3 secret key. Wins over `secret_access_key` in the config. |
| `TAKEWHALE_S3_ATTEST` | on for `*.amazonaws.com`, off elsewhere | Upload checksum check by the provider. `0`, `off` or `false` turns it off. `1` or `on` turns it on. `crc32c` picks that checksum. |
| `TAKEWHALE_AWS_MAX_ATTEMPTS` | `5` | Retry attempts for AWS calls. |
| `TAKEWHALE_AWS_CONNECT_TIMEOUT_SECS` | `10` | Connect timeout for AWS calls. |
| `TAKEWHALE_AWS_POOL_IDLE_SECS` | `90` | Seconds an idle AWS connection stays open. |
| `TAKEWHALE_AWS_POOL_WARM` | `16` | Connections opened early at start. `0` turns it off. Experimental. |
| `TAKEWHALE_MINIO_MPU_CONCURRENCY` | `16` | MinIO multipart uploads at once. |
| `TAKEWHALE_MINIO_OP_CONCURRENCY` | `64` | MinIO operations at once. |
| `TAKEWHALE_AZURE_PUT_BLOCK_CONCURRENCY` | `8` | Azure block uploads at once for one file. |
| `TAKEWHALE_AZURE_IO_TIMEOUT_SECS` | `120` | Timeout for each Azure operation. |
| `TAKEWHALE_AZURE_DISABLE_MPU` | unset | Any value sends each pack to Azure in one request. Uses much more memory. For problem cases only. |
| `TAKEWHALE_GCS_UPLOAD_CONCURRENCY` | `4` | Google Cloud Storage uploads at once through the server. |
| `TAKEWHALE_GCS_IO_TIMEOUT_SECS` | `120` | Timeout for each Google Cloud Storage operation. |
| `TAKEWHALE_GCS_DISABLE_PRESIGN` | unset | Any value sends all Google Cloud Storage transfers through the server. Needed when the credentials cannot sign links. |
| `TAKEWHALE_GCS_DISABLE_MPU` | unset | Any value sends each pack to Google Cloud Storage in one request. Uses much more memory. For problem cases only. |
| `TAKEWHALE_STORAGE_STREAMING` | `1` (on) | Streams chunks from S3, MinIO and Azure instead of loading them whole. Local and Google Cloud Storage always load whole chunks. |

## Server: sign-in and access

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_JWT_SECRET` | the `jwt_secret` config value | Secret for signing sign-in tokens. Wins over the config, with a warning. |
| `TAKEWHALE_ADMIN_PASSWORD` | unset | Password for the first admin made by `takewhale-server init`. Needs `--admin-username` and `--admin-email`. Empty counts as unset. |
| `TAKEWHALE_BCRYPT_COST` | the bcrypt default cost | Work factor for password hashing, from 10 to 31. Lower it only in tests. |
| `TAKEWHALE_MAX_LOGIN_FAILURES` | `5` | Failed sign-ins in a row before the account is locked. |
| `TAKEWHALE_LOGIN_LOCKOUT_SECS` | `900` | How long a lock lasts, in seconds (15 minutes). |
| `TAKEWHALE_APIKEY_LAST_USED_RESOLUTION` | `300` | How often, in seconds, an API key's "last used" time is saved. `0` saves it every time. |
| `TAKEWHALE_AUTH_PERSIST` | `1` (on) | Saves users and access rules to disk. `0` keeps them in memory only. |
| `TAKEWHALE_GRANTS_ENFORCE` | unset (per repository) | Per-repository access rules. Unset: used where a repository has rules. `0`: off everywhere. `strict`: a repository with no rules denies everyone. |
| `TAKEWHALE_ALLOW_INSECURE_BIND` | `0` (off) | `1` lets a server with sign-in turned off listen on a non-local address. |

## Server: file locks

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_LOCKS_ENFORCE` | `1` (on) | Refuses a push that changes a file locked by someone else. `0` turns it off. |
| `TAKEWHALE_LOCKS_MAX_COMMITS` | `1000` | Most versions checked for locked files in one push. |

## Server: start-up, transfers and pack checks

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_STARTUP_PROBE` | `1` (on) | Checks the repositories and storage at start. `0` skips it. |
| `TAKEWHALE_STARTUP_PROBE_TIMEOUT_SECS` | `90` | Time the storage check at start may take. `0` or junk uses 90. |
| `TAKEWHALE_ALLOW_MULTI_INSTANCE` | unset (refuse to start) | `1` lets a second server use the same data folder, with a warning. Only for experts. |
| `TAKEWHALE_BATCH_GET_CONCURRENCY` | `4` | Batched chunk downloads the server handles at once, for all projects together. Clients are told this number and ask for no more at once. |
| `TAKEWHALE_BATCH_GET_WAIT_SECS` | `30` (at most `240`) | Longest a batched chunk download from a project that already has one in progress waits for a free slot before the server answers 503 with `Retry-After`; the client waits and asks again. A project with none in progress waits ten times as long (at most 240 s), so it gets the next free slot. A proxy in front of the server needs a read timeout above that wait. |
| `TAKEWHALE_DISABLE_BATCH_GET` | `0` (off) | `1` turns off batched chunk downloads. Clients then fetch one chunk at a time. |
| `TAKEWHALE_BFS_PARALLELISM` | `16` | Parallel width when the server walks history. |
| `TAKEWHALE_PRESIGN_CONCURRENCY` | `64` | Storage links the server makes at once. |
| `TAKEWHALE_CHECK_MANIFEST_PIECES` | `0` (off) | `1` makes the server refuse a large file's manifest (`424`, `pieces_missing`) unless it can read every chunk the manifest lists; storage errors answer `503` with `Retry-After`. Off until its cost on cloud storage is measured. |
| `TAKEWHALE_CHUNK_OPEN_RETRIES` | `2` | Times the server re-opens a chunk that failed to read, before it answers `503`. |
| `TAKEWHALE_UPLOAD_VERIFY_CONCURRENCY` | `32` | Chunk read-back checks at once when `verify_content_on_complete` is on. |
| `TAKEWHALE_REPAIR_EVICT_PACK_ENTRIES` | `1` (on) | During `push --repair`, drops stale pack entries for repaired objects. |
| `TAKEWHALE_PACK_VERIFY_CONCURRENCY` | `16` | Parallel reads inside one pack during its background check. |
| `TAKEWHALE_PACK_VERIFY_PACK_CONCURRENCY` | `1` | Packs checked at once. Raising it made checks slower in tests. |
| `TAKEWHALE_PACK_VERIFY_SPAN_BYTES` | `16777216` (16 MiB) | Largest single read during a pack check. |
| `TAKEWHALE_PACK_VERIFY_BUDGET_SECS` | `300` | Time one pack check may take. A pack that runs out is checked again later. |
| `TAKEWHALE_PACK_VERIFY_QUIET_SECS` | `5` | Seconds of no transfers before a pack check starts. |
| `TAKEWHALE_PACK_VERIFY_MAX_DEFER_SECS` | `900` | Longest a pack check can wait for quiet. `0` checks at once. |
| `TAKEWHALE_PACK_VERIFY_ASSUMED_MBPS` | `2` | Speed, in MiB/s, assumed when working out how long to wait. It does not limit speed. |
| `TAKEWHALE_PACK_ATTEST_SKIP_READBACK` | `1` (on) | Skips reading a pack back when the storage provider already confirmed its checksum. `0` always reads it back. |
| `TAKEWHALE_PACK_SCRUB_INTERVAL_SECS` | `300` | Seconds between background checks of one confirmed pack. `0` turns it off. Each check reads data back from the bucket, which can cost egress. |

## Cleanup: gc

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_GC_GRACE_SECS` | `3600` | `gc` keeps unreferenced objects newer than this many seconds. |
| `TAKEWHALE_GC_REFLOG_HORIZON_DAYS` | `90` | History-log entries older than this no longer keep objects alive. `0` ignores the history log. |
| `TAKEWHALE_NO_AUTO_GC` | unset (auto cleanup on) | Any value turns off automatic cleanup for this command. |
| `TAKEWHALE_AUTO_GC_INTERVAL` | `100` | Automatic cleanup triggers between full repository scans. |

## Your sign-in, keys and author name

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_TOKEN` | unset | Sign-in token sent to the server. Order: this variable, then the remote's config, then the OS keychain. |
| `TAKEWHALE_API_KEY` | unset | API key sent to the server. If both are set, the token wins. |
| `TAKEWHALE_NO_KEYRING` | unset (keychain used) | Any value stops Takewhale using the OS keychain. Then `takewhale remote add --token` fails with `keychain_unavailable`. |
| `TAKEWHALE_ENCRYPTION_KEYFILE` | unset (key from the OS keychain) | Path to a file that holds the encryption master key. For machines with no keychain, such as CI. |
| `TAKEWHALE_AUTHOR_NAME` | the `[author] name` config value | Your name on versions, tags and locks. Order: `--author` flag, then this variable, then the config. |
| `TAKEWHALE_AUTHOR_EMAIL` | the `[author] email` config value | Your email on versions and tags. Same order as the name. |
| `TAKEWHALE_SIGN` | `0` (off) | `1` signs annotated tags with an SSH ed25519 key. Experimental. |
| `TAKEWHALE_SIGN_KEY` | `~/.ssh/id_ed25519` | Key file used to sign and check tags. |

> **Tip:** A token or API key taken from these variables is never saved to your
> keychain. A script cannot overwrite your own saved sign-in.

## Logs, timing and metrics

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_LOG` | unset (no logs) | Log filter for the CLI, for example `debug`. Logs go to stderr. Wins over `RUST_LOG`. |
| `TAKEWHALE_LOG_FORMAT` | `full` on the server, `pretty` in the CLI | Log format: `full`, `pretty`, `compact` or `json`. Wins over `log_format` in `takewhale-server.toml`. The CLI flag `--log-format` wins over it. A wrong value is an error. |
| `TAKEWHALE_METRICS_ADDR` | unset (no metrics) | `host:port` for the server's Prometheus metrics page. |
| `TAKEWHALE_BENCH` | `0` (off) | `1` prints `[bench]` timing lines to stderr. |

## Desktop app

These are for development and tests. Installed apps do not need them.

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_DESKTOP_CLI` | `takewhale` next to the app | Path to the `takewhale` program the app runs. A path that is not a file is an error (`cli_not_found`). |
| `TAKEWHALE_DESKTOP_SERVER` | `takewhale-server` next to the app | Path to the server program the app starts from its Server view. |
| `TAKEWHALE_DESKTOP_SERVER_DIR` | the app data folder, or the folder you pick | Data folder for the local server. Overrides the folder picker. |
| `TAKEWHALE_DESKTOP_STATE_DIR` | the app data folder | Folder for `last-repo.json`, which remembers the last open repository. |

## For developers and tests only

The CLI and the server do not read these.

| Variable | Default | What it does |
|----------|---------|--------------|
| `TAKEWHALE_REPO` | unset | Set inside the CLI when you use `-C <path>`. Do not set it yourself. |
| `TAKEWHALE_REQUIRE_TEST_FILES` | `0` (off) | `1` makes tests fail, not skip, when test media files are missing. |
| `TAKEWHALE_BENCH_CORPUS` | the repo's `test-files/` folder | Input folder for the `dedup_report` example. |
| `TAKEWHALE_BENCH_MANIFEST` | the repo's `dev-tests/dedup-corpus.txt` | File list for the `dedup_report` example. |
| `TAKEWHALE_BENCH_PAIRS` | the repo's `dev-tests/dedup-pairs/` folder | Version pairs for the `dedup_report` example. |
| `TAKEWHALE_BENCH_NEGATIVE_CONTROL` | `0` (off) | `1` pairs unrelated files, to prove the example measures real savings. |

Some names appear only in tests and are not settings. The product never reads
`TAKEWHALE_TEST_REAL_KEYRING`, `TAKEWHALE_TEST_GC_LOCK_HOLD`,
`TAKEWHALE_GCS_BUCKET` or `TAKEWHALE_GCS_PROJECT`.

## Names that have no effect

`TAKEWHALE_SMART_COMPRESSION`, `TAKEWHALE_CHUNKING_ENABLED` and
`TAKEWHALE_PACK_ENABLED` are still in the code. Only a function with no caller
reads them, so setting them has no effect.

Older versions of this page listed more names, such as `TAKEWHALE_APP_PORT`.
Those were removed in 0.4.0 and have no effect. `TAKEWHALE_PUSH_PIPELINE`,
`TAKEWHALE_PUSH_OBJECT_CONCURRENCY` and `TAKEWHALE_PUSH_CHUNK_CONCURRENCY` were
removed in 1.0: a push now plans all its large files together.
