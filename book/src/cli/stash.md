# takewhale stash

`stash` sets your unsaved changes aside and gives you clean files. Later you bring the changes back. Use it when you must switch tasks but are not ready to save a version.

## When to use it

- You need to switch branch, but your work is half done.
- You want to pull, but your changes are in the way.
- You want to try something and keep your current edits safe.

## Usage

```bash
takewhale stash push [-m <MESSAGE>] [PATHS]...
takewhale stash save [MESSAGE] [PATHS]...
takewhale stash list
takewhale stash show [STASH]
takewhale stash apply [STASH] [--index] [--force]
takewhale stash pop [STASH] [--index] [--force]
takewhale stash drop [STASH]
takewhale stash clear [--yes]
```

`STASH` is a number. `0` is the newest stash and the default. `stash list` shows each one as `stash@{n}`, but you type only the number.

## Stash in, stash out

This picture shows changes going into the stash and coming back.

```mermaid
flowchart LR
    A["Unsaved changes"] -->|"stash push"| S["Stash list"]
    S -->|"stash apply"| B["Changes back, stash kept"]
    S -->|"stash pop"| C["Changes back, stash removed"]
    S -->|"stash drop"| D["Stash removed"]
```

New files are always stashed. The list of stashes is kept in `.takewhale/STASH_LIST`.

## Subcommands and flags

| Subcommand | What it does |
|---|---|
| `push` | Set aside your changes. With `PATHS`, only those files or folders. |
| `save` | Same as `push`. It also takes the message as a plain word: `stash save "WIP"`. |
| `list` | List stashes as `stash@{n}: <message>`. `-v` adds branch, id and date. |
| `show` | Show one stash: message, branch, id and date. The id is 7 characters; `-v` shows it in full. |
| `apply` | Bring one stash back. The stash stays in the list. |
| `pop` | Bring one stash back and remove it from the list. |
| `drop` | Remove one stash without bringing it back. |
| `clear` | Remove every stash. Asks first. |

| Flag | Used with | What it does | Default |
|---|---|---|---|
| `-m`, `--message <MESSAGE>` | `push`, `save` | Message for the stash. | `WIP on branch` |
| `-u`, `--include-untracked` | `push`, `save` | Accepted for old scripts. New files are always stashed anyway. | Off |
| `--index` | `apply`, `pop` | Also bring back which changes were staged. | Off |
| `-f`, `--force` | `apply`, `pop` | Overwrite unsaved changes that differ from the stash. | Off |
| `-p`, `--patch` | `show` | Not supported yet. It is refused with an error. | Off |
| `-y`, `--yes` | `clear` | Clear without asking. Needed outside a terminal. | Off |
| `-q`, `--quiet` | all | Print only errors. | Off |

## Examples

### Set work aside

```bash
takewhale stash push -m "WIP: texture tweaks"
```

### Set aside only one folder

```bash
takewhale stash push -m "audio only" audio/
```

### See your stashes

```bash
takewhale stash list
```

### Bring back the newest stash and remove it

```bash
takewhale stash pop
```

### Bring back an older stash and keep it

```bash
takewhale stash apply 2
```

### Clear every stash in a script

```bash
takewhale stash clear --yes
```

## Your unsaved work is safe

`apply` and `pop` refuse when your current unsaved changes differ from what the stash would write. This keeps work that exists nowhere else. For `pop` it also keeps the stash, so nothing is lost. Add `--force` only if you are sure.

Stashes have a fixed internal author, so `stash` works even before you set your name and email.

A file that cannot be read, for example because another program holds it open, counts as possibly changed. `apply` and `pop` refuse over it. `push` names it and leaves it where it is.

## Common errors

| Message | What to do |
|---|---|
| `No changes to stash` | There is nothing to set aside. |
| `No stashes found` | The stash list is empty. With `--quiet`, `list` prints nothing. |
| `Stash entry <n> not found` | Check the number with `takewhale stash list`. |
| `stash show --patch is not supported yet` | Leave out `-p`. Use `takewhale diff` after `stash apply`. |
| `not a terminal. Use 'takewhale stash clear --yes'` | Add `--yes` in scripts. |
| A refusal that lists files that would be overwritten | Save or restore those files, or add `--force`. |

## See also

- [takewhale status](./status.md): see your unsaved changes
- [takewhale branch](./branch.md): switch branch
- [takewhale restore](./restore.md): throw away changes instead
