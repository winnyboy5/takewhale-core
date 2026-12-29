# takewhale remote

A remote is a saved name, such as `origin`, for a server address. `remote` adds, changes and removes these names. It can also check a server and manage the repositories on it.

## When to use it

- You made a repository with `init` and want to connect it to a server.
- The server moved to a new address.
- You want to look inside a server repository without cloning it.
- You run a server and want to create or delete repositories on it.

## Usage

```bash
takewhale remote add <NAME> <URL> [--fetch] [--token <TOKEN> | --token-stdin]
takewhale remote remove <NAME>
takewhale remote list [--verbose]
takewhale remote rename <OLD_NAME> <NEW_NAME>
takewhale remote set-url <NAME> <URL> [--push]
takewhale remote show <NAME>
takewhale remote ls-tree <REMOTE> [PATH] [--ref <REF>]
takewhale remote ping <URL>
takewhale remote repos list   [--remote <NAME> | --server <URL>]
takewhale remote repos create [--remote <NAME> | --server <URL>] <NAME>
takewhale remote repos delete [--remote <NAME> | --server <URL>] [--force] [--yes] <NAME>
```

A remote URL must start with `http://` or `https://`. `file://` and `ssh://` are not supported.

## How a remote connects things

This picture shows one name in your config pointing at a repository on a server.

```mermaid
flowchart LR
    C["Your repository"] --> N["Remote name: origin"]
    N --> U["Server address"]
    U --> S["Repository on server"]
```

Remotes are saved in `.takewhale/config.toml`:

```toml
[remotes.origin]
url = "http://localhost:3000/my-project"
```

`set-url --push` adds a separate `push` address to the same section.

## Subcommands

| Subcommand | What it does |
|---|---|
| `add` | Save a new remote name and address. |
| `remove` | Delete a remote from the config. |
| `list` | List remote names. With `-v`, also the fetch and push URLs. With none, it says how to add one; with `--quiet` it prints nothing. |
| `rename` | Give a remote a new name. Its tracking branches and every branch that tracked it move to the new name too. A name must work as a folder name: no `/`, `\`, `:`, `<>"\|?*`, no trailing dot or space, and not a name Windows reserves such as `CON`. |
| `set-url` | Change a remote's address. |
| `show` | Show a remote's URLs, its default branch, its branches and the branches you track. |
| `ls-tree` | List one folder of a server repository, without cloning. |
| `ping` | Check whether a server answers. |
| `repos` | List, create or delete repositories on a server. Admin only. |

## Flags

`remote add`:

| Flag | What it does | Default |
|---|---|---|
| `-f`, `--fetch` | Fetch every branch from the new remote right after adding it. | Off |
| `--token <TOKEN>` | Save a bearer token for this server in the OS keychain. The config file keeps no copy. | None |
| `--token-stdin` | Read the token from standard input. Needs `--machine --secret-stdin`. | Off |

`remote list`:

| Flag | What it does | Default |
|---|---|---|
| `-v`, `--verbose` | Show the fetch and push URLs too. | Off |

`remote set-url`:

| Flag | What it does | Default |
|---|---|---|
| `--push` | Set the push address instead of the fetch address. | Off |

`remote ls-tree`:

| Flag | What it does | Default |
|---|---|---|
| `PATH` | The folder to list. | Top folder |
| `--ref <REF>` | Branch, tag or version to list. | The server's default branch |

`remote repos`:

| Flag | What it does | Default |
|---|---|---|
| `--remote <NAME>` | Use the server of this remote. | `origin` |
| `--server <URL>` | Use this server address, as `scheme://host[:port]`. Wins over `--remote`. | None |
| `--force` | On `delete`: delete even if the repository is not empty. | Off |
| `--yes` | On `delete`: confirm without a question. Needed outside a terminal and with `--machine`. | Off |

## Tokens and sign-in

- `--token` stores the token in the OS keychain, keyed by the server address.
- If no keychain can be used, `add` is refused with `keychain_unavailable` and nothing is saved. This also happens when `TAKEWHALE_NO_KEYRING` is set. Use `TAKEWHALE_TOKEN` on such machines.
- Prefer `--token-stdin`, so the token stays out of your shell history.
- `TAKEWHALE_TOKEN` and `TAKEWHALE_API_KEY` win over a saved token. They are never copied into the keychain.
- `remove` keeps the saved sign-in, because other projects and `auth login` share it. Use `takewhale auth logout` to remove it.
- `set-url` to another server removes a config token or API key from the remote.
- A push address on another server needs its own sign-in: `takewhale auth login --server <push address>`.

## Checking a server with ping

`ping` asks the server's `/healthz` page once and waits at most 3 seconds.

- Any HTTP answer counts as reachable, even 401 or 403.
- Not reachable means: connection refused, timeout, unknown name or a TLS failure.
- Any user name or password in the address is ignored and never printed.
- It exits `0` in both cases.

```bash
takewhale remote ping http://localhost:3000
```

It prints `<address> answered (<status>)`, plus the server version when the server sends one. Otherwise it prints `<address> is not reachable (<reason>)`. The reason is `refused`, `timeout`, `dns`, `tls` or `other`.

## Managing repositories on a server

You need an administrator account on that server. Sign in first with [`takewhale auth login`](./auth.md), or set `TAKEWHALE_TOKEN` or `TAKEWHALE_API_KEY`.

- `repos list` prints one line per repository: name, size in bytes and last change time in Unix seconds.
- `repos create` makes an empty repository. It uses the server's `default_storage` if one is set. Otherwise it keeps the repository in the server's own folder.
- `repos delete` removes a repository from the server. It cannot be undone, so it asks first.

> **Warning:** If the server keeps repositories in a cloud bucket, `repos delete` leaves the data in the bucket and warns you. Delete that data yourself to free the space.

## Examples

### Connect a new repository to a server

```bash
takewhale remote add origin http://localhost:3000/my-project
```

### Add a remote and fetch from it

```bash
takewhale remote add upstream http://localhost:3000/upstream --fetch
```

### See remotes and their addresses

```bash
takewhale remote list -v
```

The text output does not show a password or token inside an address. `--machine` output and the desktop app show the address as saved.

### Change the address

```bash
takewhale remote set-url origin https://media.example.com/my-project
```

### Look inside a server folder

```bash
takewhale remote ls-tree origin assets/textures
```

Each line is `<type>`, a tab, `<size>`, a tab, `<path>`. The type is `blob` for a file or `tree` for a folder. A folder's size is `-`.

### Create a repository on your server

```bash
takewhale remote repos create --server http://localhost:3000 my-project
```

## Common errors

| Message | What to do |
|---|---|
| `No such remote: '<name>'` | Check the name with `takewhale remote list`. |
| `Remote '<name>' already exists` | Pick another name, or `remove` the old one first. |
| `keychain_unavailable` | Set `TAKEWHALE_TOKEN` instead of `--token`. |
| `remote '<name>' was added, but the fetch failed` | The remote is saved. Check the address and run `takewhale fetch <name>`. |
| `<address> is not reachable (refused)` | Start the server, or check the address and port. |

`remove` and `rename` do not touch tracking refs under `refs/remotes/`. After a rename, run `takewhale fetch <new-name>` to get tracking refs under the new name.

## See also

- [Remote operations](./remote-operations.md): how sign-in is chosen
- [takewhale fetch](./fetch.md): download from a remote
- [takewhale push](./push.md): send to a remote
- [takewhale clone](./clone.md): copy a server repository
