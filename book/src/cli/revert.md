# takewhale revert

`revert` undoes a saved version by saving a new version that does the opposite. History stays as it was, so it is safe for versions you already pushed.

## When to use it

- A pushed version broke something and you want it undone.
- You want to undo one old version but keep everything after it.

> **Tip:** For versions you have not pushed, [reset](./reset.md) is often simpler.

## Usage

```bash
takewhale revert [OPTIONS] <COMMITS>...
takewhale revert --continue
takewhale revert --skip
takewhale revert --abort
```

`COMMITS` are one or more versions: a full or short id, a branch, or `HEAD~N`.

## What revert does

This picture shows a new version that undoes an older one.

```mermaid
flowchart LR
    A["Version A"] --> B["Version B: bad change"]
    B --> C["Version C"]
    C --> R["Revert of B"]
```

- Takewhale undoes the versions in the order you list them.
- Each undo is saved as a new version. Its message is `Revert "<old message>"`, then `This reverts commit <id>.`
- Your files are updated to match.
- The new version carries your name and email. If they are not set, `revert` refuses with `author_missing`.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `-n`, `--no-commit` | Apply the undo to your files and stage it, but do not save. One version at a time only. | Off |
| `-m`, `--message <MESSAGE>` | Use your own message for the new version. | `Revert "<old message>"` |
| `--continue` | Go on after you fixed a conflict. | Off |
| `--skip` | Drop the version that stopped, and go on with the rest. | Off |
| `--abort` | Cancel the revert and go back to where you started. | Off |
| `-q`, `--quiet` | Print only errors. | Off |

`--continue` works but is not listed in the flag list of `revert --help`.

## Examples

### Undo the latest version

```bash
takewhale revert HEAD
```

### Undo an older version

```bash
takewhale revert 3f9a2c1
```

### Undo several versions

```bash
takewhale revert HEAD HEAD~1
```

Each one is saved as its own new version.

### Check the undo before you save it

```bash
takewhale revert --no-commit HEAD
takewhale status
takewhale commit -m "Undo the lighting change"
```

### Fix a conflict and go on

```bash
takewhale revert 3f9a2c1
# Revert stops and lists the files
takewhale add scene.psd
takewhale revert --continue
```

Or skip that version with `takewhale revert --skip`. Or cancel everything with `takewhale revert --abort`.

If the rest is refused after `--continue` or `--skip`, the versions not yet undone stay listed. Fix the cause, then run `--continue` again.

## Rules to know

- `revert` refuses to start while any change is staged. Save it, or unstage it with `takewhale reset <path>`.
- While a revert is stopped, a plain `commit` refuses. Use `revert --continue`.

## Common errors

| Message | What to do |
|---|---|
| `--no-commit takes one version at a time.` | Undo one version at a time, or leave out `-n`. Nothing was changed. |
| `A revert is already in progress.` | Run `revert --continue` or `revert --abort`. |
| `Revert stopped due to conflicts` | Fix the files, `add` them, then `revert --continue`. |
| `No revert in progress` | There is nothing to continue, skip or cancel. |
| `Must specify at least one commit to revert` | Name a version, for example `HEAD`. |
| `cannot revert: author identity is not configured` | Set `author.name` and `author.email`. See [config](./config.md). |

## See also

- [takewhale reset](./reset.md): move a branch back
- [takewhale cherry-pick](./cherry-pick.md): copy a version from another branch
- [takewhale log](./log.md): find the version to undo
