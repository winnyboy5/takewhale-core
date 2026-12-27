# takewhale restore

`restore` puts chosen files back to a saved version. It throws away their unsaved changes. Use it when an edit went wrong and you want the saved file back.

## When to use it

- You edited a file and want the latest saved version again.
- You deleted a file by mistake.
- You want one file as it was a few versions ago.
- You want to delete a scratch file that was never saved.

> **Warning:** Unsaved changes are lost for good. Takewhale has no copy of work you never saved.

## Usage

```bash
takewhale restore [--source <REV>] [--delete-new] [--yes] [--] <PATHS>...
```

- `PATHS` are files. Folders are refused, so name each file.
- Paths outside the repository, and anything in `.takewhale`, are refused.

## What happens to each file

This picture shows how `restore` treats each file you name.

```mermaid
flowchart TD
    F["Each named file"] --> Q{"In the source version?"}
    Q -->|yes| R["Write saved copy"]
    Q -->|no| N{"--delete-new given?"}
    N -->|yes| D["Delete the file"]
    N -->|no| X["Refuse: would_delete"]
```

- A file in the source version is written back exactly. Any staged change to it is dropped.
- A file deleted from disk comes back.
- A new file can only be "restored" by deleting it. That needs `--delete-new`. Folders it leaves empty are removed too.

## You confirm first

`restore` never acts without your yes.

- In a terminal it lists every file that loses changes, with sizes. Then it asks `y/N`. The default is No.
- In scripts and with `--machine`, pass `--yes`. Without it, nothing is touched.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--source <REV>` | Version to take files from: an id, branch, tag or `HEAD~N`. | `HEAD` |
| `--delete-new` | Also delete named files that are not in that version. | Off |
| `-y`, `--yes` | Do not ask. Needed with `--machine` and outside a terminal. | Off |
| `-q`, `--quiet` | Print nothing on success. | Off |

## Examples

### Throw away edits to one file

```bash
takewhale restore -- art/hero.psd
```

### Take a file from two versions ago

```bash
takewhale restore --source HEAD~2 -- art/hero.psd
```

### Delete a scratch render that was never saved

```bash
takewhale restore --delete-new -- render/tmp.exr
```

### Run from a script

```bash
takewhale restore --yes -- art/hero.psd
```

## Common errors

If one file cannot be restored, for example because another program has it open, the others are still restored. The failures are listed and the command exits non-zero.

| Code or message | What to do |
|---|---|
| You answered No | Nothing changed. |
| `needs_input` | Add `--yes`. |
| `would_delete` | The file is new. Add `--delete-new` if you want it deleted. |
| `invalid_args` | A path is a folder, outside the repository, or inside `.takewhale`. Name the files instead. |

## See also

- [takewhale reset](./reset.md): move the branch, or unstage files without touching them
- [takewhale stash](./stash.md): set changes aside instead of throwing them away
- [takewhale status](./status.md): see which files changed
