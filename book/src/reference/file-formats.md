# File Formats

This page has two parts.
The first part shows how Takewhale treats each kind of file you save.
The second part describes the files Takewhale writes inside `.takewhale/`.

Read the first part to know what to expect for your media.
Read the second part only if you build tools that read a repository directly.

## Part 1: How Takewhale treats your files

Takewhale looks at the file extension, in lower case.
The extension decides three things:

1. whether the file is split into chunks,
2. how each chunk is split,
3. how it is compressed.

The diagram shows the path a file takes on `takewhale add`.

```mermaid
flowchart LR
    A[File] --> B{"Big enough<br/>to split?"}
    B -->|no| C["Store whole"]
    B -->|yes| D{"Format-aware<br/>chunker?"}
    D -->|yes| E["Split at the<br/>file's own structure"]
    D -->|no| F["Split by content"]
    C --> G["Compress by type"]
    E --> G
    F --> G
```

### When a file is split into chunks

A chunk is a piece of a file, named by its hash.
Only larger files are split.

| File types | Split when the file is larger than |
|------------|-----------------------------------|
| Text and data: `csv`, `json`, `jsonl`, `txt`, `xml`, `yaml`, `yml`, `toml` | 5 MiB |
| ML data and models: `parquet`, `arrow`, `npy`, `npz`, `hdf5`, `h5`, `pt`, `pth`, `safetensors`, `ckpt`, `onnx`, `gguf`, `bin` and similar | 5 MiB |
| Video: `mp4`, `mov`, `avi`, `mkv`, `webm`, `flv`, `wmv`, `mpg`, `mpeg`, `m4v`, `3gp` | 5 MiB |
| Raw images: `psd`, `tif`, `tiff`, `bmp`, `exr`, `hdr`, `raw` | 5 MiB |
| Page layouts: `ai`, `ait`, `indd`, `idml`, `indt`, `eps`, `pdf` | 5 MiB |
| Office files: `docx`, `xlsx`, `pptx`, `odt`, `ods`, `odp` | 5 MiB |
| Archives without compression: `tar`, `cpio`, `iso`, `dmg` | 5 MiB |
| Project files: `aep`, `prproj`, `drp`, `fcpbundle` | 10 MiB |
| Lossless audio: `wav`, `flac`, `aiff`, `alac` | 10 MiB |
| 3D: `glb`, `gltf`, `obj`, `fbx`, `blend`, `usd`, `usda`, `usdc` | 10 MiB |
| Any other type | 10 MiB |
| Already compressed: `jpg`, `jpeg`, `png`, `webp`, `gif`, `avif`, `heic`, `mp3`, `aac`, `ogg`, `opus`, `zip`, `gz`, `bz2`, `xz`, `7z`, `rar`, `tgz` | never |

`takewhale add --no-chunking` turns splitting off for one command.

### How a file is split

Most files are split by their content.
The cut points follow the bytes, so an edit moves only nearby cuts.
Some formats have their own chunker that cuts at the file's inner structure.

