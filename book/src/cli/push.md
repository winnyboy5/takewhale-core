# takewhale push

`push` sends your saved versions to a server, so other people can get them. You need it after you save work that others should see.

## When to use it

- You saved one or more versions and want them on the server.
- You made a new branch and want to publish it.
- You want to remove a branch from the server.

## Usage

```bash
takewhale push [OPTIONS] [REMOTE] [REFSPEC]...
```

- `REMOTE` is the remote name or URL. The default is the current branch's upstream remote, or `origin` when it has none.
- `REFSPEC` is what to send, for example `main` or `main:main`. A bare name is read as a branch first, then as a tag.
- With no `REFSPEC`, Takewhale sends the branch you are on.

## How a push works

This picture shows the steps of one push.

```mermaid
flowchart LR
    A["Your versions"] --> B["Find what the server lacks"]
    B --> C["Upload missing data"]
    C --> D["Server moves branch"]
    D --> E["Update your tracking ref"]
```

1. Takewhale works out which data the server does not have yet.
2. It uploads only that data. Data the server already has is skipped.
3. The server moves the branch. A push of several branches is all or nothing on the server.
4. Takewhale updates your tracking ref, `refs/remotes/<remote>/<branch>`, for each branch the server accepted.

If the repository is encrypted, Takewhale gives the remote its key before the first upload.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `-a`, `--all` | Push every local branch. | Off |
| `--tags` | Also push every local tag. | Off |
| `--follow-tags` | Also push tags that point into the history you push. | Off |
| `--dry-run` | Show what would be sent. Nothing is sent. | Off |
| `-f`, `--force` | Move the server branch even if your history does not include it. This can delete other people's work. | Off |
| `--force-with-lease` | Force, but only if the server branch is still where your tracking ref says. Branches only. | Off |
| `-d`, `--delete` | Delete the named branch on the server. Needs at least one name. | Off |
| `-u`, `--set-upstream` | Remember this remote and branch as the upstream. | Off |
| `--no-track` | Push a new branch without setting an upstream. | Off |
| `--repair` | Re-check every chunk the pushed history uses, with a full BLAKE3 hash. Re-upload any chunk the server says is damaged. Runs even when nothing else needs sending. | Off |
| `-q`, `--quiet` | Print only errors. | Off |
| `-v`, `--verbose` | Also print the remote URL, refspecs and per-branch detail. | Off |

The global flags `-C`, `--color` and `--machine` work here too.

## Examples

### Send the branch you are on

```bash
takewhale push
```

### Publish a new branch

```bash
takewhale push -u origin feature/hero-shot
```

With no `REFSPEC`, a new branch other than `main` or `master` needs `-u` or `--no-track` the first time.

### Send every branch and tag

```bash
takewhale push --all --tags
```

### Force safely after a rebase

```bash
takewhale push --force-with-lease
```

If someone pushed since your last fetch, the push is refused and nothing changes on the server. Run `takewhale fetch`, look at their work, then try again.

### Delete a branch on the server

```bash
takewhale push origin --delete feature/old-branch
```

### Check before sending

```bash
takewhale push --dry-run
```

### Fix a damaged chunk on the server

```bash
takewhale push --repair
```

Use this when you think the server holds a broken chunk. Your local copy is the source of truth.

Takewhale repairs everything it can. If something cannot be repaired, the command ends with a non-zero exit code.
The message shows how many objects were repaired, how many were not, and their first IDs.
Run the same command on another computer that still has the files.

With `--machine`, the error code is `unrepairable`, and `details` holds the counts and IDs.

## Partial clones

A partial clone (made with `clone --partial`) does not hold every large file. So these limits apply:

- You can push only to the remote you cloned from.
- If that remote's URL now points at another server, the push is refused. Clone again from that server.
- `--repair` is refused. Run it from a full clone.

## Busy or slow servers

- When the server is busy it answers 503 with a wait time. Takewhale waits and tries again.
- Safe requests also retry after network errors.
- Retries stop after `TAKEWHALE_RETRY_BUDGET_SECS` seconds. The default is 120.
- Branch moves, locks and the start or end of a multipart upload are never retried.

## Common errors

| Message | What to do |
|---|---|
| `Branch '<name>' is not on the server yet.` | Run `takewhale push -u origin <name>`. Under `--machine` the code is `no_upstream`. |
| Remote not set up (code `remote_missing`) | Add it with `takewhale remote add origin <url>`. |
| `--force-with-lease: no remote-tracking ref for '<remote>/<branch>'` | Run `takewhale fetch <remote>` first. |
| `--force-with-lease only supports branches` | Use it with a branch, not a tag. |
| `HEAD is detached, please specify a refspec` | Name the branch, for example `takewhale push origin main`. |
| `Nothing to push - no commits yet` | Save a version first with `takewhale commit`. |
| `Push failed: ... (already applied: ...)` | A storage error stopped the push part way. The listed branches did move, and their tracking refs are updated. Fix the cause and push again. |
| A 413 answer that names a size limit | One piece of data is larger than the server accepts. The message names the limit. |
| `this is a partial clone of '<remote>'` | Push to that remote instead. |

## See also

- [takewhale pull](./pull.md): get versions from a server
- [takewhale fetch](./fetch.md): download without changing your files
- [takewhale remote](./remote.md): manage remotes
- [takewhale branch](./branch.md): manage branches
