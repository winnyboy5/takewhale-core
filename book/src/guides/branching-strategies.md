# Branching Strategies

This page suggests how to use branches in a media project.
Read it before your team starts working on the same repository.

A **branch** is a separate line of work. You can change files on it without touching `main`.

## The one rule for media

Takewhale cannot mix two versions of a binary file, such as a `.psd`, `.blend` or video.
When two branches change the same binary file, the merge keeps one side.
Someone then redoes the other side's work by hand.

So a good plan makes sure two people never edit the same binary file at once.
Branch names matter much less.

## Use short feature branches

Keep `main` as the version everyone builds on. Do each piece of work on its own short branch.
The diagram shows one feature branch from start to finish.

```mermaid
flowchart LR
    A[main] --> B["branch create"]
    B --> C["Edit and save"]
    C --> D["pull on main"]
    D --> E["merge into main"]
    E --> F["push"]
```

1. Make a branch and switch to it.

   ```bash
   takewhale branch switch -c shot-042-relight
   ```

2. Edit, include and save as usual.

   ```bash
   takewhale add renders/shot_042/
   takewhale commit -m "Relight shot 042"
   ```

3. Go back to `main` and get everyone else's work first.

   ```bash
   takewhale branch switch main
   takewhale pull
   ```

4. Merge your branch, share it, and delete the branch.

   ```bash
   takewhale merge shot-042-relight
   takewhale push
   takewhale branch delete shot-042-relight
   ```

Keep feature branches short. The longer a branch lives, the more likely someone changes the same file on `main`.

See [branch](../cli/branch.md), [merge](../cli/merge.md) and [push](../cli/push.md).

## Lock binary files before you edit them

Locks make parallel work on media safe. A lock tells everyone you are editing a file.

1. Lock the file before you start.

   ```bash
   takewhale lock create characters/hero.blend
   ```

2. Edit, save and push your change.
3. Release the lock.

   ```bash
   takewhale lock unlock characters/hero.blend
   ```

To see who is editing what, run `takewhale lock list`.

Locks live on the server. By default the server refuses a push that changes a file someone else has locked. This applies on every branch.

> **Warning:** A lock does not stop anyone editing their own copy. Check `lock list`, or the Locks page in the desktop app, before you start.

See [lock](../cli/lock.md) for when the server checks locks.

## Protect `main`

```bash
takewhale branch protect main
```

A protected branch cannot be deleted or renamed. Another branch cannot be renamed over it.
Protection is stored in this repository's settings, under `[protected_branches]`.

It does not block a force push, and it does not require reviews.
Use locks and team habits for those.

## Choose merge or rebase

- **Merge** (`takewhale merge <branch>`) keeps both histories and adds a merge version. Use it to bring a finished branch into `main`.
- **Rebase** (`takewhale rebase main`) replays your branch's versions on top of `main`. This gives a straight history. Use it only on your own branch, before merging.

`takewhale rebase main feature` rebases `feature` without switching to it first.

When either one stops on a binary conflict, one side is written to your working folder.

1. Put the version you want in place.
2. Include it with `takewhale add <file>`.
3. Run `takewhale merge --continue` or `takewhale rebase --continue`.

See [Merging Media Files](./merging-media.md).

## Freeze a delivery with a release branch

Use a release branch when a delivery must stay fixed while work goes on.
The diagram shows a fix copied from a release branch back to `main`.

```mermaid
flowchart LR
    M[main] --> R["release branch + tag"]
    R --> X[Fix saved on release]
    X -- "cherry-pick --onto main" --> M
```

1. Branch and tag the version you deliver. Replace `<commit>` with its ID from `takewhale log`.

   ```bash
   takewhale branch create release-2026-12 <commit>
   takewhale tag create v1.0 <commit>
   ```

2. Fix problems on the release branch.
3. Copy each fix to `main`, without switching branches.

   ```bash
   takewhale cherry-pick --onto main <fix-commit>
   ```

`--onto` refuses if the fix would conflict. Then switch to `main` and run a normal `cherry-pick` to resolve it.

See [tag](../cli/tag.md) and [cherry-pick](../cli/cherry-pick.md).

## Long-lived branch models

Models with many long-lived branches, such as separate `develop`, `release` and `hotfix` branches, work with the same commands.
But long-lived parallel branches make binary conflicts more likely.
For media, prefer short feature branches off `main`, plus release branches only when a delivery must freeze.
