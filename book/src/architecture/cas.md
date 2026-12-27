# Content-Addressable Storage

Content-addressable storage means Takewhale finds data by what it is, not by where it is. Read this page to understand why nothing is stored twice and how damage is caught.

## Name by content, not by place

A normal folder finds a file by its path, such as `shots/intro.mp4`. Takewhale finds a piece of data by its hash. The hash is a fingerprint of the bytes, made with BLAKE3.

- Same bytes, same name. The data is stored once.
- Different bytes, different name. Old data is never overwritten.
- When Takewhale reads data back, it hashes it again. A mismatch means damage, and Takewhale stops.

The hash is taken over the uncompressed bytes. Compression and encryption do not change the name.

## From a file to stored pieces

This diagram shows how one big file becomes named pieces.

```mermaid
flowchart LR
    F["intro.mp4"] --> H["Hash whole file"]
    F --> C["Cut into chunks"]
    C --> CH["Hash each chunk"]
    CH --> CS["chunks folder"]
    H --> M["Manifest: list of chunk hashes"]
    CH --> M
    M --> MS["manifests folder"]
```

1. Takewhale hashes the whole file. That hash is the file's name.
2. It cuts the file into chunks and hashes each one.
3. It stores each new chunk under its own hash.
4. It stores the manifest under the file's name.

A small file skips the chunks. It is stored as one blob under its own hash.

## Names you can type

A full name is 64 hex characters:

```text
e578269adc4c94bc8e782187ee5c42d38432f39bd7bf0385d1cc22b334af7fb9
```

You can type the first few characters instead, as long as no other name starts the same way:

```bash
takewhale show e578269
```

## How the folders look on disk

On your own disk, Takewhale splits each folder by the first characters of the hash. This keeps any one folder from holding millions of files. This diagram shows the layout inside `.takewhale/objects/`.

```mermaid
flowchart TD
    ROOT[".takewhale/objects"] --> NS["Namespace folder"]
    NS --> L["LAYOUT file"]
    NS --> O["objects/e5/78/full hash"]
    NS --> C["chunks/1d/2f/full hash"]
    NS --> CD["chunk-deltas/ab/cd/full hash"]
    NS --> M["manifests/c7/a1/full hash"]
    NS --> D["deltas/9f/03/full hash"]
    NS --> P["packs/aa/pack name"]
```

The rule is the same for every folder: two levels, two hex characters each, taken from the hash. Packs use one level only. A `.meta` file sits next to the data file it describes.

In a cloud bucket, keys are flat, for example `myrepo/chunks/<hash>`. Buckets do not need the split. You can put a `prefix` in front of every key in the storage settings.

## The namespace and the LAYOUT file

Every key starts with the repository namespace. This lets one folder or bucket hold many repositories without mixing them up.

- The namespace is `repo_namespace` in `.takewhale/config.toml`. `takewhale init` sets it to the folder name.
- Do not change it after init. Every key was written under it. A new namespace makes all old data unreachable.

The `LAYOUT` file holds the layout version and the repository id, for example `2 2ef32aac0ec5b5c4`.

- If a program expects a different layout version, it stops at once. It does not write keys the other side cannot find.
- If a second repository lands on the same namespace, it is refused. The two are never merged by accident.

## Where a chunk can be

A chunk has one name but can live in two places. On a server, many chunks are bundled into packs. This diagram shows how a chunk is found.

```mermaid
flowchart TD
    Q["Need a chunk"] --> LOOSE{"In the chunks folder?"}
    LOOSE -->|"yes"| GET["Read it"]
    LOOSE -->|"no"| IDX["Ask the pack index"]
    IDX --> FOUND{"Found in a pack?"}
    FOUND -->|"no"| MISS["Missing: fsck reports it"]
    FOUND -->|"yes"| RANGE["Read only that slice of the pack"]
    RANGE --> CHECK["Check its hash"]
    CHECK --> GET
```

A chunk that is not in `chunks/` is usually packed, not lost. Packing does not change its name. See [Cloud Packs](./cloud-packs.md).

## Can two files get the same name by chance?

In practice, no. BLAKE3 has 2^256 possible names. No two different inputs with the same BLAKE3 hash have ever been found.

## Read next

- [BLAKE3 Hashing](./blake3.md)
- [Object Database (ODB)](./odb.md)
- [Cloud Packs](./cloud-packs.md)
