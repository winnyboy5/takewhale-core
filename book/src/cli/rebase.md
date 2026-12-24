# takewhale rebase

`rebase` replays the versions of your branch on top of another branch. Use it to bring your branch up to date without a merge version.

## When to use it

- `main` moved on and you want your branch to start from the new `main`.
- You want a straight history with no merge versions.
- You need to continue, skip or cancel a rebase that stopped on a conflict.

> **Warning:** Rebase makes new versions with new ids. If you already pushed the branch, you will need `push --force-with-lease` afterwards.

## Usage

```bash
takewhale rebase [OPTIONS] <UPSTREAM> [BRANCH]
takewhale rebase --continue
takewhale rebase --skip
takewhale rebase --abort
```

- `UPSTREAM` is the branch to build on. It can be a branch, tag, commit id or a tracking ref such as `origin/main`.
- `BRANCH` is the branch to move. The default is the branch you are on.
- `--continue`, `--skip` and `--abort` take no `UPSTREAM`.

## What a rebase does

This picture shows your two versions moved on top of the newest `main`.

```mermaid
flowchart LR
    subgraph Before
        A1["Base"] --> M1["main: new"]
        A1 --> F1["yours: 1"] --> F2["yours: 2"]
    end
    subgraph After
        A2["Base"] --> M2["main: new"] --> N1["yours: 1 again"] --> N2["yours: 2 again"]
    end
```

1. Takewhale finds where your branch split from `UPSTREAM`.
2. It replays each of your versions, oldest first, on top of `UPSTREAM`.
3. Each replay combines changes, so work already in `UPSTREAM` is kept.
4. Each new version keeps its original message and author. You are recorded as the committer, so your name and email must be set.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--keep-empty` | Keep versions that end up with no changes. | Off (dropped) |
| `--continue` | Save your conflict fix and replay the rest. | Off |
| `--skip` | Drop the version that stopped, and replay the rest. | Off |
| `--abort` | Cancel the rebase and put the branch and files back as before. | Off |
| `-q`, `--quiet` | Print only errors. | Off |
| `-v`, `--verbose` | Also print the split point and each step. | Off |

## Examples

### Build your branch on the newest main

```bash
takewhale rebase main
```

### Move a named branch onto the server's main

```bash
takewhale rebase origin/main feature/audio-fix
```

### Fix a conflict and go on

```bash
takewhale rebase main
# Rebase stops and lists the files
takewhale add shots/hero.psd
takewhale rebase --continue
```

While a rebase is stopped, your files show the new base with the clashing change on top. What you see is what `--continue` saves.

A binary file never gets conflict markers. One side is on disk. Running `add` on it is how you accept it, even if you did not change it.

### Drop the version that clashes

```bash
takewhale rebase --skip
```

### Cancel the rebase

```bash
takewhale rebase --abort
```

## Your unsaved work is safe

`rebase` refuses before it writes anything when you have unsaved changes, or any staged change. Save them with `commit`, or unstage with `takewhale reset <path>`.

### Edits you make while a rebase is stopped

`--continue` refuses when you have edited another file. `--skip` and `--abort` refuse only when they would write over that edit; otherwise the edit stays. Nothing changes when they refuse.

`commit` and `stash` do not help while a rebase is stopped. Copy your edit somewhere else first. Then put the file back with the command the message shows, and run the rebase command again. Run it in the project folder:

```bash
takewhale restore --yes --source <commit> -- <file>
```

A new file of your own, at a path the rebase writes, is refused too. Move it away and go on.

## Common errors

| Message | What to do |
|---|---|
| `A rebase is already in progress. Use --continue, --skip, or --abort.` | Finish or cancel the current rebase first. |
| `Cannot continue: <n> path(s) still unresolved` | Run `takewhale add <path>` for each listed file. |
| `No rebase in progress` | There is nothing to continue, skip or cancel. |
| `No common ancestor found` | The two branches share no history. Check the branch names. |
| `The last rebase stop did not finish writing.` | Run `takewhale rebase --abort` and start again. |
| `cannot rebase: author identity is not configured` | Set `author.name` and `author.email`. See [config](./config.md). |

## See also

- [takewhale merge](./merge.md): join branches with a merge version
- [takewhale push](./push.md): `--force-with-lease` after a rebase
- [takewhale reflog](./reflog.md): find where a branch was before
