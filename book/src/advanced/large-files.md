# Large Files

This page explains how Takewhale stores very large files, such as video masters, image sequences, 3D scenes and game assets.
Read it when you work with files of many gigabytes, or when you want to tune speed and memory.

You do not need any setting to start.
Takewhale picks the right handling from the file size and type.

## How a large file is stored

Takewhale splits a large file into chunks.
A chunk is a piece of the file, named by the hash of its bytes.
A manifest lists the chunks in order, so Takewhale can rebuild the file.
When you push, Takewhale bundles chunks into packs to send fewer, bigger files.

The diagram shows the path from your file to the server.

```mermaid
flowchart LR
    A["Large file"] --> B["Chunks<br/>(64 MiB max each)"]
    B --> C["Manifest<br/>(chunk list)"]
    B --> D["Packs<br/>(64 MiB, 1024 chunks max)"]
    C --> E["Server storage"]
    D --> E
```

- A chunk that already exists is stored only once, in any file or version.
- On push, chunks the server already has are not sent again.
- A chunk similar to an earlier one may be stored as a difference. See [Store only the differences](#store-only-the-differences).

## Limits

| Thing | Limit | Where it comes from |
|-------|-------|---------------------|
| One chunk | 64 MiB | Every chunker stays within this. A bigger piece is cut into 64 MiB parts. |
| One chunk upload to the server | 64 MiB plus 64 KiB and 5 bytes | Room for one chunk with its header and compression. Larger gets `413`. |
| One manifest upload | 256 MiB | Enough for files of several terabytes |
| Any other request | 2 GiB | The server's general body limit |
| One pack | 64 MiB or 1024 chunks | `TAKEWHALE_PACK_BYTES` and `TAKEWHALE_PACK_CHUNKS` |
| One file | No set limit | Your disk and network |

## When a file is split

Only files over a size limit are split.
The limit is 5 MiB or 10 MiB, depending on the type.
Already compressed types, such as JPEG, PNG, MP3 and ZIP, are never split.

See [File Formats](../reference/file-formats.md#when-a-file-is-split-into-chunks) for the full table.
To turn splitting off for one command, use `takewhale add --no-chunking`.

## How big is a chunk

Most files are split by their content.
The average chunk size grows with the file, so a huge file does not make millions of chunks.

| File size | Average chunk | Smallest to largest |
|-----------|---------------|---------------------|
| Up to 100 MB | 1 MiB | 512 KiB to 4 MiB |
| 100 MB to 10 GB | 2 MiB | 1 MiB to 8 MiB |
| 10 GB to 100 GB | 4 MiB | 1 MiB to 16 MiB |
| Over 100 GB | 8 MiB | 1 MiB to 32 MiB |

Some formats use their own chunker instead:

- **MP4, MOV, M4V, M4A, 3GP:** each video frame of 256 KiB or more becomes one chunk. The rest is split by content, with chunks of at most 4 MiB. This works at any file size.
- **MKV, WebM, AVI, GLB, glTF, OBJ, STL, PLY, Blender:** split at the file's own structure, up to 100 MiB. Larger files are split by content.
- **PSD, AI, PDF, InDesign and other layout files:** split by content with small chunks, about 1 MiB, so an edit stays cheap.

`TAKEWHALE_CONTAINER_CHUNK_CAP_MB` changes the 100 MiB cap.
`TAKEWHALE_VIDEO_CHUNKER=cdc` turns off frame chunking for the MP4 family.

## Add many files faster

`takewhale add` works on several files at once.

```bash
# Default: one worker per CPU core, up to 8
takewhale add assets/

# Choose the number of workers
takewhale add --jobs 4 assets/

# One file at a time, for debugging or a small machine
takewhale add --no-parallel assets/
```

> **Tip:** For very large files, the disk is often slower than the CPU.
> More workers do not help then. Try a lower `--jobs` on a slow disk.

## Control memory

`add` keeps memory use bounded.
These environment variables set the limits.

| Variable | What it limits | Default |
|----------|----------------|---------|
| `TAKEWHALE_ADD_MAX_INFLIGHT_BYTES` | Bytes of files processed at once | 512 MiB |
| `TAKEWHALE_ADD_INFLIGHT_MB` | MiB of chunks waiting to be written, per file | 128 |
| `TAKEWHALE_CHUNK_CACHE_BYTES` | Chunks kept so a similar chunk can be stored as a difference | 128 MiB |
| `TAKEWHALE_ODB_CACHE_MB` | Objects kept in memory | 512 |

On a machine with little memory, lower them:

```bash
export TAKEWHALE_ODB_CACHE_MB=256
export TAKEWHALE_ADD_MAX_INFLIGHT_BYTES=268435456
```

> **Tip:** A smaller chunk cache can store a few more chunks in full.
> Your data is always correct. Only the space saved changes.

## Store only the differences

When a chunk is similar to one already stored, Takewhale may store only the difference.
This is called a delta.

- A file needs a minimum similarity before Takewhale tries a delta. It is 15% for PSD, AI and PDF, 20% for Office files, 85% for code, and 30% for most other types.
- A chain of deltas is at most 10 steps long, so reading a version stays fast.
- `takewhale gc --repack` can store some older versions as differences from newer ones. It runs only when you ask. Today it adds no differences for most files ([why](../cli/gc.md#what---repack-does)).

See [Delta Compression](../guides/delta-compression.md) for more.

## Get only the files you need

A big repository does not have to come down whole.

```bash
# History and small files now, large files when you open them
takewhale clone --partial https://host/project

# Only some folders
takewhale clone --sparse shots,props https://host/project
```

With both flags, large files outside the chosen folders are never downloaded.
See [takewhale clone](../cli/clone.md) and [sparse checkout](../cli/sparse-checkout.md).

## Cloud storage tips

Change how many transfers run at once:

```bash
export TAKEWHALE_UPLOAD_CONCURRENCY=32     # default 32
export TAKEWHALE_DOWNLOAD_CONCURRENCY=32   # default 32 (24 for pack reads)
export TAKEWHALE_HTTP_POOL_MAX=64          # default 64
```

The first two can also be set in `config.toml` under `[performance]`.

- Put the bucket in the same region as your machines.
- On a slow link, raise `TAKEWHALE_DATA_READ_TIMEOUT_SECS` (default 300). It counts time with no bytes, not the whole transfer.
- If the server answers `503`, it is busy. Takewhale waits for `Retry-After` and tries again by itself.

For a local folder, `sync = true` under `[storage]` waits for the disk after each write.
It is safer after a crash, but slower.

## Clean up and check

Free space after you delete branches or files:

```bash
takewhale gc
```

Also bundle loose objects into packs:

```bash
takewhale gc --repack
```

Check that everything is intact:

```bash
takewhale fsck
takewhale verify --checksums
```

## See also

- [File Formats](../reference/file-formats.md)
- [Performance](../guides/performance.md)
- [Storage Backend Configuration](../guides/storage-config.md)
- [takewhale add](../cli/add.md)
- [takewhale gc](../cli/gc.md)
