# Performance Optimization

This page lists the settings that change speed, memory use and storage size.
Use it when `add`, `push`, `pull` or `clone` feel slow, or when a machine runs low on memory.

## Where time goes

The diagram shows the main stages of saving and sharing a large file.

```mermaid
flowchart LR
    A[Read file] --> B[Split into chunks]
    B --> C[Compress]
    C --> D[Store locally]
    D --> E["Upload (push)"]
```

- Reading, splitting and compressing use your CPU. `--jobs` controls this.
- Uploading and downloading use your network. The concurrency settings control this.

## Include files in parallel

`add` works on several files at once. By default it uses one worker per CPU core, up to 8.

```bash
takewhale add assets/                 # default: CPU cores, at most 8
takewhale add --jobs 16 assets/       # choose the number of workers
takewhale add --no-parallel assets/   # one file at a time
```

Use `--no-parallel` on a machine with little memory, or while you look for a problem.
For measured figures, see [BENCHMARKS.md](https://github.com/winnyboy5/takewhale-core/blob/main/BENCHMARKS.md).

## How each file type is compressed

Takewhale picks the compression for each file type. You cannot change it. There is no `[compression]` config section.

| Files | How they are stored | Why |
|---|---|---|
| JPEG, PNG, GIF, WebP, AVIF, HEIC | Stored as they are | Already compressed |
| MP4, MOV, AVI, MKV, WebM and other video | Stored as they are | Already compressed |
| MP3, AAC, Ogg, Opus | Stored as they are | Already compressed |
| ZIP, GZ, 7Z, RAR, Office files, InDesign | Stored as they are | Already compressed inside |
| TIFF, BMP, RAW, EXR, HDR, DPX | zstd, best level | Raw pixels compress well |
| WAV, AIFF | zstd, best level | Raw audio compresses well |
| 3D models (OBJ, FBX, GLB, STL and more) | zstd, best level | Mesh data compresses well |
| PDF, SVG, EPS, Illustrator, FLAC | zstd, default level | Some gain, at modest CPU cost |
| PSD and other creative project files | zstd, default level | Mixed content |
| Text, JSON, XML, YAML, TOML, CSV | Brotli, default level | Best for text. zstd above 500 MB |

If compression would make a file bigger, Takewhale stores it as it is.

For how versions share space, see the [Delta Compression Guide](./delta-compression.md).

## How large files are split

Files of 5 MiB or more are split into **chunks**. A chunk is a piece of a file.
Identical chunks are stored only once, across files and versions. Chunks also upload in parallel.

For most files, chunk size grows with file size:

| File size | Average chunk | Smallest to largest |
|---|---|---|
| Up to 100 MB | 1 MiB | 512 KiB to 4 MiB |
| 100 MB to 10 GB | 2 MiB | 1 MiB to 8 MiB |
| 10 GB to 100 GB | 4 MiB | 1 MiB to 16 MiB |
| Over 100 GB | 8 MiB | 1 MiB to 32 MiB |

Some formats are split along their own structure instead:

- Video: MP4, MOV, M4V, M4A, 3GP, MKV, WebM and AVI.
- 3D: GLB, glTF, OBJ, STL, PLY, FBX and Blender `.blend`.
- PDF, Illustrator, Figma, Sketch, XD and IDML files get extra cuts at their embedded parts. `TAKEWHALE_STREAM_CUTS=0` turns this off.

To skip splitting for one `add`, use `--no-chunking`.

## Speed up push and pull

Set these as environment variables, or in `config.toml` under `[performance]`.

| Setting | Config key | What it does | Default |
|---|---|---|---|
| `TAKEWHALE_UPLOAD_CONCURRENCY` | `performance.upload_concurrency` | Chunks uploaded at once during `push` | `32` |
| `TAKEWHALE_DOWNLOAD_CONCURRENCY` | `performance.download_concurrency` | Chunks downloaded at once during `pull`, `fetch` and `clone` | `32` (24 for pack reads) |
| `TAKEWHALE_HTTP_POOL_MAX` | none | Idle connections kept open per server | `64` |

```bash
takewhale config set performance.upload_concurrency 64
```

Cloud speed depends mostly on your network and region.

## Use less memory

Two caches use memory. Both are set by environment variable only, and both shrink by size, not by time.

| Variable | What it does | Default |
|---|---|---|
| `TAKEWHALE_ODB_CACHE_MB` | Object cache, in MiB | `512` |
| `TAKEWHALE_CHUNK_CACHE_BYTES` | Cache used by `add` to find delta bases, in bytes | `134217728` (128 MiB) |

For a machine with less than 8 GB of RAM:

```bash
export TAKEWHALE_ODB_CACHE_MB=256
takewhale add --no-parallel assets/
```

## Get less data when you clone

A full clone downloads every version of every file. Two options download less:

| Option | What it does |
|---|---|
| `clone --partial` | Leaves large files out. Each one downloads the first time something needs it |
| `clone --sparse <DIR>` | Checks out only these folders |

```bash
takewhale clone --partial --sparse shots,props http://server:3000/my-project
```

You can change the folders later with `takewhale sparse-checkout set`.

## How clone saves time

### Small files appear first

Clone writes small files as soon as they arrive. Large files wait only for their own chunks.
To turn this off while you look for a problem, set `TAKEWHALE_CLONE_OVERLAP=0`. The result is the same either way.

### A stopped clone carries on

If a clone stops partway, the folder is kept. Run the same `clone` command again. It skips what is already downloaded.

- A chunk cut off in the middle is downloaded again in full.
- A clone that fails at the start, for example a bad address or password, removes its folder.
- Takewhale only resumes into a folder it made itself, for the same address and branch. To start over, delete the folder.

## Keep the repository healthy

| Command | What it does |
|---|---|
| `takewhale gc` | Removes data no version needs |
| `takewhale gc --repack` | Packs loose data; [adds few differences today](../cli/gc.md#what---repack-does) |
| `takewhale verify` | Quick check of checksums and references |
| `takewhale fsck` | Full check of the whole history. `--repair` fixes what it can |
| `takewhale stats` | Shows sizes, compression and file counts |

## Find a slow step

Turn on detailed logs for one command:

```bash
TAKEWHALE_LOG=warn,takewhale=debug takewhale add large-file.psd
```

Logs go to standard error, so normal output is unchanged.

## Tips for CI

- Cache the `takewhale` binary between runs.
- Match `--jobs` to the runner's CPU count, for example `--jobs "$(nproc)"`.
- Use `takewhale verify` for a quick check. Keep `fsck` for a full check.
- Put cloud buckets in the same region as your runners.

## Related pages

- [Delta Compression Guide](./delta-compression.md)
- [Storage Backend Configuration](./storage-config.md)
- [Large File Optimization](../advanced/large-files.md)
