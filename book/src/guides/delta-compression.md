# Delta Compression Guide

This page explains how Takewhale stores only the differences between versions of a file.
Read it when you want to know why a repository is the size it is, or why a file was stored whole.

A **delta** is the difference between two versions of a file. Storing a delta instead of a full copy saves space.

## How it saves space

The diagram shows three versions of one file. Only the first is stored whole.

```mermaid
flowchart LR
    V1["Version 1: stored whole"] --> V2["Version 2: difference only"]
    V2 --> V3["Version 3: difference only"]
```

How much you save depends on how much each version changes. Takewhale does not promise a fixed saving.
Use `takewhale stats --compression` to see the real numbers for your repository.

## When Takewhale uses a delta

Delta is automatic. There is no flag to turn it on.
The diagram shows the three checks a file must pass.

```mermaid
flowchart TD
    A[New version] --> B{"Type worth trying?"}
    B -- no --> W[Stored whole]
    B -- yes --> C{"Similar base found?"}
    C -- no --> W
    C -- yes --> D{"Delta small enough?"}
    D -- no --> W
    D -- yes --> S[Stored as delta]
```

### Check 1: Is the file type worth trying?

Files of 5 MiB or more are split into chunks while they are read. For them, Takewhale decides per chunk.

For files under 5 MiB, Takewhale decides by file extension:

| Files | Tried? |
|---|---|
| Text and code: `txt`, `md`, `json`, `xml`, `html`, `css`, `js`, `ts`, `py`, `rs`, `go`, `java`, `c`, `cpp`, `h`, `hpp` | Always |
| Uncompressed images and audio: `psd`, `tif`, `tiff`, `bmp`, `wav`, `aiff` | Always |
| `avi`, `mov` | Always |
| Text-like 3D and vector: `obj`, `gltf`, `dae`, `ply`, `stl`, `stp`, `step`, `eps`, `svg` | Always |
| Binary 3D: `glb`, `fbx`, `blend`, `abc`, `usd`, `usda`, `usdc` | Only above 1 MiB |
| Compressed images: `jpg`, `jpeg`, `png`, `webp`, `gif` | Never |
| Archives: `zip`, `gz`, `bz2`, `7z`, `rar` | Never |
| `mp4`, `mkv`, `flv`, `wmv`, `ai`, `indd`, `pdf` and other types | Not under 5 MiB. Their size gates are higher than 5 MiB |

Already-compressed files are skipped because a delta finds almost nothing in them.

### Check 2: Is a similar enough base available?

Takewhale compares the new version with an earlier one. The two must be similar enough.
The table shows how similar they must be. A lower number means delta is used more often.

| File type | Similarity needed |
|---|---|
| `ai`, `indd`, `idml`, `eps`, `pdf`, `psd`, `psb` | 0.15 |
| `safetensors`, `gguf`, `ggml` | 0.15 |
| `docx`, `xlsx`, `pptx`, `odt`, `ods`, `odp` | 0.20 |
| `drp`, `fcpbundle`, `avb`, `avp` | 0.25 |
| `rvt`, `rfa` | 0.30 |
| `hip`, `uasset`, `umap` | 0.35 |
| `blend`, `c4d`, `unity`, `prefab` | 0.40 |
| `dwg`, `dxf` | 0.45 |
| `mp4`, `mov`, `avi`, `mkv`, `ma`, `mb` | 0.50 |
| `ptx`, `als`, `flp`, `logic` | 0.55 |
| `wav`, `aiff`, `mp3`, `flac` | 0.65 |
| `jpg`, `png`, `obj`, `fbx`, `gltf`, `glb` | 0.70 |
| Text and code | 0.85 |
| `json`, `yaml`, `toml`, `xml` | 0.95 |
| Anything else | 0.30 |

The two files must also be close in size. For most files the smaller must be at least 0.80 of the larger.
Video, 3D scenes and game-engine files allow 0.70. Office files and edit projects allow 0.60. Layout files and ML weights allow 0.50.

