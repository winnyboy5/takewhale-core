# takewhale reset

`reset` moves your branch back to an older version, or unstages files. Use it to undo versions you have not pushed yet.

## When to use it

- You saved a version too early and want to redo it.
- You want to throw away your last few versions.
- You staged a file by mistake and want to unstage it.

> **Tip:** If you already pushed the versions, use [revert](./revert.md) instead. It undoes a version without changing history.

## Usage

```bash
takewhale reset [--soft | --hard] [COMMIT]
takewhale reset [COMMIT] <PATHS>...
```

- `COMMIT` is the version to move to. The default is `HEAD`, your latest version.
- `COMMIT` can be a full or short id, a branch, a tag, `HEAD~N` or `HEAD^`.
- `HEAD^^`, `HEAD^2` and a bare `HEAD~` are refused.
- With `PATHS`, Takewhale only unstages those files. The branch does not move.

## The three modes

This picture shows what each mode changes.

```mermaid
flowchart LR
    S["--soft"] --> B["Branch moves"]
    D["default"] --> B
    D --> I["Staged list reset"]
    H["--hard"] --> B
    H --> I
    H --> W["Files on disk reset"]
```

| Mode | Branch | Staged changes | Files on disk |
|---|---|---|---|
| `--soft` | Moves | Kept. Undone versions show as staged. | Kept |
| default (no flag) | Moves | Reset. Undone versions show as unstaged. | Kept |
| `--hard` | Moves | Reset | Reset. Unsaved changes are lost. |

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--soft` | Move the branch only. | Off |
| `--hard` | Move the branch, reset the staged list and reset your files. | Off |
| `-q`, `--quiet` | Print only errors. | Off |

`--soft` and `--hard` cannot be used with `PATHS`.

## Examples

### Undo the last version, keep it staged

```bash
takewhale reset --soft HEAD~1
```

### Undo the last version, keep the files unstaged

```bash
takewhale reset HEAD~1
```

### Throw away the last version and its changes

```bash
takewhale reset --hard HEAD~1
```

### Unstage one file

```bash
takewhale reset textures/hero.psd
```

The file on disk does not change. If the name is not a version, Takewhale treats it as a file when that file exists or is staged.

### Unstage everything

```bash
takewhale reset
```

### Get back after a hard reset

```bash
takewhale reflog -n 5
takewhale reset --hard 3f9a2c1
```

Copy the id from the reflog line. `HEAD@{1}` is not accepted as a version name.

> **Warning:** `--hard` deletes unsaved changes for good. The reflog can bring back saved versions, but not unsaved edits.

## Common errors

| Message | What to do |
|---|---|
| `No commits yet, cannot reset to a specific revision` | Save a first version, or run `takewhale reset` with no version to unstage. |
| `Not staged: <path>` | The file was not staged. Nothing to do. |
| A version name that cannot be found | Check the id with `takewhale log` or `takewhale reflog`. |

## See also

- [takewhale revert](./revert.md): undo a pushed version safely
- [takewhale restore](./restore.md): put single files back
- [takewhale reflog](./reflog.md): find lost versions
- [takewhale stash](./stash.md): set changes aside
