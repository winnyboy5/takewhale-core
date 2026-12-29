# Delta Encoding

Delta encoding means storing only the difference between a new piece of data and a similar piece already stored. Read this page to see when Takewhale does this, how it decides, and how it keeps reads fast and safe.

A stored difference is called a **delta**. The piece it is made from is called its **base**.

## When deltas are made

| When | What gets a delta | Format |
|------|-------------------|--------|
| `takewhale add`, big files | A new chunk that looks like a stored chunk | ZD |
| `takewhale add`, small files | A whole small file of a suitable type, against an earlier version | ZD |
| `takewhale add`, `.safetensors` with `TAKEWHALE_TENSOR_DELTA=1` | A data chunk, against the same place in the previous version | XP |
| `takewhale gc --repack` | An older version, against the next newer version | ZP |

`push` and `clone` always send whole pieces or chunk deltas. They never send the ZP differences made by `gc --repack`.

## How a chunk delta is chosen

This diagram shows the steps for one new chunk during `add`.

```mermaid
flowchart TD
    N["New chunk"] --> E{"Already stored?"}
    E -->|"yes"| R["Reuse it"]
    E -->|"no"| S{"Similar chunk found?"}
    S -->|"no"| W["Store whole"]
    S -->|"yes"| CH{"Chain short enough?"}
    CH -->|"no"| W
    CH -->|"yes"| ENC["Make the delta"]
    ENC --> SM{"Small enough?"}
    SM -->|"yes"| D["Store as delta"]
    SM -->|"no"| W
```

1. **Already stored?** If the chunk's hash is already known, it is reused. Nothing new is written.
2. **Similar chunk found?** Takewhale samples the bytes to find a likely base. Each file type has its own bar for "similar".
3. **Chain short enough?** A base may itself be a delta. The chain from the new chunk to a whole chunk may be at most 10 steps. Loops are refused.
4. **Small enough?** The delta is kept only if it is clearly smaller than the chunk.

## How similar is similar enough

The bar is a score from 0 to 1. A lower bar means more files try a delta.

| File types | Bar |
|------------|-----|
| PSD, PSB, AI, EPS, PDF, InDesign | 0.15 |
| `.safetensors`, GGUF, GGML | 0.15 |
| Word, Excel, PowerPoint, OpenDocument | 0.20 |
| Resolve, Final Cut, Avid projects | 0.25 |
| Revit | 0.30 |
| Houdini, Unreal assets | 0.35 |
| Blender, Cinema 4D, Unity | 0.40 |
| AutoCAD (DWG, DXF) | 0.45 |
| MP4, MOV, AVI, MKV, Maya | 0.50 |
| Pro Tools, Ableton, FL Studio, Logic | 0.55 |
| WAV, AIFF, MP3, FLAC | 0.65 |
| JPEG, PNG, OBJ, FBX, glTF, GLB | 0.70 |
| Source code and plain text | 0.85 |
| JSON, YAML, TOML, XML | 0.95 |
| Anything else | 0.30 |

These values are built into the program. You cannot change them in `config.toml`.

## How small a delta must be

The delta must be smaller than a share of the whole chunk. The share depends on what the chunk holds.

| Chunk holds | Delta must be under |
|-------------|---------------------|
| Intra-only video: ProRes, DNxHR, JPEG 2000, raw video | 60% of the chunk |
| Subtitles and container metadata | 90% of the chunk |
| Anything else | 80% of the chunk |

## The three delta formats

Each delta starts with two bytes that name its format.

| Format | First bytes | How it works | Used by |
|--------|-------------|--------------|---------|
| ZD | `5A 44` | zstd with the base as a dictionary, level 9 (`TAKEWHALE_DELTA_LEVEL`); pieces over 3 MiB get a window covering the whole piece | Chunk and small-file deltas at `add` |
| XP | `58 50` | XOR of the float bytes against the base, then zstd level 3 | `.safetensors` with `TAKEWHALE_TENSOR_DELTA=1` |
| ZP | `5A 50` | zstd with the base as a prefix, level 3, long-distance matching | `gc --repack` |

A ZP delta is always checked against the BLAKE3 hash of the result. zstd cannot tell a wrong base from the right one, so this check matters.

## How a delta is read back

1. Follow the chain of bases down to a whole piece.
2. Apply each delta in turn.
3. Hash the result and compare it with the name.

`get_chunk` refuses to rebuild a chain deeper than 10 steps. `takewhale fsck` reports such a chain. `takewhale fsck --repair` stores that chunk whole again.

## Chain limits

| Chain | Longest | Where it is set |
|-------|---------|-----------------|
| Chunk deltas and small-file deltas | 10 steps | `MAX_DELTA_DEPTH` |
| Old versions packed by `gc --repack` | 10 steps | `MAX_DELTA_DEPTH` |
| Big files stored as one difference by `gc --repack` | 4 steps | `CHUNKED_ZP_MAX_DEPTH` |

When a new chunk delta would go past the limit, Takewhale builds it against the root of the chain instead. The chunk still saves space, and the chain starts again at one step.

## Tensor files (experimental)

`TAKEWHALE_TENSOR_DELTA=1` changes how `.safetensors` files are stored. It is off by default and was added in 0.6.0-rc.1.

- The file is split into a header chunk and fixed 1 MiB data chunks.
- Each data chunk is stored as an XP delta against the same chunk in the previous version.
- If XP does not save enough, Takewhale tries a ZD delta, then stores the chunk whole.

`BENCHMARKS.md` reports a 12-version training chain stored 49% smaller with this on. Builds older than 0.6.0-rc.1 stop with an error on an XP delta. They never misread it.

## Settings

| Setting | What it does | Default |
|---------|--------------|---------|
| `takewhale add --no-delta` | Stores every piece whole for this `add` | Deltas on |
| `TAKEWHALE_DELTA_ENABLED=0` | Same as `--no-delta`, for every `add` | Deltas on |
| `TAKEWHALE_DELTA_LEVEL` | zstd level for ZD deltas, 1 to 22 | 9 |
| `TAKEWHALE_TENSOR_DELTA=1` | XP deltas for `.safetensors` | Off |
| `TAKEWHALE_PHASH=0` | Stops picture-likeness matching, used to find bases for JPEG, PNG, WebP and TIFF | On |
| `TAKEWHALE_CHUNK_CACHE_BYTES` | Memory for bases during one `add` | 128 MiB |

> **Tip:** Keep `TAKEWHALE_CHUNK_CACHE_BYTES` at its default or higher. If it is too small, bases fall out of memory while `add` runs, and deltas are lost.

## Deltas and gc

- `gc` keeps every base that a used chunk delta needs.
- `gc` does not rebuild chains of chunk deltas.
- `gc --repack` can store older versions as ZP differences. Today it adds no differences for most files ([why](../cli/gc.md#what---repack-does)).

## Measured results

Measured savings, including results with deltas, are in `BENCHMARKS.md` in the repository. Each number there names its source.

## Read next

- [Compression Strategy](./compression.md)
- [Object Database (ODB)](./odb.md)
- [takewhale gc](../cli/gc.md)
