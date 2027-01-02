# takewhale add

`add` chooses which files go into your next saved version.
It copies their content into the repository and lists them in the staging area.

## When to use it

- You changed or made files and want to save them with `commit`.
- You deleted files and want the next version to drop them too (`--all` or `-u`).

## Usage

```bash
takewhale add [OPTIONS] [PATHS]...
```

`PATHS` can be files, folders or patterns such as `"*.psd"`. You must give paths, `--all` or `--update`.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `-A`, `--all` | Stage every new, changed and deleted file. | off |
| `-u`, `--update` | Stage changed and deleted files that are already tracked. New files are left out. | off |
| `--ignore-removal` | Stage new and changed files, but not deletions. | off |
| `--dry-run` | Show what would be staged. Changes nothing. | off |
| `-f`, `--force` | Add a file even if `.takewhaleignore` lists it. | off |
| `--keep-markers` | Add a conflicted file that still holds conflict markers. | off |
| `--verify` | Read back what is stored for the named files, also unchanged ones, and store again from the files whatever is missing or damaged. Slower: every named file is read in full. | off |
| `--no-chunking` | Store large files whole instead of in chunks. | chunking on |
| `--no-delta` | Do not store files as differences. | delta on |
| `--no-parallel` | Process one file at a time. | parallel |
| `-j`, `--jobs <JOBS>` | Number of worker threads. | CPU cores, at most 8 |
| `-q`, `--quiet` | Print less. | off |
| `-v`, `--verbose` | Print more, such as skipped unchanged files. | off |

The [global options](./README.md#options-every-command-takes) work too.
Setting `TAKEWHALE_DELTA_ENABLED=0` (or `false`) also turns delta off.

## What add does to a file

This picture shows what happens to each file you add.

```mermaid
flowchart LR
    F["Your file"] --> H["Hash the content"]
    H --> Q{"Already stored?"}
    Q -- yes --> I["Point to the stored copy"]
    Q -- no --> S["Compress and store<br/>(large files in chunks)"]
    S --> I
    I --> X["Listed in staging area"]
```

Identical content is stored once, however many files hold it.

## Examples

Add one file:

```bash
takewhale add hero.psd
```

```text
🔄 Staging files...
✅ Staged 1 file(s) (48.20 MiB)
```

In a terminal, a bar shows the bytes as large files are read.

Add several files, or a whole folder:

```bash
takewhale add image1.jpg image2.png video.mp4
takewhale add assets/
```

Add every change, deletions included:

```bash
takewhale add --all
```

See what would be staged first:

```bash
takewhale add --dry-run "*.psd"
```

Store a file again after `fsck` reported a missing or damaged piece of it:

```bash
takewhale add --verify plate.exr
```

The file in your working folder must be the saved version: its content is what is stored again. Content equal to the last commit makes no new version. A damaged piece inside a pack file is stored again as a separate copy, which is read first; the pack itself is left as it is for `fsck --repair`.

Use 4 worker threads:

```bash
takewhale add -j 4 "*.psd"
```

## Ignore files with .takewhaleignore

Put a `.takewhaleignore` file in the repository root. It uses the same pattern style as `.gitignore`.

```text
# Temporary files
*.tmp
*.bak

# Build output
build/
dist/

# System files
.DS_Store
Thumbs.db

# Keep this one even though *.tmp matches it
!important.tmp
```

`add --all` skips ignored files quietly. Naming an ignored file prints a warning instead:

```text
'important.tmp' is ignored by .takewhaleignore — use --force to override
```

Add it anyway with `takewhale add --force important.tmp`.

## Files that cannot be tracked

Takewhale stores every file under its path inside the repository. Some files cannot be stored that way:

- On Windows, a name that ends in a dot or a space, such as `shot.v1.`. Windows drops that last character.
- A symbolic link that points outside the repository.

`add` names each such file, stages everything else, and exits with status 1. The file still shows in `status`, so it is never lost from view.

To fix it, rename the file and add it again. For a link, add a rule to `.takewhaleignore` to stop the warning.

## Repositories that hold an unsafe path

Versions made by older releases may hold a full path, such as `//?/D:/work/file.txt`, or a path with `..`. `commit`, `merge`, `rebase`, `cherry-pick`, `revert` and `stash` refuse to build on such a version. The message names the path.

To fix it:

1. Run `takewhale add --all`. It drops the bad entry and adds the file again under its proper path, if the file still exists.
2. Run `takewhale commit`.

If the bad path is only in the staging area, `takewhale reset -- PATH` also removes it. `add` names every path it fixed, even with `--quiet`. The old version stays in history, so `fsck` keeps reporting it.

## Common errors

| Message | What to do |
|---|---|
| `Nothing specified, nothing added.` | Give a path, `--all` or `--update`. |
| `<path>: path does not exist` | Check the spelling. A deleted tracked file is fine: it stages the deletion. |
| `<n> file(s) could not be tracked and were not staged` | See [Files that cannot be tracked](#files-that-cannot-be-tracked). |
| `No files were staged` | The paths you named matched nothing to stage. |

A case-only rename, such as `Hero.txt` to `hero.txt`, stages the old name as deleted, on every system. A version cannot hold two names that differ only by letter case. Keep one name and run `takewhale add --all`.

## See also

- [status](./status.md): see what is staged.
- [commit](./commit.md): save the staged files.
- [reset](./reset.md): take a file out of the staging area.
