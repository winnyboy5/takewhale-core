# Takewhale and Git LFS

This page compares Takewhale with Git LFS, the Git extension for large files.
Read it when you choose a tool for media, or plan a move from one to the other.

Both tools keep large files out of a normal Git history.
They do it in different ways, and each suits different teams.

## How each one works

**Git LFS** adds large-file support to Git.
Git keeps a small pointer file for each large file.
The real file goes to a separate LFS store.

**Takewhale** is its own version control system.
It does not use Git, and Git cannot read its repositories.
It splits large files into chunks and stores each chunk once.

The diagram shows where a large file goes in each tool.

```mermaid
flowchart LR
    subgraph GL["Git LFS"]
        A1[File] --> A2["Pointer in Git"]
        A1 --> A3["Whole file<br/>in LFS store"]
    end
    subgraph TW["Takewhale"]
        B1[File] --> B2["Chunks"]
        B2 --> B3["Each new chunk<br/>stored once"]
    end
```

## Side by side

| Topic | Takewhale | Git LFS |
|-------|-----------|---------|
| Needs Git | No | Yes |
| Works with Git hosts and Git tools | No | Yes |
| Commands | `takewhale add`, `commit`, `push` | `git add`, `commit`, `push` |
| How a new version is stored | Only new chunks. Similar chunks may be stored as differences. | The whole new file |
| Same content in two files | Shared chunks are stored once | Stored once only if the whole file is identical |
| Compression | Chosen by file type. Already compressed files are stored as is. | None by default |
| File locking | Yes, enforced by the Takewhale server | Yes, with `git lfs lock` |
| Get only some files | `clone --partial`, `clone --sparse`, `download` | `git lfs pull --include` |
| Where files are kept | A Takewhale server, with a local disk or cloud storage behind it | An LFS store on a Git host or your own server |

## Where Takewhale helps

- **Many versions of big, uncompressed files.**
  A small edit to a PSD, WAV or 3D file stores only the changed chunks.
  See the measured savings in [Moving Files into Takewhale](../advanced/migration.md#how-much-space-you-save).
- **Video edits.**
  MP4 and MOV files are split at frames, so an edited cut reuses the frames that did not change.
- **No Git needed.**
  Artists can use Takewhale and its desktop app without learning Git.
- **Large repositories.**
  `clone --partial` downloads large files only when they are needed.

## Where Git LFS helps

- **Code and assets in one repository.**
  Everything lives in Git, with one history.
- **Git hosts and tools.**
  Most Git hosting services and Git tools understand Git LFS.
- **A Git-based team.**
  The commands are the ones your team already knows.

## Where neither saves space

Files that are already compressed save almost nothing in either tool.
This includes JPEG, PNG, MP3, FLAC and most finished video.
Two separate encodes of the same footage share no bytes, so they do not share chunks either.

## Which one to pick

| Your situation | A good fit |
|----------------|------------|
| Code with a few small assets | Git, with or without Git LFS |
| You must stay inside Git and your Git host | Git LFS |
| A media-first team: games, VFX, video, 3D | Takewhale |
| Many versions of large, uncompressed files | Takewhale |
| Storage cost matters and you host your own storage | Takewhale |

## Use both together

Many teams keep code in Git and media in Takewhale, in the same folder.
Tell Takewhale to skip the Git folder and the code folders:

```bash
printf '.git/\nsrc/\n' > .takewhaleignore
```

```bash
# Code
git add src/feature.py
git commit -m "Add feature"

# Media
takewhale add assets/scene.psd
takewhale commit -m "Update scene"
```

See [Moving Files into Takewhale](../advanced/migration.md) for the full steps.

## See also

- [FAQ](./faq.md)
- [Large Files](../advanced/large-files.md)
- [Delta Compression](../guides/delta-compression.md)
- [Storage Backend Configuration](../guides/storage-config.md)
