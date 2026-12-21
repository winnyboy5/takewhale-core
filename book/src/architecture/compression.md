# Compression Strategy

Takewhale compresses each stored piece to save space. Read this page to see which method it picks for each kind of file, and why there is nothing to set.

The code is in `crates/takewhale-compression/`. The part that chooses is called `SmartCompressor`.

## How the method is chosen

Takewhale looks at the file type, from the file name and from the first bytes of the file. Then it picks a method and a level. This diagram shows the choice.

```mermaid
flowchart TD
    IN["Piece to store"] --> T["Find the file type"]
    T --> Q{"Already compressed?"}
    Q -->|"yes"| STORE["Store as is"]
    Q -->|"no, text"| BR["Brotli"]
    Q -->|"no, other"| ZS["zstd"]
    BR --> SM{"Smaller than before?"}
    ZS --> SM
    SM -->|"no"| STORE
    SM -->|"yes"| KEEP["Keep compressed"]
```

If compressing does not make a piece smaller, Takewhale stores it as is. This often happens with files that hold JPEG images inside.

## Which file types get which method

| File types | Method | Level |
|------------|--------|-------|
| JPEG, PNG, GIF, WebP, AVIF, HEIC, GPU textures | Store | none |
| MP4, MOV, AVI, MKV, WebM, FLV, WMV, MPG, MXF | Store | none |
| MP3, AAC, Ogg, Opus | Store | none |
| ZIP, GZ, 7Z, RAR, Parquet | Store | none |
| Word, Excel, PowerPoint, OpenDocument, InDesign | Store | none |
| TIFF, BMP, RAW, EXR, HDR, DPX | zstd | Best |
| WAV, AIFF | zstd | Best |
| 3D models (OBJ, FBX, GLB, STL, PLY, DAE and others) | zstd | Best |
| FLAC, ALAC | zstd | Default |
| PDF, SVG, EPS, Illustrator, TAR, SQLite | zstd | Default |
| Project files: Photoshop, After Effects, Premiere, Resolve, Blender, Maya, Houdini, DAW and game engine projects | zstd | Default |
| ML datasets, models and checkpoints | zstd | Fast |
| ML inference and deployment models | zstd | Default |
| Text, JSON, XML, YAML, TOML, CSV | Brotli | Default |
| Anything else | zstd | Default |

Text of 500 MiB or more uses zstd Default instead of Brotli, because Brotli is too slow at that size.

Chunks inside video files get their own choice per stream. For example, an audio stream inside a video can be compressed even when the video stream is stored as is.

## What the levels mean

| Level | zstd | Brotli |
|-------|------|--------|
| Fast | 1 | 4 |
| Default | 3 | 9 |
| Best | 19 | 11 |

Best stops at zstd 19 on purpose. Levels 20 to 22 need about 1 GB of memory per worker. On a 16 GB machine they ran out of memory during a parallel `add`, for less than 0.5% extra saving on media.

## Methods in the code

`CompressionAlgorithm` has four values:

- `None`: stored as is.
- `Zlib`: kept only for Git-format objects.
- `Zstd`: the general method.
- `Brotli`: for text.

Each stored piece starts with a few bytes that say which method made it. Takewhale reads these bytes to undo the compression.

Differences between versions are a separate step. See [Delta Encoding](./delta-encoding.md).

## Encryption comes after compression

If you turn on encryption with `takewhale key init`, each piece is compressed first and then sealed. A sealed piece starts with the bytes `MGEN`, so Takewhale never mistakes it for a compressed one. See [Security](./security.md).

## There is nothing to configure

You cannot choose the method or level in `config.toml`.

An old `[compression]` section from earlier versions is still accepted. Takewhale ignores it, logs a warning that names it, and drops it the next time it writes the file.

## Measured results

Measured savings per file type are in `BENCHMARKS.md` in the repository. Each number there names its source. Compression alone gains little on files that are already compressed, such as JPEG and ZIP. Their savings come from repeated chunks between versions.

## Read next

- [Delta Encoding](./delta-encoding.md)
- [Object Database (ODB)](./odb.md)