| Formats | How they are split |
|---------|--------------------|
| `mp4`, `mov`, `m4v`, `m4a`, `3gp` | One chunk per video frame of 256 KiB or more. The rest is split by content. Works at any file size. |
| `mkv`, `webm`, `mka`, `mk3d` | At Matroska elements |
| `avi` | At RIFF chunks |
| `glb`, `gltf` | At glTF sections |
| `obj`, `stl`, `ply`, `blend` | At the format's own blocks |
| `fbx` | By content. The FBX chunker is off unless `TAKEWHALE_CHUNK_FBX=1`. |
| `pdf`, `ai`, `fig`, `sketch`, `xd`, `idml` | Cut at inner streams, then by content inside each stream. Off with `TAKEWHALE_STREAM_CUTS=0`. |
| `psd`, `psb`, `pdf`, `eps`, `ai`, `indd`, `indt`, `fig`, `sketch`, `xd`, `aep`, `prproj`, `mb` | By content, with small chunks (about 1 MiB) so edits stay cheap |
| Everything else | By content. See [Large Files](../advanced/large-files.md#how-big-is-a-chunk) for sizes. |

Format-aware chunkers fall back to content splitting for files over 100 MiB.
Change that with `TAKEWHALE_CONTAINER_CHUNK_CAP_MB`.
The MP4 family has no such cap.

### How a file is compressed

Takewhale picks the compression from the file type.
You cannot change it.

| Compression | File types |
|-------------|------------|
| None (stored as is) | JPEG, PNG, GIF, WebP, AVIF, HEIC, GPU textures (`dds`, `ktx`, `ktx2`, `astc`, `pvr`, `basis`), all video (`mp4`, `mov`, `avi`, `mkv`, `webm`, `flv`, `wmv`, `mpg`, `mxf`, `3gp`), compressed audio (`mp3`, `aac`, `m4a`, `ogg`, `opus`, `wma`), archives (`zip`, `gz`, `7z`, `rar`, `bz2`, `xz`, `zst`, `jar`, `apk`, `usdz`), Parquet and Arrow, Office files, InDesign |
| zstd, strong (level 19) | TIFF, BMP, camera RAW, EXR, HDR, DPX, WAV, AIFF, 3D files (`stl`, `obj`, `fbx`, `glb`, `gltf`, `ply`, `dae`, `abc`, `3ds`, `usd`) |
| zstd, normal (level 3) | PSD, Illustrator, PDF, SVG, EPS, FLAC, ALAC, TAR, SQLite, project files (After Effects, Premiere, Resolve, Blender, Maya, 3ds Max, Cinema 4D, Houdini, DAWs, CAD, game engines), ML inference models, and any unknown type |
| zstd, fast (level 1) | ML data and checkpoints (`npy`, `npz`, `h5`, `safetensors`, `pkl`, `pt`, `pth`, `ckpt`, `bin`) |
| Brotli | Text and code, JSON, XML, YAML, TOML, CSV. Files of 500 MB or more use zstd instead. |

If compressing does not make the data smaller, Takewhale stores it as is.

## Part 2: What is inside `.takewhale/`

> **Warning:** These files are internal.
> They may change between versions. Use the `takewhale` command to change a repository.

### The repository folder

A new repository looks like this:

```
.takewhale/
├── HEAD                 the current branch
├── config.toml          settings (see Configuration Reference)
├── index                files included in the next version
├── logs/                history of where each branch pointed
├── refs/
│   ├── heads/           one file per branch
│   ├── tags/            one file per tag
│   └── remotes/         last known server branches
├── objects/             the object store (local storage only)
├── info/sparse-checkout sparse checkout patterns, when used
└── stats/               transfer statistics, when used
```

### The object store

Local storage lives in `.takewhale/objects/`.
Cloud storage uses the same layout inside the bucket.

```
<storage root>/
└── <repo_namespace>/
    ├── LAYOUT
    ├── objects/<ab>/<cd>/<hash>       commits, folders, files
    ├── chunks/<ab>/<cd>/<hash>        pieces of large files
    ├── chunk-deltas/<ab>/<cd>/<hash>  chunks stored as differences
    ├── manifests/<ab>/<cd>/<hash>     chunk lists of large files
    ├── deltas/<ab>/<cd>/<hash>        files stored as differences
    ├── packs/<ab>/<pack id>           bundles of chunks
    └── bitmaps/<commit>.bitmap        reachability index
```

- `<ab>` and `<cd>` are the first and second pairs of hex digits of the hash.
- `<repo_namespace>` lets one bucket hold many repositories.
- `LAYOUT` holds the layout version and the repository id, for example `2 3b335090a0303047`.

Takewhale checks `LAYOUT` every time it opens the store.
A wrong version, or a different repository id, stops with an error.
Two repositories with the same namespace can then be told apart with `TAKEWHALE_REPO_NAMESPACE`.

### Hashes

Takewhale uses BLAKE3 for every hash.
A hash is 32 bytes, shown as 64 hex digits.
Objects and chunks are named by the hash of their content before compression.

### Saved objects

Commits, folders and tags are stored in the postcard binary format.

| Object | Fields |
|--------|--------|
| Commit | `tree`, `parents`, `author`, `committer`, `message` |
| Folder (tree) | A sorted map of entries. Each entry has `name`, `mode` and `oid`. |
| Tag | `target`, `target_type`, `name`, `tagger`, `message`, `signature` |

- `author`, `committer` and `tagger` each hold a name, an email and a time.
- A folder entry's `mode` is a normal file, a program, a link or a folder.
- A tag's `signature` is an optional SSH signature.

### Chunk manifests

A manifest lists the chunks of one large file.
It starts with the 4 bytes `MGCM` and the version byte `2`.
Then comes the list in postcard format.
The last 32 bytes are a BLAKE3 checksum of everything before them.
A manifest whose checksum does not match, or that has extra bytes, counts as damaged, and `fsck --repair` mends it.
This version reads only version 2.
A manifest made by 0.9.x (version `1`, no checksum) gives the error "was made by Takewhale 0.9.x": create the project again.
`fsck --repair` never moves such a manifest, and a server refuses to store one.

| Field | What it holds |
|-------|---------------|
| `chunks` | Each chunk in order: `id`, `offset`, `size`, `chunk_type`, `codec_hint` |
| `total_size` | Size of the whole file |
| `filename` | The file name, if known |

A file stored as a difference has `deltas/<hash>` and `deltas/<hash>.meta`.
The `.meta` holds `base:<hash>`, then `:depth:<n>` and `:size:<n>` if present, and at most one newline.
Any other byte in it counts as damage.

A chunk stored as a difference sits next to the chunk store, in `chunk-deltas/`.
These differences start with the bytes `ZD`.
With `TAKEWHALE_TENSOR_DELTA=1`, `.safetensors` chunks may use a second kind that starts with `XP`.
Versions before 0.6.0-rc.1 stop with an error on `XP` data. They never misread it.

### Refs and HEAD

A branch file holds one 64-digit hash and a newline.
`HEAD` holds either `ref: refs/heads/main` or a hash, when no branch is checked out.

### Reachability bitmaps

A bitmap lists every object reachable from one commit.
It makes transfers faster.
A missing or broken bitmap is never an error, because Takewhale can walk the history instead.
`gc` rebuilds bitmaps for current branches.

### Sparse checkout patterns

`.takewhale/info/sparse-checkout` holds one pattern per line.
Lines that start with `#` are comments.
An empty or missing file means every file is checked out.

### Temporary files

Takewhale writes a file to a temporary name ending in `.mgtmp`, then renames it.
So a crash never leaves half a file under its real name.
A leftover `.mgtmp` file is safe to delete.

### Transfer statistics

`push`, `pull`, `fetch` and `clone` write a small JSON file to `.takewhale/stats/`.
The name is `<date>_<time>_<operation>.json`.
Takewhale keeps the newest 100 and deletes older ones.
You may delete them at any time.

## See also

- [Configuration Reference](./config.md)
- [Large Files](../advanced/large-files.md)
- [Compression](../architecture/compression.md)
- [Object Database](../architecture/odb.md)
