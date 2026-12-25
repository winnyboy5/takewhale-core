# Branch Model

A branch is a name for a line of work, such as `main` or `new-character`. Read this page to see how branches are stored and what branch protection does.

## How a branch is stored

A branch is one small file in `.takewhale/refs/heads/`. It holds the name of the newest commit on that branch: 64 hex characters and a newline.

- Making a branch writes one 65-byte file. No data is copied.
- Saving a version on a branch moves the branch to the new commit.
- `.takewhale/HEAD` says which branch you are on.

This diagram shows two branches that share their first versions.

```mermaid
gitGraph
    commit id: "First version"
    commit id: "Add base assets"
    branch new-character
    checkout new-character
    commit id: "Character model"
    checkout main
    commit id: "Update poster"
    merge new-character
```

## Branch commands

| Command | What it does |
|---------|--------------|
| `takewhale branch list` | Lists branches. Plain `takewhale branch` does the same |
| `takewhale branch create <name>` | Makes a new branch |
| `takewhale branch switch <name>` | Moves you to a branch. If it exists only on the server, it is downloaded first |
| `takewhale branch rename` | Renames a branch |
| `takewhale branch show` | Shows details of a branch |
| `takewhale branch delete <name>` | Deletes a branch |
| `takewhale branch protect <name>` | Protects a branch |
| `takewhale branch protect --unprotect <name>` | Removes protection |

`takewhale checkout <name>` also switches branch. To join branches, use `takewhale merge`.

## Branch protection

A protected branch cannot be deleted or renamed, even with `--force`. Remove protection first.

Protection does not block merges or a forced push.

## Branches made on the server

Since 0.9.0-rc.1, `takewhale fetch` lists branches that others made on the server after your clone. It prints `+ New branch on server: <name>` and does not download them. `takewhale branch switch <name>` downloads such a branch when you need it.

See [takewhale branch](../cli/branch.md) for every option.
