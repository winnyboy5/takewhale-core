# takewhale merge

`merge` joins the work from another branch into the branch you are on. Use it when a branch is ready to come back into `main`.

## When to use it

- A feature branch is finished and you want it in `main`.
- You want the latest `main` inside your feature branch.
- You need to finish or cancel a merge that stopped on a conflict.

## Usage

```bash
takewhale merge [OPTIONS] <BRANCH>
takewhale merge --continue
takewhale merge --abort
```

`BRANCH` can be a branch name, a tag, a commit id or a tracking ref such as `origin/main`.

## What a merge makes

This picture shows two branches joined by a merge version.

```mermaid
flowchart LR
    A["Base version"] --> B["main: your work"]
    A --> C["feature: their work"]
    B --> M["Merge version"]
    C --> M
```

- If your branch has no new versions of its own, Takewhale just moves it forward. This is a fast-forward.
- Otherwise Takewhale combines both sides and saves a merge version with two parents.
- If your branch already has everything, it prints `Already up to date.` and changes nothing.

The default message is `Merge branch '<BRANCH>' into <your branch>`.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `-m`, `--message <MESSAGE>` | Message for the merge version. | `Merge branch '<BRANCH>' into <branch>` |
| `--no-ff` | Always save a merge version, even when a fast-forward is possible. | Off |
| `--ff-only` | Only fast-forward. Refuse if the branches have split. | Off |
| `--squash` | Save their changes as one version with one parent, not a merge version. | Off |
| `-s`, `--strategy <STRATEGY>` | `recursive` combines both sides. `ours` keeps your side on a clash. `theirs` keeps their side on a clash. | `recursive` |
| `--no-commit` | Write and stage the result, but do not save it yet. | Off |
| `--continue` | Save the merge after you fixed the conflicts. | Off |
| `--abort` | Cancel the merge and put your files back as they were. | Off |
| `-q`, `--quiet` | Print only errors. | Off |
| `-v`, `--verbose` | Also print the kind of each conflict. | Off |

`--continue` works but is not listed in `merge --help`.

## Who the merge is by

A merge version carries your name and email. Takewhale never guesses them. If they are not set, `merge` refuses with the code `author_missing`.

Set them once for every repository:

```bash
takewhale config set --global author.name "Your Name"
takewhale config set --global author.email you@example.com
```

## Examples

### Merge a finished branch

```bash
takewhale merge feature/hero-shot
```

### Always keep a merge version

```bash
takewhale merge --no-ff feature/hotfix
```

### Merge only if it is a fast-forward

```bash
takewhale merge --ff-only feature/hotfix
```

### Squash a branch into one version

```bash
takewhale merge --squash feature/many-small-saves
```

This saves at once, with the message `Squash merge branch '<BRANCH>' into <branch>`. To check the result first, add `--no-commit`. Then save it with `takewhale commit -m "<message>"`.

### Fix conflicts and finish

```bash
takewhale merge feature/lighting
# Merge stops and lists the files
takewhale add config.json
takewhale add shots/hero.psd
takewhale merge --continue
```

- A text file gets `<<<<<<<` markers. Edit it before you run `add`.
- A binary file never gets markers. One side is on disk. Replace it if you want the other side, then run `add`.

### Cancel a merge

```bash
takewhale merge --abort
```

## Your unsaved work is safe

`merge` refuses before it writes anything when it would overwrite your unsaved changes. A merge that is not a fast-forward also refuses while any change is staged. Save it with `commit`, or unstage it with `takewhale reset <path>`.

## Common errors

| Message | What to do |
|---|---|
| `Not possible to fast-forward: the branches have diverged.` | Drop `--ff-only`, or rebase first. |
| `Unknown merge strategy: <name>` | Use `ours`, `theirs` or `recursive`. |
| `Conflicts remain in: <files>.` | Fix each file and run `takewhale add <file>`, then `merge --continue`. |
| `No changes staged. Use 'add' to stage resolved files.` | Run `takewhale add` on the fixed files. |
| `No merge in progress` | There is nothing to continue. |
| `A rebase is in progress. Use 'rebase --continue' instead.` | Finish the other operation with its own command. The same applies to `cherry-pick` and `revert`. |
| `cannot merge: author identity is not configured` | Set your name and email as shown above. |

A plain `commit` refuses while a merge is stopped. Use `merge --continue`.

## See also

- [takewhale branch](./branch.md): manage branches
- [takewhale rebase](./rebase.md): replay versions on a new base
- [takewhale status](./status.md): see which files still conflict
- [takewhale diff](./diff.md): compare versions
