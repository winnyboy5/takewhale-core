# takewhale cherry-pick

`cherry-pick` copies the changes of chosen versions onto a branch, as new versions.
Use it to bring one fix across without merging a whole branch.

## When to use it

- A fix on one branch is needed on another.
- You want a few versions from a branch, not all of them.

## Usage

```bash
takewhale cherry-pick [OPTIONS] <COMMITS>...
takewhale cherry-pick --onto <BRANCH> [-x] <COMMITS>...
takewhale cherry-pick --continue
takewhale cherry-pick --skip
takewhale cherry-pick --abort
```

`COMMITS` are version ids (short ids work). They are applied in the order you give.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `-n`, `--no-commit` | Apply and stage the changes, but do not save. Takes one version at a time. | off |
| `-x`, `--append-message` | Add `(cherry picked from commit <id>)` to the message. | off |
| `--onto <BRANCH>` | Copy onto this branch without switching to it. | current branch |
| `--continue` | Go on after you fixed a conflict. | |
| `--skip` | Drop the current version and go on with the rest. | |
| `--abort` | Stop and put everything back as it was. | |
| `-q`, `--quiet` | Print less. | off |
| `-v`, `--verbose` | Print more. | off |

The [global options](./README.md#options-every-command-takes) work too.
`--continue` works but is hidden from `--help`.

## How a cherry-pick runs

This picture shows a cherry-pick that meets a conflict.

```mermaid
flowchart LR
    S["cherry-pick A B"] --> A["Apply A"]
    A --> C{"Conflict?"}
    C -- no --> N["Apply B, then done"]
    C -- yes --> F["You fix and add the file"]
    F --> K["--continue"]
    K --> N
    C -- "give up" --> X["--abort"]
```

## Examples

Copy one version onto the current branch:

```bash
takewhale cherry-pick a1b2c3d
```

```text
→ Starting cherry-pick on branch at <id>
→ Applying commit <id>
✓ Created commit <id>
✓ Successfully cherry-picked 1 commit(s)
```

Copy several versions, in order:

```bash
takewhale cherry-pick a1b2c3d e4f5a6b
```

Note where each copy came from:

```bash
takewhale cherry-pick -x a1b2c3d
```

Copy a fix to the release branch and stay on `main`:

```bash
takewhale cherry-pick --onto release/1.2 a1b2c3d
```

Apply without saving, to edit first:

```bash
takewhale cherry-pick -n a1b2c3d
takewhale commit -m "Apply hotfix with changes"
```

## Copy onto another branch with --onto

`--onto` works on the other branch in memory. Your files, the staging area, `HEAD` and your current branch are not touched. Unsaved work is fine.

- The branch moves once, at the end, with a reflog entry.
- If a version would conflict there, nothing changes. The command fails with `would_conflict` and names the paths. Switch to that branch and run a plain `cherry-pick` to fix the conflict.
- It refuses if the branch moved while copying.
- It cannot be used with `--no-commit`.

## Fix a conflict

1. Open each file the message names and fix it.
2. Stage it with `takewhale add <file>`.
3. Run `takewhale cherry-pick --continue`.

Or run `--skip` to drop this version, or `--abort` to undo the whole run.

A plain `commit` refuses while a cherry-pick is stopped. If `--continue` or `--skip` is refused, for example because a file you edited would be overwritten, the remaining versions stay listed. Fix the cause and run it again.

## Common errors

| Message | What to do |
|---|---|
| `missing <COMMITS>` | Give at least one version id. |
| `A cherry-pick is in progress. Run cherry-pick --continue, --skip or --abort.` | Finish or stop the run first. |
| `No cherry-pick in progress` | `--continue`, `--skip` and `--abort` need a stopped run. |
| `Cannot cherry-pick initial commit` | The first version has no parent to compare with. |
| `Cherry-pick failed with conflicts` | See [Fix a conflict](#fix-a-conflict). |
| Refused because a change is staged | Save it with `commit`, or unstage it with `takewhale reset <path>`. |
| `cannot cherry-pick: author identity is not configured.` | You are the committer of each copy. Set your name and email with [config](./config.md). |

`-n` with several versions refuses and changes nothing. Pick them one at a time, or leave out `-n`.

## Which command to use

| You want to | Use |
|---|---|
| Bring one fix to another branch | `cherry-pick` |
| Bring all work from a branch | [merge](./merge.md) |
| Move a run of versions onto a new base | [rebase](./rebase.md) |
| Undo one version | [revert](./revert.md) |
