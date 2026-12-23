# Working with Remote Repositories

This page shows how to share a repository through a Takewhale server.
Use it when more than one person, or more than one computer, works on the same files.

A **remote** is a server copy of your repository. `origin` is the usual name for the main one.

## How the pieces fit

The diagram shows where your files travel when you share them.

```mermaid
flowchart LR
    A[Your computer] -- "push" --> S[takewhale-server]
    S -- "clone, fetch, pull" --> A
    S --> D["Storage: disk or cloud bucket"]
    A -. "large files, direct" .-> D
```

- Your computer talks only to a `takewhale-server`, over `http://` or `https://`.
- The server keeps the data on its disk or in a cloud bucket.
- With some cloud buckets, the server hands out short-lived links. Your computer then sends large files straight to the bucket.

**Server storage is not freed in this version.** Do not run `takewhale gc` in a server folder: the server does not wait for it, so it can delete data that a push in progress is about to use. `gc` on your own computer is safe to run.

## Get a copy of a repository

Clone copies a repository from a server to a new folder.

```bash
takewhale clone http://server:3000/my-project
```

| Option | What it does |
|---|---|
| `-b, --branch <BRANCH>` | Checks out this branch. Default: `main` |
| `--partial` | Leaves large files out. Each one downloads the first time something needs it |
| `--sparse <DIR>` | Checks out only these folders. Repeat it, or use commas: `--sparse shots,props` |

> **Tip:** `--partial` and `--sparse` together keep large files outside your folders off your disk for good.

## Connect an existing repository

Add a remote to a repository you already have.
The repository must already exist on the server.
A server admin can make an empty one with `takewhale remote repos create <name> --server <url>`.

```bash
takewhale remote add origin http://server:3000/my-project
takewhale remote list
```

Remote addresses must start with `http://` or `https://`.
`file://` and `ssh://` addresses are refused.
Cloud storage is set on the server, not as a remote. See [Storage Backend Configuration](./storage-config.md).

If the server needs sign-in, log in once:

```bash
takewhale auth login --server http://server:3000
```

See [Authentication](../reference/authentication.md).

## Share your work

1. Save a version (see [Basic Workflow](./basic-workflow.md)).
2. Send it the first time with `-u`. This links your branch to the server branch.

   ```bash
   takewhale push -u origin main
   ```

3. After that, plain `push` is enough.

   ```bash
   takewhale push
   ```

`push --all` sends every branch. `push --tags` sends every tag.

## Get your team's work

The diagram shows the two ways to get new work.

```mermaid
flowchart LR
    S[Server] -- "fetch" --> R["origin/main (look only)"]
    R -- "merge" --> M[Your main]
    S -- "pull = fetch + merge" --> M
```

- `takewhale pull` gets new versions and merges them into your branch.
- `takewhale fetch` only looks. It updates `origin/main` but leaves your files alone.

```bash
takewhale fetch
takewhale log --oneline origin/main
takewhale merge origin/main
```

`pull --rebase` replays your versions on top of the new ones, instead of merging.

## Use a branch someone else made

`fetch` lists new branches on the server as `+ New branch on server: <name>`.
It does not download them yet.

```bash
takewhale branch list -a
takewhale branch switch feature-x
```

`branch switch` downloads a branch that is only on the server, then switches to it.

## Look at a remote without cloning

| Command | What it does |
|---|---|
| `takewhale remote ls-tree origin assets/` | Lists a folder on the remote |
| `takewhale download assets/logo.png` | Downloads one file, inside a repository with an `origin` |
| `takewhale download http://server:3000/my-project/assets/logo.png` | Downloads one file by its full address. No repository needed |
| `takewhale remote ping http://server:3000` | Checks that a server answers |

## Manage remotes

| Command | What it does |
|---|---|
| `takewhale remote add <name> <url>` | Adds a remote |
| `takewhale remote remove <name>` | Removes a remote |
| `takewhale remote rename <old> <new>` | Renames a remote |
| `takewhale remote set-url <name> <url>` | Changes a remote's address |
| `takewhale remote show <name>` | Shows details of one remote |

## Next steps

- Avoid clashes on media files: [Branching Strategies](./branching-strategies.md).
- Something went wrong: [Troubleshooting](./troubleshooting.md).
