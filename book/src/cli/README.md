# CLI overview

The `takewhale` command does everything Takewhale can do, from a terminal.
This page shows how the commands are grouped, the options every command takes, and the shortcuts you can type.

## How the commands are grouped

This map shows the five command groups. Each group has its own page in this book.

```mermaid
flowchart LR
    T["takewhale"] --> S["Core commands<br/>init, config, add, commit,<br/>status, ls-files, log, diff, show"]
    T --> B["Branches and history<br/>branch, merge, rebase, cherry-pick,<br/>bisect, stash, reset, restore,<br/>revert, tag, lock"]
    T --> R["Remote operations<br/>clone, remote, fetch, push,<br/>pull, download, auth"]
    T --> M["Media and sparse<br/>media, sparse-checkout"]
    T --> K["Maintenance<br/>gc, fsck, verify, stats,<br/>reflog, key"]
```

## Commands by task

### Save your work

Group page: [Core commands](./core-commands.md).

- [init](./init.md): make a new repository.
- [config](./config.md): read and change settings, such as your name and email.
- [add](./add.md): choose the files for the next version.
- [commit](./commit.md): save a version.
- [status](./status.md): see what changed.
- [ls-files](./ls-files.md): list every file with its status.
- [log](./log.md): see the history.
- [diff](./diff.md): see what changed between versions.
- [show](./show.md): see one version or object.

### Work with branches

Group page: [Branch management](./branch-management.md).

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

### Share with a server

Group page: [Remote operations](./remote-operations.md).

- [clone](./clone.md): copy a repository from a server.
- [remote](./remote.md): add and list servers.
- [fetch](./fetch.md): download new versions without changing your files.
- [push](./push.md): upload your versions.
- [pull](./pull.md): download and join new versions.
- [download](./download.md): download one file, with or without a repository.
- [auth](./auth.md): log in to a server and manage accounts.

### Media and partial working folders

Group page: [Media and sparse checkout](./media-sparse.md).

- [media](./media.md): read details of images, video, audio, PSD and 3D files.
- [sparse-checkout](./sparse-checkout.md): keep only some folders on disk.

### Keep the repository healthy

Group page: [Maintenance](./maintenance.md).

- [gc](./gc.md): delete data nothing uses and pack the rest.
- [fsck](./fsck.md): check the repository for damage and repair it.
- [verify](./verify.md): run a quick integrity check.
- [stats](./stats.md): show repository numbers.
- [reflog](./reflog.md): show where branches pointed before.
- [key](./key.md): turn on and manage at-rest encryption.

### Other

- `takewhale version`: show version information.
- `takewhale completions <SHELL>`: print shell completions.

## Options every command takes

| Flag | What it does | Default |
|---|---|---|
| `-C`, `--repository <PATH>` | Run as if you started in `PATH`. | current folder |
| `-v`, `--verbose` | Print more detail. | off |
| `-q`, `--quiet` | Print less. | off |
| `--color <WHEN>` | Colour output: `always`, `auto` or `never`. | `auto` |
| `--log-format <FORMAT>` | Log format: `pretty`, `full`, `compact` or `json`. You can also set `TAKEWHALE_LOG_FORMAT`. | not set |
| `--machine` | For programs: one JSON result on stdout, progress lines (NDJSON) on stderr. A prompt fails with `needs_input`. Every command except `completions` supports it. | off |
| `--secret-stdin` | With `--machine`: read secrets (passphrase, password, recovery code) from stdin, one line per prompt. | off |
| `-h`, `--help` | Print help. | |
| `-V`, `--version` | Print the version. | |

> **Tip:** Each page in this section lists only the command's own flags. The flags above work everywhere.

## Shortcuts you can type

Takewhale turns some familiar commands into its own before it runs them.

To make a branch, tag or lock, always type `create`. A bare name after `branch`, `tag` or `lock` (for example `takewhale tag v2`) makes nothing: Takewhale stops and prints the `create` form.

| You type | Takewhale runs |
|---|---|
| `takewhale checkout <branch>` | `takewhale branch switch <branch>` |
| `takewhale checkout -b <branch>` | `takewhale branch switch -c <branch>` |
| `takewhale co <branch>` | `takewhale branch switch <branch>` |
| `takewhale switch <branch>` | `takewhale branch switch <branch>` |
| `takewhale switch -c <branch>` | `takewhale branch switch -c <branch>` |
| `takewhale log -5` | `takewhale log -n 5` |
| `takewhale reflog -5` | `takewhale reflog -n 5` |
| `takewhale branch` | `takewhale branch list` |
| `takewhale tag` | `takewhale tag list` |
| `takewhale remote` | `takewhale remote list` |
| `takewhale lock` | `takewhale lock list` |

## Coming from git

Some git commands are spelled differently in Takewhale, or are not there. If you type one, Takewhale stops and prints a tip.

| git command | In Takewhale |
|---|---|
| `branch -d <name>` / `branch -D <name>` | `takewhale branch delete <name>` (add `-D` to force) |
| `branch -m [<old>] <new>` | `takewhale branch rename [<old>] <new>` |
| `rm <file>` | Delete the file, then `takewhale add <file>` |
| `mv <old> <new>` | Move the file, then `takewhale add <old> <new>` |
| `clean` | `takewhale restore --delete-new -- <files>` |
| `commit --amend` | Not supported. Save the fix as a new version with `takewhale commit`. |

`takewhale branch <name>` is not a shortcut. It fails, so a typo never makes a branch. Use `takewhale branch create <name>`.

## Exit codes

- `0`: the command worked.
- `1`: the command failed. The message says why.
- `2`: the command line was wrong, such as an unknown flag.
- `130`: you pressed Ctrl+C. Files are never left half-written, but an operation may be only partly done. Run `takewhale status` to check.

## Environment variables you meet often

| Variable | What it does |
|---|---|
| `TAKEWHALE_AUTHOR_NAME` | Your name for this command. Beats both config files. |
| `TAKEWHALE_AUTHOR_EMAIL` | Your email for this command. Beats both config files. |
| `TAKEWHALE_TOKEN` | Login token for servers. Beats stored logins. |
| `TAKEWHALE_API_KEY` | API key for servers. Beats stored logins. |
| `TAKEWHALE_NO_KEYRING` | Do not use the OS keychain. |
| `TAKEWHALE_LOG` | Turn on diagnostic logs, for example `TAKEWHALE_LOG=debug`. |

See [Environment Variables](../reference/environment.md) for the full list.
