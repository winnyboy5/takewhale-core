# Takewhale architecture

This page explains how Takewhale is built: its parts, how they talk, and where your data goes.
Read it before you change the code, or when you want to know what happens when you save, push or pull.

Version: **0.9.0-rc.1**. Deeper pages for each part are in [`book/src/architecture/`](book/src/architecture/).

## The big picture

Takewhale has three programs:

- **`takewhale`** is the command-line program (CLI). It does the work on your computer.
- **`takewhale-server`** shares repositories with a team. It is optional.
- **The desktop app** is a window around the CLI. It runs `takewhale` for every action.

Takewhale is its own system. It is not built on Git and does not speak the Git protocol.

The picture shows the layers, from the programs at the top to storage at the bottom.

```mermaid
flowchart TD
    APP["Desktop app"] --> CLI["takewhale CLI"]
    CLI --> CORE["Core: versions, chunks, compression"]
    CLI -->|"HTTP"| SRV["takewhale-server"]
    SRV --> CORE
    CORE --> STORE["Storage layer"]
    STORE --> DISK["Local folder"]
    STORE --> CLOUD["Cloud bucket"]
```

## The crates

A crate is one Rust package. The workspace has 13 of them, all at version 0.9.0-rc.1.

| Crate | What it does |
|-------|--------------|
| `takewhale-cli` | The `takewhale` program: 37 commands, from `init` to `sparse-checkout` |
| `takewhale-server` | The `takewhale-server` program: an HTTP API built with Axum |
| `takewhale-versioning` | The core engine: object database, chunking, commits, trees, refs, packs |
| `takewhale-compression` | Picks a compressor per file type: Zstd, Brotli, Zlib, or none |
| `takewhale-media` | Reads media metadata and helps merge media files |
| `takewhale-storage` | One storage interface for local disk and cloud buckets |
| `takewhale-protocol` | The push, pull and clone client, and its pack format |
| `takewhale-security` | Encryption, sign-in tokens, API keys, TLS, audit log |
| `takewhale-config` | Reads and checks config files |
| `takewhale-observability` | Logging and tracing for both programs |
| `takewhale-metrics` | An optional Prometheus metrics endpoint for the server |
| `takewhale-test-utils` | Shared helpers for tests |
| `takewhale-desktop` | The desktop app shell, built with Tauri 2 |

