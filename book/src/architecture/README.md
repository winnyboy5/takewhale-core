# Architecture Overview

This part of the book explains how Takewhale works inside. Read it when you want to know where your files go, how they are kept safe, and why big media files stay small.

You do not need it to use Takewhale day to day. The [Quick Start](../quickstart.md) is enough for that.

## The layers at a glance

Takewhale is built in layers. Each layer does one job and hands its work to the layer below. This diagram shows the layers from you down to the disk.

```mermaid
flowchart TD
    U["You"] --> CLI["takewhale command"]
    U --> APP["Desktop app"]
    APP --> CLI
    CLI --> VER["Versions, branches, chunks"]
    VER --> COMP["Compression and encryption"]
    COMP --> STORE["Storage backends"]
    STORE --> DISK["Local disk or cloud bucket"]
    CLI -->|"push, pull, clone"| SRV["takewhale-server"]
    SRV --> VER
```

- **The `takewhale` command** reads what you type and runs it.
- **The desktop app** runs the same `takewhale` command for you.
- **Versions, branches, chunks** is the versioning layer. It saves versions and splits big files into chunks.
- **Compression and encryption** make each piece smaller. If you turn encryption on, they also lock it.
- **Storage backends** write the pieces to a folder or a cloud bucket.
- **takewhale-server** is what you push to and pull from. It uses the same layers.

## The parts of the code

The code is split into Rust packages called crates. Each crate is a folder in `crates/`.

| Crate | What it does |
|-------|--------------|
| `takewhale-cli` | The `takewhale` command and its 37 subcommands |
| `takewhale-versioning` | Object database, chunks, deltas, packs, branches, merge and gc |
| `takewhale-compression` | Picks zstd, Brotli or no compression per file type. Seals encrypted objects |
| `takewhale-security` | Encryption, key derivation, logins, API keys and TLS |
| `takewhale-storage` | Local folder, S3 and S3-compatible, Azure Blob and Google Cloud Storage |
| `takewhale-protocol` | The client side of push, pull, fetch and clone |
| `takewhale-server` | The HTTP server you push to and pull from |
| `takewhale-media` | Reads media details for `takewhale media info` |
| `takewhale-config` | Reads and checks `.takewhale/config.toml` |
| `takewhale-observability` | Log output for the command and the server |
| `takewhale-metrics` | Prometheus metrics for the server |
| `takewhale-desktop` | The desktop app |
| `takewhale-test-utils` | Helpers for tests only |

## The main ideas

### Every piece is named by its content

Takewhale names each piece of data by a hash of its bytes. A hash is a short fingerprint made from the content. The same bytes always give the same name.

This gives you two things for free:

- **No copies.** The same file or chunk is stored once, even across branches.
- **Damage is caught.** Takewhale checks the hash when it reads data back.

See [Content-Addressable Storage](./cas.md) and [BLAKE3 Hashing](./blake3.md).

### Big files are split into chunks

A file of 5 MiB or more is split into chunks of about 1 to 8 MiB. When you change part of a big file, only the changed chunks are new. See [Object Database](./odb.md).

### Similar chunks are stored as differences

When a new chunk looks like one already stored, Takewhale can store only the difference. See [Delta Encoding](./delta-encoding.md).

### Transfers go straight to the bucket

When you push or pull with a cloud server, chunks travel in large bundles called packs. Your computer sends them straight to the bucket with a short-lived signed link. The server does not carry the bytes. See [Cloud Packs](./cloud-packs.md).

### Media files are never mixed into broken files

When two branches change the same media file, Takewhale reports a conflict. It never writes a half-merged binary file. See [Media-Aware Merging](./media-merging.md).

## Logs and health checks

| Tool | What it does |
|------|--------------|
| `takewhale fsck` | Checks that every object can be read and that history is complete |
| `takewhale verify` | Checks commits and their signatures |
| `takewhale stats` | Shows the size and counts of your repository |
| `--log-format` | Sets the log style: `pretty`, `full`, `compact` or `json` |
| `TAKEWHALE_LOG_FORMAT` | Same as `--log-format`. Works for the command and the server |
| `TAKEWHALE_LOG` | Log filter for the command. Falls back to `RUST_LOG` |
| `RUST_LOG` | Log filter for the server |
| `TAKEWHALE_METRICS_ADDR` | Turns on the server's Prometheus `/metrics` listener, for example `127.0.0.1:9090`. The page has no sign-in, so keep it on loopback or behind a proxy. Off by default |

The command uses `pretty` logs by default. The server uses `full`. An unknown log format is an error.

## Build facts

- Language: Rust, toolchain 1.97.1.
- Async runtime: Tokio.
- Command parsing: Clap.
- HTTP server: Axum.
- Commits, trees and tags are saved in the postcard binary format.
- Cloud libraries: `aws-sdk-s3` for S3, Apache OpenDAL for Azure, Google's Rust client for GCS.

## Read next

- [Core Concepts](./concepts.md)
- [Object Database (ODB)](./odb.md)
- [Storage Backends](./storage-backends.md)
- [Security](./security.md)
