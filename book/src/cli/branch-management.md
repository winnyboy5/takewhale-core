# Branch management

These commands work with branches and undo changes.
A branch is a line of versions you can work on without touching other lines.

## The commands

- [branch](./branch.md): list, make, switch, rename, protect and delete branches.
- [merge](./merge.md): join one branch into another.
- [rebase](./rebase.md): move your versions onto another branch.
- [cherry-pick](./cherry-pick.md): copy single versions from another branch.
- [bisect](./bisect.md): find the version that broke something.
- [stash](./stash.md): park unsaved changes for later.
- [reset](./reset.md): move the branch back to an older version.
- [restore](./restore.md): put files back to a saved version.
- [revert](./revert.md): undo a version by saving its opposite.
- [tag](./tag.md): name a version.
- [lock](./lock.md): claim a file on the server so others do not edit it.

## A feature branch from start to finish

This picture shows a branch that starts from `main` and is merged back.

```mermaid
gitGraph
    commit id: "base"
    branch feature
    checkout feature
    commit id: "add asset"
    checkout main
    commit id: "fix"
    merge feature
```

1. Make the branch and switch to it.

   ```bash
   takewhale branch switch -c feature-new-asset
   ```

2. Save your work on it.

   ```bash
   takewhale add new-asset.psd
   takewhale commit -m "Add new asset"
   ```

3. Go back to `main` and merge.

   ```bash
   takewhale branch switch main
   takewhale merge feature-new-asset
   ```
