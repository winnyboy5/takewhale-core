# takewhale fetch

`fetch` downloads new versions from a server without changing your files or branches.
It updates your remote branches, such as `origin/main`, so you can look before you merge.

## When to use it

- You want to see what others pushed, before you join it.
- You want to learn about new branches on the server.
- You want to tidy away remote branches that were deleted on the server (`--prune`).

To download and join in one step, use [pull](./pull.md).

## Usage

```bash
takewhale fetch [OPTIONS] [REMOTE] [BRANCH]
```

- `REMOTE` is the remote name. It defaults to the current branch's upstream remote, or `origin` when it has none.
- `BRANCH` is the branch to fetch. It defaults to your current branch.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--all` | Fetch every branch of the remote, several at once. | current branch only |
| `-p`, `--prune` | Remove remote branches that no longer exist on the server. | off |
| `-q`, `--quiet` | Print less. | off |
| `-v`, `--verbose` | Print more, such as the remote URL. | off |

The [global options](./README.md#options-every-command-takes) work too.
`TAKEWHALE_FETCH_BRANCH_CONCURRENCY` sets how many branches `--all` fetches at once. The default is 4. Set it to 1 to fetch one at a time.

## What fetch changes

This picture shows what `fetch` touches and what it leaves alone.

```mermaid
flowchart LR
    S["Server"] -- "fetch" --> R["Remote branches<br/>origin/main"]
    R -. "merge or pull" .-> L["Your branch<br/>main"]
    L --- W["Your files:<br/>not touched"]
```

`fetch` also downloads tags.

If one new remote branch cannot be saved on your computer, the others are still saved and `fetch` then reports the error.

### New branches on the server

A plain `fetch` also checks the server's other branches. A branch made since your last fetch or clone gets a remote branch and is listed:

```text
  + New branch on server: look-dev
```

Its files are not downloaded yet. `takewhale branch switch look-dev` downloads them when you need them. `fsck` stays clean meanwhile.

In a partial clone, a fetch from `origin` leaves new large files on the server too.

### A fetch that was cut off

A download that stops part way (lost connection, closed laptop, killed process) is not trusted. The next `fetch`, `pull` or `branch switch` downloads what is still missing, also for another branch or tag that points into the part that arrived. Until then `.takewhale/incoming` lists the unfinished download, and these commands check the whole history behind a branch before they treat it as up to date. A project cut by a version before 1.0 has no such list: `takewhale fsck --repair` fetches what is missing.

## Examples

Fetch your current branch from `origin`:

```bash
takewhale fetch
```

```text
📥 Fetching from origin...
  → main -> 6736c0a

✅ Fetched 1 branches (0 already up to date)
```

Fetch from another remote:

```bash
takewhale fetch upstream
```

Fetch one branch:

```bash
takewhale fetch origin feature-lighting
```

Fetch every branch:

```bash
takewhale fetch --all
```

Remove remote branches deleted on the server:

```bash
takewhale fetch --prune
```

## After a fetch

```bash
# See what the server has that you do not
takewhale log --oneline main..origin/main

# Join it into your branch
takewhale merge origin/main
```

## Common errors

| Message | What to do |
|---|---|
| `Remote 'origin' not found in configuration` | Add the remote: `takewhale remote add origin <url>`. With `--machine` the code is `remote_missing`. |
| `Branch '<name>' not found on remote` | Check the branch name. `takewhale branch list -r` shows remote branches. |
| A 401 or login error | Log in with [auth](./auth.md). |

## See also

- [pull](./pull.md): fetch and merge in one step.
- [remote](./remote.md): manage remotes.
- [merge](./merge.md): join fetched versions.
