# takewhale reflog

`reflog` lists every place a branch or `HEAD` has pointed to on this computer. Use it to find work you lost after a reset, rebase or deleted branch.

## When to use it

- You ran `reset --hard` and want the old version back.
- You deleted a branch and need its last version.
- You want to see what happened to a branch, step by step.

## Usage

```bash
takewhale reflog [OPTIONS] [REF]
takewhale reflog show [REF] [-n <COUNT>] [--all]
takewhale reflog expire [REF] [--keep <N>] [--yes]
takewhale reflog delete <REFERENCE> [--yes]
```

`REF` is `HEAD`, a branch name such as `main`, or a full name such as `refs/heads/main`. The default is `HEAD`.

The reflog lives only on your computer. `push` does not send it.

## How to get lost work back

This picture shows the usual way back after a mistake.

```mermaid
flowchart LR
    A["Mistake: reset or delete"] --> B["Run reflog"]
    B --> C["Find the old id"]
    C --> D["reset --hard id"]
    C --> E["branch create name id"]
```

## Flags

For `reflog` and `reflog show`:

| Flag | What it does | Default |
|---|---|---|
| `-n`, `--count <COUNT>` | Show only the newest COUNT entries. | All |
| `--all` | Show the reflog of every ref. Only on `reflog show`. With `--quiet` and no entries at all, it prints nothing. | Off |
| `-q`, `--quiet` | Print only the version ids. | Off |

For `reflog expire`:

| Flag | What it does | Default |
|---|---|---|
| `REF` | The ref to trim. Leave it out to trim every ref. | All refs |
| `--keep <KEEP>` | How many newest entries to keep. | `90` |
| `--yes` | Confirm. Needed with `--machine`. | Off |

For `reflog delete`:

| Flag | What it does | Default |
|---|---|---|
| `REFERENCE` | The ref whose reflog you delete. Required. | None |
| `--yes` | Confirm. Needed with `--machine`. | Off |

> **Warning:** `expire` and `delete` cannot be undone. In a terminal they run at once, without a question.

## What one line means

Each line looks like this:

```text
HEAD@{0} 3f9a2c1 2026-12-20 10:14:03: reset: moving to 3f9a2c1
```

- `HEAD@{0}` is the position. `0` is the newest.
- `3f9a2c1` is the short version id.
- Then the date and time, and what happened.

## Examples

### See recent moves of HEAD

```bash
takewhale reflog -n 10
```

### See moves of one branch

```bash
takewhale reflog main
```

### Undo an accidental hard reset

```bash
takewhale reflog -n 5
takewhale reset --hard 3f9a2c1
```

If you have unsaved changes, `reset --hard` asks before it discards them. Add `--yes` in scripts.

Use the id from the reflog line. Takewhale does not accept `HEAD@{1}` as a version name, so copy the id instead.

### Bring back a deleted branch

```bash
takewhale reflog
takewhale branch create feature/vfx 3f9a2c1
```

### Keep only the newest 30 entries

```bash
takewhale reflog expire --keep 30
```

## What adds an entry

Saving a version, `reset`, switching branch, `merge`, `rebase`, `cherry-pick` and `revert` all add an entry.

## Common errors

| Message | What to do |
|---|---|
| `No reflog entries for <ref>` | Nothing moved that ref yet. This is not an error. |
| `reflog confirmation (pass --yes)` (code `needs_input`) | Add `--yes` when you use `--machine`. |

## See also

- [takewhale reset](./reset.md): move a branch back
- [takewhale branch](./branch.md): make a branch at an old version
- [takewhale log](./log.md): the saved history of a branch