The crate map, with an arrow from each crate to the crates it uses, is in
[DEVELOPMENT_GUIDE.md](DEVELOPMENT_GUIDE.md#how-the-crates-fit-together).

## Save, push and pull

This picture shows the path a file takes from your folder to a teammate's folder.

```mermaid
flowchart LR
    A["Your folder"] -->|"add + commit"| B["Your repository"]
    B -->|"push"| C["takewhale-server"]
    C --> D["Server storage"]
    D -->|"pull or clone"| E["Teammate's repository"]
    E --> F["Teammate's folder"]
```

### Save a version

You run `takewhale add` and then `takewhale commit`. The desktop app calls this **Save version**.

1. Takewhale reads the file and picks a strategy from its type and size.
2. Big files are split into **chunks**. A chunk is a piece of a file.
3. Each chunk gets an id made from its content with the BLAKE3 hash. The same content always gets the same id, so it is stored once.
4. Each chunk is compressed. A file that is already compressed, like JPEG or MP4, is stored as it is.
5. A chunk that looks like an earlier chunk can be stored as a **delta**. A delta keeps only the bytes that differ.
6. The commit records a tree of file names that points at the chunks.

Everything lives in the `.takewhale` folder inside your repository.

### Push

`takewhale push` sends your new versions to the server.

1. The client asks the server which branches it has (`GET /{repo}/info/refs`).
2. It asks which chunks the server is missing (`POST /{repo}/chunks/check`).
3. It bundles the missing chunks into **cloud packs** of up to 64 MiB or 1024 chunks.
4. It uploads each pack. When the storage can sign URLs, the bytes go straight to the bucket. Otherwise they go through the server.
5. It sends the commits, trees and chunk lists.
6. It moves the branch on the server (`POST /{repo}/refs/update`).

### Pull and clone

`takewhale pull` and `takewhale clone` do the same steps the other way.

1. The client asks for the commits it needs (`POST /{repo}/objects/want`, then `GET /{repo}/objects/pack`).
2. It asks where each chunk lives (`POST /{repo}/chunks/locate`).
3. It downloads only the byte ranges it needs, straight from the bucket when it can.
4. It checks each piece against its hash before it writes it.
5. It writes the files into your folder.

> **Tip:** `takewhale clone --partial` leaves large files on the server. Each one downloads the first time something needs it.

## How files are split and stored

Takewhale chooses how to split a file by its type.

- **Media with a known structure** is split along the file's own sections. This covers MP4 and MOV, MKV, AVI, GLB, FBX, Blend, PLY and STL.
- **Other large files** use FastCDC. FastCDC finds cut points from the content, so an edit changes only the nearby chunks.
- **Small files** are stored whole.

The compressor also depends on the type:

- Text and code use Brotli. Text files of 500 MB or more use Zstd, which is faster.
- Raw images, uncompressed audio and 3D models use Zstd.
- Video and other compressed files are stored as they are.
- If compression makes a chunk bigger, Takewhale stores it raw.

A delta uses Zstd with the earlier chunk as a dictionary. A delta chain is at most 10 steps long (`MAX_DELTA_DEPTH`).

How each file type is handled is in [SUPPORTED_FORMATS.md](SUPPORTED_FORMATS.md).
Measured savings are in [BENCHMARKS.md](BENCHMARKS.md).

## Storage

Every repository has one `[storage]` section in `.takewhale/config.toml`. It says where the data lives.

| `backend` value | Where data goes |
|-----------------|-----------------|
| `filesystem` | A local folder |
| `s3` | AWS S3, MinIO or another S3-compatible service. Set `endpoint` for a service that is not AWS. |
| `azure` | Azure Blob Storage |
| `gcs` | Google Cloud Storage |

On a server, each repository reads its own `[storage]` section. The server's config file has no `[storage]` section.
See [CONFIGURATION.md](CONFIGURATION.md) for every key.

## The server

`takewhale-server` is an HTTP API. Each repository is a folder under `repos_dir`.

### What a request passes through

This picture shows the checks a request passes before it reaches its handler.

```mermaid
flowchart LR
    R["Request"] --> P["Path check"]
    P --> L["Log and headers"]
    L --> RL["Rate limit"]
    RL --> A["Sign-in check"]
    A --> H["Handler"]
```

- The rate limit runs only when `enable_rate_limiting = true`.
- The sign-in check runs only when `enable_auth = true`.
- `/health` and `/healthz` skip all of these checks.

### Main routes

Every repository route starts with `/{repo}`.

| Route | What it does |
|-------|--------------|
| `GET /{repo}/info/refs` | Lists branches and tags |
| `POST /{repo}/objects/want`, `GET` and `POST /{repo}/objects/pack` | Sends and receives commits and trees |
| `POST /{repo}/chunks/check`, `GET` and `PUT /{repo}/chunks/{id}` | Checks, downloads and uploads chunks |
| `POST /{repo}/chunks/upload-urls` and `/download-urls` | Gives signed URLs for direct bucket access |
| `/{repo}/chunks/mpu/*` and `/{repo}/packs/mpu/*` | Multipart upload for very large parts |
| `/{repo}/packs/*` | Uploads, completes and downloads cloud packs |
| `POST /{repo}/chunks/locate` | Says which pack and byte range holds a chunk |
| `GET` and `PUT /{repo}/manifests/{oid}` | Chunk lists for large files |
| `POST /{repo}/refs/update` | Moves or deletes a branch |
| `/{repo}/locks` | Lists, creates and removes file locks |
| `GET /{repo}/files/{path}` and `/{repo}/tree` | Reads files and folders without a clone |
| `/{repo}/encryption-key` | Keeps the repository key, when server encryption is on |
| `/auth/*` | Sign-in, users, roles, grants and API keys |
| `/admin/repos` | Lists, creates and deletes repositories (admins only) |

> **Note:** The server does not create a repository when you push. Create it first. See [SETUP.md](SETUP.md#5-add-a-repository-to-the-server).

### Size limits

| Request body | Limit |
|--------------|-------|
| Most requests | 2 GiB |
| One chunk or chunk delta | 64 MiB, plus 64 KiB and 5 bytes of overhead |
| One manifest | 256 MiB |
| `/auth/*`, `/{repo}/refs/update` and `/{repo}/locks` | 1 MiB |

### When the server is busy

Two limits stop the server from taking on too much work.
When a request cannot get its share after a short wait, the server answers `503` with `Retry-After`.
The client waits and tries again.

| Setting | What it limits | Default |
|---------|----------------|---------|
| `TAKEWHALE_MAX_PACK_JOBS` | Pack builds and unpacks running at once | Number of CPUs, at least 4 |
| `TAKEWHALE_UPLOAD_MEMORY_MB` | Memory held by uploads in flight, in MiB | 2048, or a quarter of the machine's memory if that is less |

### File locks

A lock reserves a file, so only one person changes it. Use it for files that cannot be merged, like a PSD.

- Locks are kept per path. They survive a server restart.
- The server refuses a push that changes a file someone else has locked.
- `TAKEWHALE_LOCKS_ENFORCE=0` turns that push check off.
- On the CLI, use `takewhale lock create`, `takewhale lock unlock` and `takewhale lock list`.

## Security

- **Sign-in.** The server accepts passwords, JWT tokens and API keys. Each user has one role: Read, Write or Admin. Admins can add per-repository grants.
- **Encryption at rest.** `takewhale key init` turns on encryption for one repository. Objects are sealed with XAES-256-GCM. Passphrases are stretched with Argon2id.
- **Transport.** The server can serve HTTPS. The default minimum is TLS 1.3.
- **Direct uploads are checked.** When a client uploads straight to a bucket, the server checks the bytes when the upload completes (`verify_content_on_complete`, on by default).

More detail: [book/src/architecture/security.md](book/src/architecture/security.md) and [book/src/reference/authentication.md](book/src/reference/authentication.md).

## Clean-up: garbage collection

`takewhale gc` removes objects that no version points to any more.
`commit`, `pull` and `clone` also run a light clean-up now and then.
Set `TAKEWHALE_NO_AUTO_GC=1` to turn that automatic clean-up off.

## The desktop app

The desktop app is a thin shell. It never reads the repository itself.

- The window is built with Vue 3, in `ui/`.
- The shell is `crates/takewhale-desktop`, built with Tauri 2. It uses no other `takewhale-*` crate.
- Every action runs one `takewhale --machine` process. That process prints one JSON answer on stdout and progress lines on stderr.

This picture shows one action, from a click to the answer.

```mermaid
flowchart LR
    UI["Window (Vue)"] -->|"typed command"| ENG["Shell (Rust)"]
    ENG -->|"starts"| CLI["takewhale --machine"]
    CLI -->|"JSON answer"| ENG
    CLI -.->|"progress"| ENG
    ENG --> UI
```

Rules the shell keeps:

- **One writer at a time.** Actions that change a repository wait in a queue for that repository. Reads run at once.
- **Secrets go on stdin only.** Passphrases and passwords never go on the command line or into logs.
- **Cancel stops the process.** You can cancel push, pull, fetch and clone. The repository stays safe to retry.
- **The CLI ships inside the app.** Each installer holds its own `takewhale` and `takewhale-server`.

Why a separate process? The app and the CLI then run the very same code.
A crash in one action cannot close the window.

## Building and shipping

- You need Rust 1.97 or newer. The pinned toolchain is 1.97.1, in `rust-toolchain.toml`.
- The license is BUSL-1.1.
- Release builds use `opt-level = 3`, LTO and one codegen unit.
- Archives are built for Linux (x86_64, ARM64), macOS (Intel, Apple Silicon) and Windows (x86_64).
- The desktop app ships on its own `desktop-v*` tags.

How releases are made: [RELEASING.md](RELEASING.md).
