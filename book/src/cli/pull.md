# takewhale pull

`pull` gets new versions from a server and adds them to the branch you are on. Use it to catch up with work other people pushed.

## When to use it

- Someone pushed new versions and you want them.
- You want to update your branch before you push.

## Usage

```bash
takewhale pull [OPTIONS] [REMOTE] [BRANCH]
```

- `REMOTE` is the remote name or URL. The default is the current branch's upstream remote, or `origin` when it has none.
- `BRANCH` is the branch to pull. The default is the branch you are on.

## How a pull works

This picture shows what `pull` does with the new versions.

```mermaid
flowchart LR
    A["Server branch"] --> B["Update tracking refs"]
    B --> C["Download missing data"]
    C --> D{"Your branch behind only?"}
    D -->|yes| E["Fast-forward"]
    D -->|no| F["Merge, or rebase with -r"]
```

1. Takewhale reads the server's branches and updates your tracking refs, `refs/remotes/<remote>/*`.
2. It downloads only the data you do not have. If a pull stops part way, running it again downloads only what is still missing.
3. If your branch has no new versions of its own, Takewhale moves it forward. This is a fast-forward.
4. Otherwise it merges the server branch into yours. With `--rebase` it replays your versions on top instead.

If you name a `BRANCH` that is not the one you are on, Takewhale updates that branch's tracking ref only. Your files do not change.

Before any data moves, `pull` checks that your repository and the remote agree about encryption.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `-r`, `--rebase` | Replay your versions on top of the server branch instead of merging. | Off (merge) |
| `--dry-run` | Ask the server what would change. Nothing is downloaded or written. | Off |
| `-q`, `--quiet` | Print only errors. | Off |
| `-v`, `--verbose` | Also print the remote URL and per-branch detail. | Off |

The global flags `-C`, `--color` and `--machine` work here too.

`pull` does not take `-s`, `-X` or `--continue`. They are refused with an error. To choose a merge strategy, run `takewhale fetch`, then `takewhale merge -s ours|theirs|recursive`.

## Examples

### Catch up the branch you are on

```bash
takewhale pull
```

### Replay your work on top

```bash
takewhale pull --rebase
```

### Pull a named branch

```bash
takewhale pull origin release/v2
```

This changes your files only when `release/v2` is the branch you are on.

### See what would change

```bash
takewhale pull --dry-run
```

## Your unsaved work is safe

`pull` refuses before it changes anything when an incoming file would overwrite your unsaved changes. A staged new file counts too, when the server has a different file at that path.

A pull that has to merge also refuses while any change is staged. Save it with `takewhale commit`, or unstage it with `takewhale reset <path>`. A fast-forward keeps staged changes.

## When files conflict

A conflict means both sides changed the same file. Takewhale then stops and lists the files.

- A text file gets `<<<<<<<`, `=======` and `>>>>>>>` markers.
- A binary file never gets markers, because they would break it. One side is written to disk and marked as not resolved.

To finish:

1. Edit or replace each file.
2. Run `takewhale add <path>` for each file. For a binary file this is how you accept it, even if you did not change it.
3. Finish the merge with `takewhale merge --continue`. After `pull --rebase`, use `takewhale rebase --continue`.

To give up, run `takewhale merge --abort` or `takewhale rebase --abort`.

## Partial clones

In a partial clone (made with `clone --partial`), a pull from the remote you cloned from leaves large files on the server. Takewhale writes what it left out to `.takewhale/promised`. Each large file downloads the first time something needs it. A pull from any other remote sends everything.

## Busy servers

When the server is busy it answers 503 with a wait time. Takewhale waits and tries again, within `TAKEWHALE_RETRY_BUDGET_SECS` seconds. The default is 120.

## Common errors

| Message | What to do |
|---|---|
| Remote not set up (code `remote_missing`) | Add it with `takewhale remote add origin <url>`. |
| `HEAD is detached, please specify a branch` | Name the branch: `takewhale pull origin main`. |
| `Remote ref '<ref>' not found` | Check the branch name with `takewhale remote show origin`. |
| `pull --continue is not implemented in Takewhale.` | Use `takewhale merge --continue`. |
| `pull -s/--strategy is not supported` | Run `fetch`, then `merge -s <strategy>`. |
| A refusal that lists files with unsaved changes | Save them with `commit`, or set them aside with `stash push`. |
| `cannot merge: author identity is not configured` (code `author_missing`) | Set your name and email. See [config](./config.md). |

## See also

- [takewhale fetch](./fetch.md): download without changing your files
- [takewhale merge](./merge.md): join two branches
- [takewhale rebase](./rebase.md): replay versions on a new base
- [takewhale push](./push.md): send versions to a server
