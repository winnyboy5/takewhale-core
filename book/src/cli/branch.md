# takewhale branch

`branch` lists, makes, switches, renames, protects and deletes branches.
A branch is a named line of versions. You can work on one without touching the others.

## When to use it

- You start new work and want it apart from `main`.
- You move between lines of work.
- You tidy up branches you no longer need.

## Usage

```bash
takewhale branch list [-r | -a] [-v]
takewhale branch create <NAME> [START_POINT] [-u <UPSTREAM>] [--track | --no-track]
takewhale branch switch <BRANCH> [-c] [--track] [-f]
takewhale branch delete <BRANCHES>... [-d | -D] [-r]
takewhale branch rename <OLD_OR_NEW> [NEW_NAME] [-f]
takewhale branch show [BRANCH] [-v]
takewhale branch protect <BRANCH> [--unprotect]
```

`branch` needs a subcommand. Plain `takewhale branch` runs `branch list`. `takewhale branch <name>` fails on purpose. Use `branch create <name>`.

`takewhale checkout <branch>`, `takewhale switch <branch>` and `takewhale co <branch>` run `branch switch`.

## Subcommands and flags

### list (alias `ls`)

| Flag | What it does | Default |
|---|---|---|
| `-r`, `--remote` | List remote branches. | off |
| `-a`, `--all` | List local and remote branches. | off |
| `-v`, `--verbose` | Show more per branch. | off |

### create

Makes a branch at `START_POINT`. It does not switch to it.

| Flag | What it does | Default |
|---|---|---|
| `START_POINT` | Version to start from. | `HEAD` |
| `-u`, `--set-upstream <UPSTREAM>` | Track this remote branch, as `<remote>/<branch>`. | none |
| `--track` | Track a remote branch. | off |
| `--no-track` | Do not track. | off |

### switch (aliases `checkout`, `co`; also top-level `takewhale switch`)

Moves you to a branch and updates your files.

| Flag | What it does | Default |
|---|---|---|
| `-c`, `--create` | Make the branch, then switch to it. | off |
| `--track` | With `-c` and a name like `origin/feat-a`: make local `feat-a` from it and track it. | off |
| `-f`, `--force` | Switch even with local changes. On the branch's own version it also writes back files deleted from the folder. | off |

A file whose stored data is damaged or missing does not stop the switch. Every other file is written and you are on the new branch; the command lists the files it could not write and exits with 1 (`--machine` code `files_damaged`, every file under `details`). Each keeps its old content, or is absent if it had none or its old file had to be removed to make room (a file whose name differs only in case, or a file where a folder must go). Run `takewhale fsck --repair`, then `takewhale reset --hard` to write them.

### delete (alias `rm`)

| Flag | What it does | Default |
|---|---|---|
| `-d`, `--delete-merged` | Delete only if merged. | off |
| `-D`, `--force` | Delete even if not merged. Protection still applies. | off |
| `-r`, `--remote` | Delete remote-tracking branches, such as `origin/feature`. | off |

Without `-D`, `delete` refuses a branch that is not merged.

Each delete prints the version the branch pointed to and the command that brings it back, for example `Deleted branch 'feature' (was <id>); undo: takewhale branch create feature <id>`. `<id>` is the full 64-character id, because this line may be the last record of that version.

### rename (aliases `move`, `mv`)

One name renames the current branch. Two names rename the first to the second.

| Flag | What it does | Default |
|---|---|---|
| `-f`, `--force` | Overwrite a branch that already has the new name. | off |

### show

Shows details of a branch. It uses the current branch when you give none. `-v` shows more, and the version id in full instead of 7 characters.

### protect

Stops a branch from being deleted or renamed. `--unprotect` removes the protection.

The [global options](./README.md#options-every-command-takes) work with every subcommand.

## Branches that are only on the server

A clone downloads the main branch only. Other branches stay on the server until you need one.

This picture shows what `switch` does with a branch you do not have yet.

```mermaid
flowchart TD
    S["branch switch feature"] --> L{"Local branch?"}
    L -- yes --> D["Switch to it"]
    L -- no --> R{"On the server?"}
    R -- yes --> G["Download it, track it, switch"]
    R -- no --> E["Error: not here or on the server"]
```

- `switch` asks the remote of your current branch's upstream, else `origin`. It shows the same progress as `fetch`.
- It also finds branches made on the server after your last fetch.
- With no connection it stops and changes nothing: "This branch is not downloaded yet. Connect to the server and try again."

## Examples

List branches:

```bash
takewhale branch list
```

```text
  feature
* main
```

Make a branch from `HEAD`, or from a version:

```bash
takewhale branch create feature-textures
takewhale branch create hotfix a1ee632
```

Make a branch and switch to it:

```bash
takewhale branch switch -c feature-audio
```

Work on a branch from the server:

```bash
takewhale branch switch --track -c origin/feature-lighting
```

Rename the current branch:

```bash
takewhale branch rename new-name
```

Delete a merged branch, then an unmerged one:

```bash
takewhale branch delete feature-done
takewhale branch delete -D feature-abandoned
```

Protect `main`:

```bash
takewhale branch protect main
```

## Staged files and switching

`switch` carries a staged new file over to the other branch. It refuses only when the other branch has a different file at that path. The message names the file. `-f` switches anyway. A refused switch leaves you where you were.

## Common errors

| Message | What to do |
|---|---|
| `Branch '<name>' already exists` | Pick another name, or use `rename -f` to overwrite. |
| `Invalid branch name: <name>` | A name cannot hold `..` or start or end with `/`. |
| `Cannot delete the current branch <name>` | Switch to another branch first. |
| `The branch(es) <names> are not fully merged; use -D to delete anyway` | Merge first, or use `-D`. |
| `The branch(es) <names> are protected; unprotect them first` | Run `branch protect <name> --unprotect`. |
| `Branch '<name>' is protected; unprotect it first` | `rename` refuses a protected branch. Unprotect it first. |
| `Branch '<name>' is not here or on the server.` | Check the name. With `--machine` the code is `branch_not_found`. |
| `This branch is no longer on the server.` | Someone deleted it on the server. |
| `More than one remote has a branch called '<name>'` | Use `branch create --track` with the remote you want. |
| `Switched to branch '<name>', but <n> file(s) could not be written ...` | Stored data of those files is damaged or missing. Run `takewhale fsck --repair`, then `takewhale reset --hard`. |

## See also

- [merge](./merge.md): join branches.
- [tag](./tag.md): name a version.
- [fetch](./fetch.md): learn about new server branches.
- [Branch model](../architecture/branching.md)
