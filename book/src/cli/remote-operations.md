# Remote operations

These commands move versions between your computer and a Takewhale server. Read this page to see how they fit together and how sign-in works.

## Commands

| Command | Use it to |
|---|---|
| [clone](./clone.md) | Copy a server repository to your computer. |
| [remote](./remote.md) | Add, change and remove server addresses. |
| [fetch](./fetch.md) | Download new versions without changing your files. |
| [pull](./pull.md) | Download new versions and add them to your branch. |
| [push](./push.md) | Send your versions to the server. |
| [download](./download.md) | Get one file by path, without cloning. |

## How the commands fit together

This picture shows which way each command moves versions.

```mermaid
flowchart LR
    S["Server"] -->|"clone, fetch"| T["Your tracking refs"]
    T -->|"merge"| B["Your branch"]
    S -->|"pull"| B
    B -->|"push"| S
```

- `fetch` updates your tracking refs, `refs/remotes/<remote>/*`. Your files do not change.
- `pull` is a fetch and then a merge or rebase.
- `push` sends your versions, then updates your tracking refs.

## How sign-in is chosen

`push`, `pull`, `fetch`, `clone` and `download` can send a sign-in to the server. Takewhale uses the first one it finds, in this order:

1. The environment variable `TAKEWHALE_TOKEN`, then `TAKEWHALE_API_KEY`.
2. `remotes.<name>.token` or `remotes.<name>.api_key` in `.takewhale/config.toml`. If both are set, `token` wins.
3. The OS keychain: the sign-in saved by `auth login` or `remote add --token`. Skipped when `TAKEWHALE_NO_KEYRING` is set.
4. None. No sign-in is sent. This works with servers that do not ask for one.

The server decides whether a request needs a sign-in.

> **Warning:** A token in `config.toml` is plain text. Prefer `auth login` or `remote add --token`, which use the keychain.

## Downloading by full URL

`download` can run outside a repository when you give a full URL. Then a sign-in is sent only if the URL's host matches one of the current repository's remotes. With no repository, or no match, no sign-in is sent. This keeps your token from going to a host you typed by mistake.

## Busy servers and retries

- A busy server answers 503 with a wait time. Takewhale waits and tries again.
- Requests that are safe to repeat also retry after network errors.
- Retries stop after `TAKEWHALE_RETRY_BUDGET_SECS` seconds. The default is 120. Set `0` for a fixed five tries.
- Branch moves and locks are never retried.

## A typical day

```bash
# Start of day: get the newest work
takewhale pull

# Save your work
takewhale add shots/
takewhale commit -m "Shot 12 lighting pass"

# Share it
takewhale push
```

To use a token for one command only:

```bash
TAKEWHALE_TOKEN=my-bearer-token takewhale pull
```
