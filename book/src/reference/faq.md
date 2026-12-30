# Frequently Asked Questions

This page answers common questions about Takewhale.
Each answer is short and links to the page with the full story.

## How is Takewhale different from Git LFS?

Git LFS adds large-file support to Git.
Takewhale is its own version control system, built for media and large files.

| | Takewhale | Git LFS |
|---|---|---|
| Needs Git | No | Yes |
| Splits files into chunks | Yes | No |
| Stores only the changed parts of a new version | Yes | No, it stores the whole file |
| Server-enforced file locks | Yes | Yes |

See [Takewhale and Git LFS](./vs-git-lfs.md) for the full comparison.

## Does Takewhale work with Git?

No.
Takewhale has its own object store, refs and network protocol.
You cannot push a Takewhale repository to a Git host.

You can use both in one folder: Git for code, Takewhale for media.
See [Moving Files into Takewhale](../advanced/migration.md).

## How large can a file be?

There is no set limit on file size.
Takewhale splits a large file into chunks of at most 64 MiB each.
The average chunk grows with the file, from 1 MiB to 8 MiB.

See [Large Files](../advanced/large-files.md) for chunk sizes and limits.

## Which storage should I use?

All backends behave the same for your work.
Pick the one that fits where your team already is.

| Backend | Good for |
|---------|----------|
| Local folder | One machine, or trying Takewhale out |
| Amazon S3 or an S3-compatible service | Cloud or self-hosted object storage |
| Azure Blob Storage (preview) | Teams already on Azure |
| Google Cloud Storage | Teams already on Google Cloud |

Put the storage in the same region as your machines.
See [Storage Backend Configuration](../guides/storage-config.md).

## How does Takewhale save space on new versions?

Takewhale splits each large file into chunks.
A chunk that already exists is not stored again.

For a chunk that changed a little, Takewhale may store only the difference.
It tries this only when the file is similar enough to an earlier one:

| File types | Similarity needed |
|------------|-------------------|
| PSD, AI, PDF, InDesign, EPS, Safetensors | 15% |
| Office files | 20% |
| Code and plain text | 85% |
| Most other types | 30% |

A chain of differences is at most 10 steps long, so reading stays fast.

`takewhale gc --repack` can also store some older versions as differences from newer ones.
It runs only when you ask for it. Today it adds no differences for most files ([why](../cli/gc.md#what---repack-does)).

See [Delta Compression](../guides/delta-compression.md).

## Which compression does Takewhale use?

Takewhale picks it from the file type.
You cannot change it, and there is no setting for it.

- Already compressed files, such as JPEG, PNG, MP4 and ZIP, are stored as is.
- Most other binary files use zstd.
- Text and code use Brotli.

See [File Formats](./file-formats.md#how-a-file-is-compressed) for the full table.

## How do I set my name for saved versions?

Takewhale uses the first of these that is set:

1. the `--author "Name <email>"` flag on `commit`,
2. `TAKEWHALE_AUTHOR_NAME` and `TAKEWHALE_AUTHOR_EMAIL`,
3. `[author]` in the repository's `.takewhale/config.toml`,
4. `[author]` in your user file `~/.takewhaleconfig`.

Takewhale never guesses a name.
With none of these set, `commit` stops and tells you what to do.

Set it once for every repository:

```bash
takewhale config set --global author.name "Your Name"
takewhale config set --global author.email you@example.com
```

## How do I undo a saved version?

**Revert** makes a new version that undoes an old one.
History stays as it was.

```bash
takewhale revert <commit>
```

**Reset** moves your branch back.
It changes history, so use it only on versions you have not pushed.

```bash
takewhale reset --soft HEAD~1   # keep your changes included
takewhale reset HEAD~1          # keep your changes, not included
takewhale reset --hard HEAD~1   # throw your changes away
```

To get one file back from an older version:

```bash
takewhale log --oneline
takewhale restore --source <commit> path/to/file.psd
```

> **Warning:** `reset --hard` and `restore` overwrite files on disk.
> Unsaved changes in those files are lost.
> Both ask first when something would be lost. In a script, add `--yes`.

## Can several people work on one repository?

Yes.
Each person pushes to and pulls from the same server:

```bash
takewhale push origin main
takewhale pull origin main
```

To stop two people editing the same binary file, lock it first:

```bash
takewhale lock create scenes/hero.blend
```

See [takewhale lock](../cli/lock.md).

## Is Windows on ARM supported?

There is no native ARM64 build in the releases yet.
The x64 build runs through Windows emulation, or you can build from source.
See [Windows ARM64](../installation/windows-arm64.md).

## See also

- [Configuration Reference](./config.md)
- [Environment Variables](./environment.md)
- [Performance](../guides/performance.md)
- [Troubleshooting](../guides/troubleshooting.md)
