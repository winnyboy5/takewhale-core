# takewhale sparse-checkout

`sparse-checkout` keeps only some folders or files of a repository on your disk. Use it when a project is large and you only work on part of it.

## When to use it

- You only need a few folders of a big project.
- Your disk is filling up with files you never open.
- You want the full set of files back after working on part.

## Usage

```bash
takewhale sparse-checkout set [--patterns] <PATTERN>...
takewhale sparse-checkout list
takewhale sparse-checkout disable
```

`ls` is another name for `list`.

## What is on your disk

This picture shows two folders included and two left out. All four stay in the repository.

```mermaid
flowchart LR
    R["Repository: all files"] --> A["assets/textures: on disk"]
    R --> B["assets/audio: on disk"]
    R -.-> C["assets/video: not on disk"]
    R -.-> D["docs: not on disk"]
```

- History and storage do not change. Sparse checkout only decides which files exist on your disk.
- No version, no other clone and no server is affected.
- `status` does not list a left-out file as deleted.
- Switching branch, merge, reset and clone never write a left-out file, and never delete one that is already on disk.

The patterns live in `.takewhale/info/sparse-checkout`. If that file is missing or empty, sparse checkout is off.

## Two kinds of pattern

| Kind | How to use | What a pattern means |
|---|---|---|
| Folder mode | the default | A folder path. Everything inside it is included. Files in the top folder are left out unless a pattern names them. |
| Pattern mode | `--patterns` | A glob, like in `.takewhaleignore`. A match means include, which is the opposite of an ignore file. |

## Subcommands

| Subcommand | What it does |
|---|---|
| `set <PATTERN>...` | Save the patterns and apply them now. Newly left-out files are deleted from disk. Newly included files are written. |
| `list` | Print the mode (`cone` for folder mode, or `pattern`) and the patterns. Prints `Sparse checkout is disabled (full working tree).` when it is off. |
| `disable` | Turn sparse checkout off and write every left-out file back. |

| Flag | What it does | Default |
|---|---|---|
| `--patterns` | On `set`: read each PATTERN as a glob, not a folder path. | Folder mode |
| `-q`, `--quiet` | Print only errors. | Off |

## Your unsaved work is safe

Before `set` changes anything, it looks for files with unsaved changes that would be deleted or overwritten. If it finds any, it refuses and leaves the old patterns in place. Save those files with `commit`, or set them aside with `stash push`, then run `set` again.

## Partial clones

In a partial clone (made with `clone --partial`), large files are left on the server until needed.

- `set` downloads the large files of newly included folders first. If the download fails, nothing changes.
- `disable` downloads the large files that were left out.
- `clone --partial --sparse <DIR>` never downloads large files outside the chosen folders.

## Examples

### Keep two folders

```bash
takewhale sparse-checkout set assets/textures assets/audio
```

Takewhale prints how many files it removed and added.

### Keep all PNG and WAV files

```bash
takewhale sparse-checkout set --patterns '*.png' '*.wav'
```

### See the active patterns

```bash
takewhale sparse-checkout list
```

### Get every file back

```bash
takewhale sparse-checkout disable
```

## Common errors

| Message | What to do |
|---|---|
| A refusal that lists files with unsaved changes | Save or stash those files, then run `set` again. |
| `No commits yet; patterns saved, nothing to materialize.` | This is not an error. The patterns apply once you save a version. |
| `Failed to remove '<path>'` or `Failed to materialize '<path>'` | Another program may have the file open. Close it and run the command again. |

## See also

- [takewhale clone](./clone.md): `--partial` and `--sparse`
- [takewhale status](./status.md): left-out files never show as deleted
- [takewhale branch](./branch.md): switching keeps the active patterns
