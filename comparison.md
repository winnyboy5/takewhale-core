# How Takewhale compares

This page compares Takewhale with Git LFS and Perforce Helix Core. Read it when
you choose a version control tool for large media files.

The Takewhale column is checked against this repository. The other columns come
from the public documentation of each tool. This repository does not test them.

> **Note:** Earlier versions of this page also listed prices, speed tests and
> other tools. Those numbers had no source in this repository, so they were
> removed.

## The main difference

The picture shows how each tool stores a second version of a large file.

```mermaid
flowchart LR
    V["New version of a file"] --> T["Takewhale: stores changed chunks"]
    V --> L["Git LFS: stores a full copy"]
    V --> P["Perforce: stores per file"]
```

- **Takewhale** splits a file into chunks. A chunk that did not change is
  stored once. A chunk that changed a little can be stored as a difference.
- **Git LFS** keeps one full copy of each version of a file.
- **Perforce** keeps versions per file on its server.

## Features side by side

| Feature | Takewhale | Git LFS | Perforce Helix Core |
|---------|-----------|---------|---------------------|
| Splits files into chunks | Yes, content-defined chunks | No | No |
| Stores a repeated chunk once | Yes | No | No |
| Stores small changes as differences | Yes, per chunk | No | For text files |
| Compresses by file type | Yes | No | Not stated here |
| Works offline: save, branch, merge | Yes | Yes, through Git | No, needs the server |
| Rebase, cherry-pick, stash, bisect | Yes | Yes, through Git | Not stated here |
| File locks | Yes, on the server | Yes | Yes |
| Partial clone | Yes, `clone --partial` | Not stated here | Not stated here |
| At-rest encryption | Yes, per repository | Not stated here | Not stated here |
| Self-hosted server | Yes, `takewhale-server` | Yes, an LFS server | Yes |
| Desktop app | Yes | Not stated here | Yes |
| Source available | Yes, BUSL-1.1 | Yes, MIT | No |

"Not stated here" means this page makes no claim. Check that tool's own
documentation.

## What Takewhale has measured

These facts have a source in this repository.

| Fact | Value | Source |
|------|-------|--------|
| Largest single file tested | 19.3 GiB | `CHANGELOG.md`, 0.5.0-rc.1 |
| Savings on a local mixed corpus | 55.3% (1,092.5 MB stored as 488.8 MB) | `dev-tests/dedup-baseline.json` |
| Savings on a mixed cloud corpus | 26.3% to 26.5% | `CHANGELOG.md`, 0.2.8-beta.1 |
| Video insert edit, new bytes stored | 1.4 MB instead of 53.9 MB | `CHANGELOG.md`, 0.5.0-rc.1 |
| Creative histories, Takewhale vs Git LFS | 61% less (2,041 MB vs 5,270 MB, 9 formats) | `dev-tests/benchmarks/RESULTS.md` |
| Creative histories, Takewhale vs plain Git after `git gc` | 35% more (2,041 MB vs 1,514 MB) until #254 is fixed | `dev-tests/benchmarks/RESULTS.md` |

See [BENCHMARKS.md](BENCHMARKS.md) for every measured result and how to run
the tests yourself.

## Storage services

Takewhale can keep its data in these places:

- A local folder
- AWS S3
- MinIO and other S3-compatible services
- Azure Blob Storage
- Google Cloud Storage

When the storage service allows it, the client uploads and downloads straight
from storage with signed links. Otherwise the data goes through the server.

## Merging media files

When two branches change the same media file, no tool can join the two
versions byte by byte.

- **Takewhale** stops with a conflict. Your branch's file stays in the folder.
  You pick which version to keep.
- **Git LFS** and **Perforce** also need you to pick one version.

To look inside an image, video, audio, PSD or 3D file before you choose, run:

```bash
takewhale media info art/hero.psd
```

## When Takewhale may not fit

- **You need plugins for content tools.** Takewhale has no plugins for tools
  such as Maya or Houdini yet.
- **You need a hosted service.** This repository contains the server you run
  yourself. It does not include a hosted service.
- **You need version 1.0 stability.** Takewhale is a release candidate.
  Large breaking changes may happen before 1.0.
