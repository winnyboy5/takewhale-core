# Object Database (ODB)

The object database is where Takewhale keeps every saved file, folder and version. Read this page to see how a file turns into stored pieces, and how Takewhale reads them back safely.

The code is in `crates/takewhale-versioning/src/odb/`.

## What the object database does

- It stores each object under the BLAKE3 hash of its uncompressed bytes.
- It splits big files into chunks and stores a chunk list for each.
- It stores similar chunks as differences when that saves space.
- It compresses each piece by file type, and encrypts it if you turned encryption on.
- It checks the hash of everything it reads back.

## How a file is stored

When you run `takewhale add`, the file takes one of two paths. This diagram shows both.

```mermaid
flowchart TD
    F["Your file"] --> S{"5 MiB or more?"}
    S -->|"no"| SMALL["One blob object"]
    S -->|"yes"| CUT["Cut into chunks"]
    CUT --> SEEN{"Chunk already stored?"}
    SEEN -->|"yes"| REUSE["Reuse it"]
    SEEN -->|"no"| D["Store whole or as a difference"]
    D --> LIST["Chunk list: the manifest"]
    REUSE --> LIST
    SMALL --> PACK["Compress, then encrypt if on"]
    LIST --> PACK
```

- **Small files** (under 5 MiB) become one blob. Some types, like text and PSD, can be stored as a difference from an earlier version.
- **Big files** (5 MiB or more) are cut into chunks. Each chunk is named by its own hash. The file keeps one name: the hash of the whole file. Its manifest is stored under that name.

## How chunks are cut

Takewhale chooses the cut points in one of three ways:

- **By content.** FastCDC finds cut points from the bytes. A small edit moves only nearby cuts.
- **By structure.** For formats it can read, such as MP4, MOV, MKV, AVI, GLB and FBX, it cuts along the file's own parts.
- **Fixed size.** Used for `.safetensors` data when `TAKEWHALE_TENSOR_DELTA=1` is set.

Chunk sizes depend on file size. You cannot change them in `config.toml`.

| File size | Average chunk | Smallest | Largest |
|-----------|---------------|----------|---------|
| Up to 100 MB | 1 MiB | 512 KiB | 4 MiB |
| 100 MB to 10 GB | 2 MiB | 1 MiB | 8 MiB |
| 10 GB to 100 GB | 4 MiB | 1 MiB | 16 MiB |
| Over 100 GB | 8 MiB | 1 MiB | 32 MiB |

PDF-based and layered design files (PSD, PSB, AI, EPS, PDF, INDD and similar) always use the smallest row. Small chunks find unchanged parts again after an insert.

You can turn chunking or differences off for one `add`:

| Flag | What it does |
|------|--------------|
| `--no-chunking` | Stores big files as one blob |
| `--no-delta` | Stores every piece whole |

## Where each kind of data lives

Inside the repository namespace, each kind of data has its own folder. The namespace is `repo_namespace` in `.takewhale/config.toml`.

| Folder | What it holds |
|--------|---------------|
| `objects/` | Commits, trees, tags and small blobs |
| `chunks/` | Chunks of big files, stored whole |
| `chunk-deltas/` | Chunks stored as a difference, each with a `.meta` file naming its base |
| `manifests/` | The chunk list of each big file |
| `deltas/` | Whole objects stored as a difference, each with a `.meta` file |
| `packs/` | Packs: many objects or chunks in one file |
| `bitmaps/` | Reachability bitmaps that speed up gc |
| `LAYOUT` | The storage layout version (`2`) and the repository id |

See [Content-Addressable Storage](./cas.md) for the folder shape on disk.

## How data is read back

Reading runs the same steps in reverse.

1. Find the piece: as a loose file, as a difference, or inside a pack.
2. Undo the encryption, if any, and the compression.
3. If it is a difference, rebuild it from its base. Bases can chain, up to 10 steps.
4. If it is a big file, join its chunks in manifest order.
5. Hash the result. If the hash does not match the name, stop with "Object integrity check failed".

A broken object is never handed on as if it were good.

## Memory caches

Takewhale keeps recent pieces in memory to avoid reading them twice. Both caches are limited by size in bytes.

| Cache | What it holds | Default | Setting |
|-------|---------------|---------|---------|
| Object cache | Objects up to 10 MiB each | 512 MiB | `TAKEWHALE_ODB_CACHE_MB` (`0` turns it off) |
| Base chunk cache | Chunks used as bases for differences | 128 MiB | `TAKEWHALE_CHUNK_CACHE_BYTES` |

The caches live only while the command runs. There is nothing to clear.

## Old versions of big files as differences

`takewhale gc --repack` can shrink old versions of big chunked files. Since 0.9.0-rc.1, it can store an old version as one difference from the next newer version. Today it adds no differences for most files ([why](../cli/gc.md#what---repack-does)).

- The difference goes to `deltas/<oid>`. A `.meta` file next to it names the base and the size.
- The old manifest is deleted last. A reader always finds either the manifest or a complete difference.
- A chain of these is at most 4 deep.
- A difference is kept only if it is smaller than the chunks that only that version uses.
- With remotes set up, only a version that every remote already has is changed.
- The freed chunks wait out `TAKEWHALE_GC_GRACE_SECS` (default 3600). A later `gc` deletes them.

`push` sends such a version as normal chunks, so a server never stores these differences. `takewhale fsck --full` lists and checks them.

## Locks that keep gc safe

| Lock file | What it does |
|-----------|--------------|
| `.takewhale/gc.lock` | Only one gc runs at a time in a repository |
| `.takewhale/chunks.lock` | Writers share it. The chunk sweep takes it alone, so a chunk being reused is never deleted |

## Checking and repairing

```bash
# Check that every object reads back and history is complete
takewhale fsck

# Slower full check, including objects nothing uses
takewhale fsck --full

# Fix what can be fixed locally
takewhale fsck --repair
```

`fsck --repair` also flattens a chain of differences that is too deep. It stores the chunk whole again.

## Read next

- [Content-Addressable Storage](./cas.md)
- [Delta Encoding](./delta-encoding.md)
- [Compression Strategy](./compression.md)
- [Cloud Packs](./cloud-packs.md)
