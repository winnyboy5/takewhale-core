# Core Concepts

This page explains the few ideas everything else in Takewhale is built on. Read it first if the other architecture pages feel too deep.

## Objects: the four kinds of saved data

Takewhale saves your work as objects. An object is one saved piece of data with a fixed name. There are four kinds.

| Kind | What it holds |
|------|---------------|
| **Blob** | The bytes of one file. No name, no date |
| **Tree** | One folder: names, file modes and the objects inside |
| **Commit** | One saved version: its tree, its parent versions, the author, the date and the message |
| **Tag** | A named label on another object, with a message and an optional signature |

A commit points to a tree. A tree points to blobs and to more trees. This diagram shows one saved version.

```mermaid
flowchart LR
    C["Commit"] --> P["Parent commit"]
    C --> T["Tree: top folder"]
    T --> B1["Blob: poster.psd"]
    T --> B2["Blob: intro.mp4"]
    T --> ST["Tree: audio folder"]
    ST --> B3["Blob: theme.wav"]
```

Commits, trees and tags are stored in the postcard binary format. They are not text files.

## Object names come from content

Each object is named by the BLAKE3 hash of its uncompressed bytes. A hash is a fingerprint of the content. BLAKE3 gives 32 bytes, shown as 64 hex characters.

- The same content always gets the same name, so it is stored once.
- Changed content gets a new name, so nothing is ever overwritten.
- Takewhale checks the name against the content when it reads it back.

You can use a short form of a name, such as the first 7 characters, when it is unique:

```bash
takewhale show e578269
```

See [Content-Addressable Storage](./cas.md) and [BLAKE3 Hashing](./blake3.md).

## Big files become chunks

A file of 5 MiB or more is not stored as one blob. Takewhale splits it into chunks and keeps a manifest. A manifest is a list of the chunks in order.

- Chunk sizes are about 1 to 8 MiB on average, by file size.
- Takewhale cuts at points chosen by the content, or by the file's own structure for formats it knows.
- When you change part of a file, only the changed chunks are new.

See [Object Database](./odb.md).

## Similar chunks become differences

When a new chunk is close to a chunk already stored, Takewhale can store only the difference. This is called a delta. A delta is kept only when it is clearly smaller than the whole chunk.

See [Delta Encoding](./delta-encoding.md).

## Each piece is compressed by type

Takewhale picks the compression from the file type:

- Files that are already compressed, like MP4 or JPEG, are stored as they are.
- Text uses Brotli.
- Most other files use zstd.

You cannot change this in `config.toml`. See [Compression Strategy](./compression.md).

## References: names for versions

A reference is a small file that holds one commit name. References are not objects.

| Reference | Example | Points to |
|-----------|---------|-----------|
| Branch | `.takewhale/refs/heads/main` | The newest commit on `main` |
| Tag | `.takewhale/refs/tags/v1.0` | A tagged commit or tag object |
| Remote branch | `.takewhale/refs/remotes/origin/main` | Where `main` was on the server at the last fetch |
| `HEAD` | `.takewhale/HEAD` | The branch you are on |

A branch file holds 64 hex characters and a newline, so it is 65 bytes. Making a branch is cheap. See [Branch Model](./branching.md).

## What is inside the .takewhale folder

Every repository has a `.takewhale` folder at its top. This diagram shows its main parts.

```mermaid
flowchart TD
    R[".takewhale folder"] --> CFG["config.toml: settings"]
    R --> H["HEAD: current branch"]
    R --> REFS["refs: branches and tags"]
    R --> LOGS["logs: reflog history"]
    R --> IDX["index: staged files"]
    R --> OBJ["objects: all saved data"]
    OBJ --> NS["one folder per repository namespace"]
```

A new repository looks like this on disk:

```text
.takewhale/
├── config.toml          # settings
├── HEAD                 # the branch you are on
├── index                # files staged with takewhale add
├── refs/
│   ├── heads/main       # branches
│   ├── tags/            # tags
│   └── remotes/         # where server branches were at the last fetch
├── logs/                # reflog: where HEAD and branches have been
└── objects/
    └── <namespace>/     # repo_namespace from config.toml
        ├── LAYOUT       # storage layout version, "2"
        ├── objects/     # commits, trees and small blobs
        ├── chunks/      # chunks of big files
        └── manifests/   # chunk lists of big files
```

More folders appear when they are needed, such as `chunk-deltas/` and `packs/`. The repository namespace is set when you run `takewhale init`. It is the folder name unless you choose another. See [Content-Addressable Storage](./cas.md) for every folder.

## Merging versions

When you merge a branch, Takewhale compares three versions: yours, theirs and the newest version both share. That shared version is called the merge base.

| Case | What happens |
|------|--------------|
| Your branch has no new commits | Fast-forward: your branch moves forward. No merge commit |
| Only one side changed a file | That change is taken |
| Both sides made the same change | The change is taken once |
| Both sides changed the same file in different ways | A conflict is reported |

Takewhale compares whole files, not lines. For a text conflict, it writes both whole versions into the file between `<<<<<<< ours` and `>>>>>>> theirs` lines. For a binary file, such as a PSD or a video, it keeps your side in the working folder and writes no markers. You make the file you want, run `takewhale add` on it, then run `takewhale merge --continue`. `add` refuses a conflicted file that still holds those marker lines; pass `--keep-markers` to include it as it is.

You can also choose a strategy with `takewhale merge -s`:

| Strategy | What it does |
|----------|--------------|
| `recursive` | Default. Merges what it can and reports conflicts |
| `ours` | Takes your side for every conflict |
| `theirs` | Takes their side for every conflict |

`takewhale rebase` replays your commits on top of another branch instead. See [Media-Aware Merging](./media-merging.md).

## Cleaning up: garbage collection

Some objects stop being used, for example after you delete a branch. `takewhale gc` removes them.

1. **Mark.** Takewhale walks every branch, tag and recent reflog entry and marks what is still used. Reflog entries count for 90 days by default (`TAKEWHALE_GC_REFLOG_HORIZON_DAYS`).
2. **Sweep.** It deletes what is not marked.
3. **Repack.** Only with `--repack`. It moves loose objects into packs. Today it adds no differences for most files ([why](../cli/gc.md#what---repack-does)).

Safety rules:

- `gc --dry-run` shows what would happen and writes nothing.
- Anything written in the last `TAKEWHALE_GC_GRACE_SECS` seconds is kept. The default is 3600.
- If a used chunk list cannot be read, gc stops and deletes nothing.
- Only one gc runs per repository at a time. A second manual gc waits about 10 seconds, then fails with `gc_running`.

See [takewhale gc](../cli/gc.md).

## Read next

- [Object Database (ODB)](./odb.md)
- [Content-Addressable Storage](./cas.md)
- [Delta Encoding](./delta-encoding.md)
- [Compression Strategy](./compression.md)
- [Storage Backends](./storage-backends.md)
