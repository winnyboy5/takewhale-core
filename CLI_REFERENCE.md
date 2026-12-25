# Takewhale CLI Reference

This page lists every `takewhale` command and what it is for. Use it to find
the right command fast. Each command links to its full page in the book, with
every flag and example.

Run `takewhale <command> --help` to see the same help on your computer.

## Words used on this page

- **Repository:** a folder that Takewhale tracks. Its data lives in `.takewhale/`.
- **Version (commit):** a saved snapshot of your files.
- **Stage (add):** pick the changes that go into the next version.
- **Remote:** a copy of the repository on a `takewhale-server`.
- **OID:** the id of a stored object. It is a BLAKE3 hash, shown as 64 hex
  characters.

## How a change travels

This shows the usual path of a change, from your folder to the server and back.

```mermaid
flowchart LR
    A["Edit files"] --> B["takewhale add"]
    B --> C["takewhale commit"]
    C --> D["takewhale push"]
    D --> E["Server"]
    E --> F["takewhale pull"]
    F --> G["Teammate's folder"]
```

## Options for every command

| Option | What it does | Default |
|--------|--------------|---------|
| `-C, --repository <PATH>` | Run in this repository instead of the current folder | current folder |
| `-v, --verbose` | Show more output | off |
| `-q, --quiet` | Show less output | off |
| `--color <WHEN>` | Colour: `always`, `auto` or `never` | `auto` |
| `--log-format <FORMAT>` | Log style: `pretty`, `full`, `compact` or `json`. Env: `TAKEWHALE_LOG_FORMAT` | `pretty` |
| `--machine` | JSON output for programs. See [Output for programs](#output-for-programs---machine) | off |
| `--secret-stdin` | With `--machine`: read passwords and passphrases from standard input | off |
| `-h, --help` | Show help | |
| `-V, --version` | Show the version | |

## Start and save

| Command | What it does | Book page |
|---------|--------------|-----------|
| `init` | Make a new repository. `--bare` is accepted and makes the same layout | [init](book/src/cli/init.md) |
| `clone` | Copy a repository from a server. `--partial` leaves large files on the server until needed. `--sparse` checks out only some folders | [clone](book/src/cli/clone.md) |
| `add` | Stage files for the next version. Chunking and delta are on by default | [add](book/src/cli/add.md) |
| `commit` | Save the staged changes as a new version | [commit](book/src/cli/commit.md) |
| `status` | Show what changed. `--json` prints one JSON document | [status](book/src/cli/status.md) |
| `ls-files` | List every file in the folder with its status | [ls-files](book/src/cli/ls-files.md) |
| `restore` | Put files back to a saved version. It asks first; use `--yes` in scripts | [restore](book/src/cli/restore.md) |
| `config` | Read and change settings: `get`, `set`, `unset`, `list`, `schema`. `--global` saves your name and email for all repositories | [config](book/src/cli/config.md) |

## Look at history

| Command | What it does | Book page |
|---------|--------------|-----------|
| `log` | Show versions. Takes ranges like `A..B` and paths | [log](book/src/cli/log.md) |
| `diff` | Show changes between versions, the stage and your files | [diff](book/src/cli/diff.md) |
| `show` | Show one object. `--tree` lists a version's files. `<rev>:<path> --output FILE` saves a file | [show](book/src/cli/show.md) |
| `reflog` | Show where branch tips have been: `show`, `delete`, `expire` | [reflog](book/src/cli/reflog.md) |
| `bisect` | Find the version that broke something: `start`, `good`, `bad`, `skip`, `reset`, `log`, `replay` | [bisect](book/src/cli/bisect.md) |

## Branches and undo

| Command | What it does | Book page |
|---------|--------------|-----------|
| `branch` | `list`, `create`, `switch`, `delete`, `protect`, `rename`, `show`. `switch` downloads a branch that is only on the server. `takewhale checkout`, `switch` and `co` are short for `branch switch` | [branch](book/src/cli/branch.md) |
| `merge` | Join a branch into this one. `--continue` and `--abort` finish or stop a merge | [merge](book/src/cli/merge.md) |
| `rebase` | Replay versions on top of another branch | [rebase](book/src/cli/rebase.md) |
| `cherry-pick` | Copy versions onto this branch, or onto another with `--onto` | [cherry-pick](book/src/cli/cherry-pick.md) |
| `revert` | Make a new version that undoes an old one | [revert](book/src/cli/revert.md) |
| `reset` | Move the branch tip. `--soft` keeps your files. `--hard` throws changes away, after asking (or with `--yes`) | [reset](book/src/cli/reset.md) |
| `stash` | Put changes aside: `push`, `save`, `apply`, `list`, `show`, `drop`, `pop`, `clear` | [stash](book/src/cli/stash.md) |
| `tag` | Name a version: `create`, `list`, `delete`, `show`, `verify` | [tag](book/src/cli/tag.md) |

`merge`, `rebase`, `cherry-pick` and `revert` also take `--continue` after
you fix a conflict. `pull --continue` only tells you to run `merge --continue`.

## Work with a server

| Command | What it does | Book page |
|---------|--------------|-----------|
| `remote` | `add`, `remove`, `list`, `rename`, `show`, `set-url`, `ls-tree`, `ping`, and `repos` for admins | [remote](book/src/cli/remote.md) |
| `push` | Send your versions to the server. On a new branch other than `main` or `master`, plain `push` needs `-u <remote> <branch>` the first time | [push](book/src/cli/push.md) |
| `fetch` | Get new versions without changing your files. Lists new server branches | [fetch](book/src/cli/fetch.md) |
| `pull` | Fetch and merge (or `--rebase`) in one step | [pull](book/src/cli/pull.md) |
| `download` | Download one file by path, with no clone needed | [download](book/src/cli/download.md) |
| `lock` | File locks on the server: `create`, `unlock`, `list` | [lock](book/src/cli/lock.md) |
| `auth` | Sign in: `login`, `register`, `status`, `logout`, `passwd`, `whoami`, `key`, `admin` | [auth](book/src/cli/auth.md) |

`remote ping <url>` checks a server with `GET /healthz` and a 3-second limit.
Any HTTP answer counts as reachable, 401 and 403 too.

## Media and partial folders

| Command | What it does | Book page |
|---------|--------------|-----------|
| `media` | `info` shows metadata of an image, video, audio, PSD or 3D file | [media](book/src/cli/media.md) |
| `sparse-checkout` | Check out only some folders: `set`, `list`, `disable` | [sparse-checkout](book/src/cli/sparse-checkout.md) |

## Care and safety

| Command | What it does | Book page |
|---------|--------------|-----------|
| `gc` | Clean up and save space. `--repack` stores older versions as differences | [gc](book/src/cli/gc.md) |
| `fsck` | Full integrity check. `--repair` fixes what it can | [fsck](book/src/cli/fsck.md) |
| `verify` | Fast integrity check of hashes and refs | [verify](book/src/cli/verify.md) |
| `stats` | Repository numbers. `--json` and `--prometheus` too | [stats](book/src/cli/stats.md) |
| `key` | At-rest encryption: `init`, `status`, `recover`, `rotate-master` | [key](book/src/cli/key.md) |

## Other

| Command | What it does |
|---------|--------------|
| `version` | Show version details |
| `completions <SHELL>` | Print shell completions for `bash`, `elvish`, `fish`, `powershell` or `zsh` |
| `help` | Show help for a command |

## Output for programs (`--machine`)

`--machine` is for programs, like the desktop app and scripts. Every command
supports it except `completions`.

- **Standard output** gets exactly one line: a JSON envelope.
- **Standard error** gets progress lines in NDJSON (one JSON object per line).
- A prompt never waits. It fails with the code `needs_input` instead.

```bash
takewhale -C my-project --machine status
```

### The envelope

The contract version `v` is 1. It goes up only on a change that breaks callers.

```json
{"v":1,"ok":true,"data":{ }}
{"v":1,"ok":false,"error":{"code":"error","message":"..."}}
{"v":1,"ok":false,"error":{"code":"not_signed_in","message":"...","details":"..."}}
```

- `details` appears when `message` is a plain sentence. It holds the raw error
  with URL passwords and query strings removed.
- `"gc_due":true` appears when an automatic clean-up came due. The command does
  not run it. The caller runs `takewhale gc --auto` afterwards.
- A merge, rebase, cherry-pick or revert that stops on conflicts prints
  `ok:true` with `status:"conflict"` and a `conflicts` list. It exits with 1.

### Error codes

Success exits with 0. A crash (panic) exits with 2.

| `error.code` | What it means | Exit |
|--------------|---------------|------|
| `json_unsupported` | `completions` has no machine output | 2 |
| `internal` | The program crashed. This is a bug | 2 |
| `needs_input` | A prompt was reached. Collect the input and run again | 1 |
| `invalid_args` | Flags combined wrongly, or a secret was passed on the command line | 1 |
| `author_missing` | No author name and email are set. Fix: `takewhale config set --global author.name ...` and `author.email ...` | 1 |
| `keychain_unavailable` | `remote add --token` needs an OS keychain, and none can be used | 1 |
| `would_overwrite` | The step would overwrite unsaved work. Nothing was written. `message` lists the paths | 1 |
| `staged_changes` | Staged changes block a merge, rebase, cherry-pick or revert. Commit them or unstage them | 1 |
| `would_conflict` | `cherry-pick --onto` would conflict on that branch. Nothing was written | 1 |
| `would_delete` | `restore` named files not in that version. Add `--delete-new` to delete them | 1 |
| `empty_commit` | `cherry-pick` or `revert` would make a version with no change | 1 |
| `no_upstream` | A new branch has no upstream. Use `takewhale push -u <remote> <branch>` | 1 |
| `remote_missing` | That remote is not in the settings | 1 |
| `branch_not_found` | `branch switch` found the branch neither here nor on the server | 1 |
| `gc_running` | Another `gc` holds `.takewhale/gc.lock` for more than 10 seconds | 1 |
| `server_unreachable` | Nothing answered at the server address | 1 |
| `server_timeout` | The server did not answer in time | 1 |
| `not_signed_in` | The server said 401: no sign-in, or it expired | 1 |
| `no_access` | The server said 403: this account may not do that | 1 |
| `remote_not_found` | The server said 404 for the repository or path | 1 |
| `conflict` | The server said 409 | 1 |
| `request_rejected` | The server said 400 or 422 | 1 |
| `server_error` | The server said 5xx | 1 |
| `request_failed` | Any other HTTP status | 1 |
| `permission_denied` | The operating system refused access to a file | 1 |
| `file_in_use` | Another program holds the file | 1 |
| `already_exists` | A file or folder with that name exists | 1 |
| `disk_full` | No space left on the disk | 1 |
| `error` | Any other failure. `message` has the full error | 1 |

### Progress lines

One line per progress bar, about every 200 ms. The last line has `done:true`.

```json
{"type":"progress","id":3,"msg":"Pushing","pos":10,"len":100,"unit":"bytes","done":false}
```

- `id` stays the same for one bar during a run.
- `len` is `null` while the total is unknown.
- `unit` is `bytes` or `items`.
- Ignore any standard-error line that is not `type:"progress"`.

### Secrets

Under `--machine`, passwords, passphrases and recovery codes are never taken
from the command line or the environment.

- With `--machine --secret-stdin`, each prompt reads one line from standard
  input, in prompt order.
- Without `--secret-stdin`, the prompt fails with `needs_input`.
- `key recover <CODE>` and `auth login --token` or `--api-key` are
  `invalid_args` under `--machine`, because they put a secret on the command
  line.
- Commands that delete things (`reflog delete`, `reflog expire`,
  `auth key revoke`, `remote repos delete`, `fsck --purge-quarantine` and
  others) need `--yes` under `--machine`.

### Types for TypeScript

`cargo test -p takewhale-cli` writes TypeScript types for the reports into
`ui/src/api/generated/`. A hidden `__cli-tree` command prints the command tree
as JSON. The desktop tests compare it with `ui/parity.toml`, so a new flag
cannot be missed in the app.

## See also

- [The book's CLI pages](book/src/cli/README.md)
- [CONFIGURATION.md](CONFIGURATION.md)
- [env-knobs.md](env-knobs.md)
- [ARCHITECTURE.md](ARCHITECTURE.md)