These numbers are built into Takewhale. You cannot change them in config or with environment variables.

### Check 3: Is the delta small enough?

Takewhale keeps a delta only if it is clearly smaller than the full version.

| Content | Delta must be smaller than |
|---|---|
| Most content | 0.80 of the full size |
| ProRes, DNxHR, JPEG 2000 and raw video | 0.60 of the full size |
| Subtitle and metadata parts | 0.90 of the full size |

Otherwise the version is stored whole.

## Turn delta off for one file

```bash
takewhale add --no-delta huge-video.mp4
```

There is no way to force delta on. If a file fails a check, it is stored whole.

## Delta chains

A **chain** is a run of deltas, each built on the one before. Reading a version applies the chain in order.

- A chain is at most **10** deep. At the limit, Takewhale builds the new delta from the whole copy at the start of the chain. The chain then starts again at one step.
- You never need to tidy chains by hand.

## Store old versions as differences later

`takewhale gc --repack` can shrink history after the fact. It runs only when you ask. Today it adds no differences for most files ([why](../cli/gc.md#what---repack-does)).

- It stores older versions as differences from the next newer version. The newest version stays whole.
- These chains are at most 10 deep. Each read is checked against its BLAKE3 hash.
- Large chunked files get the same treatment, in chains at most 4 deep.
- With remotes set up, a large file version is converted only when every remote has it.
- Freed chunks are deleted by a later `gc`, after `TAKEWHALE_GC_GRACE_SECS` (default 3600 seconds).
- `push` and `clone` always send whole data. A remote never stores these differences.

See [`takewhale gc`](../cli/gc.md).

## Check your savings

```bash
takewhale stats --compression
takewhale stats --all --json
```

To see the decision for one file, turn on logging:

```bash
TAKEWHALE_LOG=warn,takewhale=debug takewhale add large-file.psd
```

> **Tip:** Keep the `warn,` at the start. Without it, other log messages are hidden.

To check that every chain can be read, run:

```bash
takewhale fsck --full
```

## Settings you can change

There is no `[compression]` table in the config file. Delta has three environment variables.

| Variable | What it does | Default |
|---|---|---|
| `TAKEWHALE_DELTA_LEVEL` | zstd level for deltas. Valid 1 to 22 | `9` |
| `TAKEWHALE_DELTA_ENABLED` | `0` or `false` turns delta off for `add`, like `--no-delta` | unset (delta on) |
| `TAKEWHALE_TENSOR_DELTA` | `1` stores `.safetensors` versions as special float deltas | unset (off) |

For `TAKEWHALE_TENSOR_DELTA`, `BENCHMARKS.md` records 12% to 49% smaller storage on model checkpoints, and a faster `add`.
Builds older than 0.6.0-rc.1 cannot read these deltas.

## Fix common problems

### A file was stored whole

Go through the three checks in order. The first one that fails is the answer.

1. Is the type tried at all? See the table in Check 1.
2. Was the file rewritten a lot? Then it is not similar enough.
3. Was the delta too big? Then it was thrown away on purpose.

Turn on logging, as shown above, to see which check failed.

### Reading old versions feels slow

Chains are at most 10 deep, so they are rarely the cause.
Run `takewhale fsck --full` first. If it is clean, see [Performance Optimization](./performance.md).

### `add` uses a lot of memory

There is no delta memory setting. Process files one at a time instead:

```bash
takewhale add --no-parallel large-file.psd
```

## Good habits

1. Let Takewhale decide. Use `--no-delta` only for a file you know was fully rewritten.
2. Run `takewhale gc` now and then. Use `gc --repack` to pack loose objects.
3. Run `takewhale fsck --full` after a big import.
4. Measure with `takewhale stats --compression`.

## Related pages

- [Delta Encoding Architecture](../architecture/delta-encoding.md)
- [Compression Strategy](../architecture/compression.md)
- [Garbage Collection](../cli/gc.md)
- [Performance Optimization](./performance.md)
