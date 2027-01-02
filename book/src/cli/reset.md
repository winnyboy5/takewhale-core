# takewhale reset

`reset` moves your branch back to an older version, or unstages files. Use it to undo versions you have not pushed yet.

## When to use it

- You saved a version too early and want to redo it.
- You want to throw away your last few versions.
- You staged a file by mistake and want to unstage it.

> **Tip:** If you already pushed the versions, use [revert](./revert.md) instead. It undoes a version without changing history.

## Usage

```bash
takewhale reset [--soft | --hard [--yes]] [COMMIT]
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
| `--hard` | Moves | Reset | Reset. Unsaved changes are lost, so Takewhale asks first. |

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--soft` | Move the branch only. | Off |
| `--hard` | Move the branch, reset the staged list and reset your files. | Off |
| `-y`, `--yes` | With `--hard`, discard unsaved changes without asking. Scripts need it, because they cannot answer the question. | Off |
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

If you have unsaved edits or staged files, Takewhale lists up to 10 of them and asks before it throws them away. Answer `y` to go on. A file that already matches the version you reset to is not listed, because nothing in it is lost.

A file that cannot be read, for example because another program holds it open, counts as possibly changed. `reset --hard` lists it and says it could not be read.

Before your first version there is nothing to go back to:

- `reset` and `reset --hard` only unstage files, and say how many. Your files stay on disk.
- `reset --hard` asks first if anything is staged, because the staged list is all the first save would hold.
- `reset --soft` changes nothing.

In a script, or anywhere Takewhale cannot ask, add `--yes`:

```bash
takewhale reset --hard --yes HEAD~1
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

### Get back after a reset

Every reset that moves the branch ends with the way back:

```text
✓ HEAD is now at 1a2b3c4 (working tree updated)
  → First plates for the dragon shot
  was 3f9a2c1; undo: takewhale reset --hard 3f9a2c1d8e07b5a4c6f1902e7d3b8a5c4e6f0b1a2d9c8e7f6a5b4c3d2e1f0a9b
```

Run the undo command to return. It uses the same mode you used. It brings back the version, not unsaved edits that `--hard` threw away; when that happened, `reset` says so under the command. If the line has scrolled away, find the id in the reflog:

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
| `reset --hard would discard uncommitted changes to: …` `Not a terminal; pass --yes` | Takewhale could not ask you. Save or stash the files first, or add `--yes` to discard them. |
| A version name that cannot be found | Check the id with `takewhale log` or `takewhale reflog`. |
| `HEAD is now at <id>, but <n> file(s) could not be written ...` | `--hard` wrote every other file; the listed ones have damaged or missing stored data and keep their old content, or are absent if they had none or their old file had to be removed to make room. Run `takewhale fsck --repair`, then `takewhale reset --hard` again. With `--machine` the code is `files_damaged`. |

## See also

- [takewhale revert](./revert.md): undo a pushed version safely
- [takewhale restore](./restore.md): put single files back
- [takewhale reflog](./reflog.md): find lost versions
- [takewhale stash](./stash.md): set changes aside
