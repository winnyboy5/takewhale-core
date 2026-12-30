# takewhale config

`config` reads and changes settings, such as the name and email saved on your versions.
It works on this repository's settings, or with `--global` on your user-wide name and email.

## When to use it

- You set your name and email before your first save.
- You tune upload or download speed for one repository.
- You check which settings exist and what they default to.

## Usage

```bash
takewhale config get <KEY> [--global]
takewhale config set <KEY> [VALUE] [--global]
takewhale config unset <KEY> [--global]
takewhale config list [--global]
takewhale config schema
```

## Subcommands

| Subcommand | What it does |
|---|---|
| `get <KEY>` | Print one value. Fails if the key is not set. |
| `set <KEY> [VALUE]` | Set a value. Leave out `VALUE` for a secret, and you are asked for it. |
| `unset <KEY>` | Remove a value, so the default applies again. |
| `list` | List every settable key and its value. |
| `schema` | Describe every key: type, default and meaning. |

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--global` | Use your user-wide file `~/.takewhaleconfig` instead of this repository. Works with `get`, `set`, `unset` and `list`. Accepts only `author.name` and `author.email`. | off |

The [global options](./README.md#options-every-command-takes) work too.

## Set your name and email

Do this once per computer. Every repository then uses it.

```bash
takewhale config set --global author.name "Sam Lee"
takewhale config set --global author.email sam@example.com
```

```text
✓ author.name = Sam Lee (user-wide)
✓ author.email = sam@example.com (user-wide)
```

Set it for one repository only by leaving out `--global`:

```bash
takewhale config set author.name "Sam Lee"
takewhale config set author.email sam@example.com
```

### Which name wins

Takewhale looks for your name and email in this order. The first one it finds wins.

```mermaid
flowchart LR
    A["Command flag<br/>(such as --author)"] --> B["TAKEWHALE_AUTHOR_NAME<br/>and _EMAIL"]
    B --> C["Repository<br/>config.toml"]
    C --> D["User-wide<br/>~/.takewhaleconfig"]
    D --> E["None: the command refuses"]
```

Takewhale never guesses a name. With none set, these commands stop with the error `author_missing`: `commit`, `merge`, `pull` when it merges, `revert`, `rebase`, `cherry-pick`, annotated `tag` and `lock`.

`~/.takewhaleconfig` lives in your home folder. Takewhale finds home from `HOME`, then `USERPROFILE`, and uses it only when it is a full path.

> **Tip:** `config get author.name` reads one file only: the repository, or the user-wide file with `--global`. It does not show which one wins.

## Settings you can change

Run `takewhale config schema` for the full, current list.

| Key | What it does | Default |
|---|---|---|
| `author.name` | Name saved on your versions. | not set |
| `author.email` | Email saved on your versions. Must look like an address. | not set |
| `performance.upload_concurrency` | Parallel chunk uploads on push. | `TAKEWHALE_UPLOAD_CONCURRENCY`, then 32 |
| `performance.download_concurrency` | Parallel chunk downloads on pull and fetch. | `TAKEWHALE_DOWNLOAD_CONCURRENCY`, then 32 |
| `performance.pack_workers` | Pack-write workers when a server serves this repository. | `TAKEWHALE_PACK_WORKERS`, then 8 |
| `storage.create_dirs` | Local disk storage: make missing folders. | `true` |
| `storage.sync` | Local disk storage: sync each write to disk. Slower, safer. | `false` |
| `storage.file_permissions` | Local disk storage: permissions for stored files. | `0644` |
| `storage.region` | S3 storage: bucket region. | not set |
| `storage.endpoint` | S3 storage: custom endpoint, for MinIO and other S3-compatible services. | not set |
| `storage.access_key_id` | S3 storage: access key id. Secret. | not set |
| `storage.secret_access_key` | S3 storage: secret access key. Secret. | not set |
| `storage.credentials_path` | GCS storage: service-account JSON file. | Application Default Credentials |
| `remotes.<name>.url` | Server URL of the remote `<name>`. | not set |
| `remotes.<name>.fetch` | Fetch URL, when it differs from the URL. | not set |
| `remotes.<name>.push` | Push URL, when it differs from the URL. | not set |
| `remotes.<name>.token` | Login token for the remote. Secret. Kept in the OS keychain, never in `config.toml`. | not set |
| `remotes.<name>.api_key` | API key for the remote. Secret. Kept in plain text in `config.toml`. | not set |

Some settings are left out on purpose:

- The storage type, bucket, base path and prefix. Changing them would lose stored data.
- Branch tracking and branch protection. Use [branch](./branch.md) and [pull](./pull.md).

`push`, `pull` and `fetch` read the `performance.*` keys. `clone` does not, because the repository does not exist yet. Use environment variables to tune a clone.

## Secrets

`get` and `list` never print a secret value. They print `set` instead.

To set a secret without putting it on the command line, leave out the value. In a terminal you are asked for it. With no terminal the command stops with `Not a terminal` and names this way. From a program, send it on stdin:

```bash
echo "the-secret" | takewhale --machine --secret-stdin config set storage.secret_access_key
```

> **Warning:** `storage.access_key_id`, `storage.secret_access_key` and `remotes.<name>.api_key` are stored in plain text in `config.toml`. Prefer a token kept in the OS keychain.

## Examples

Read one value:

```bash
takewhale config get author.email
```

List every key and its value:

```bash
takewhale config list
```

Remove a setting so the default applies:

```bash
takewhale config unset performance.upload_concurrency
```

## Common errors

| Message | What to do |
|---|---|
| `unknown config key "auther.name". Supported keys: …` | You mistyped a key. Pick one from the list. |
| `--global supports only author.name and author.email` | Set other keys without `--global`. |
| `author.name is not set` | `get` found no value in that file. Set it, or try `--global`. |
| `… must be true or false` | Give `true` or `false`. |
| `… must be at least …` | Give a number in the allowed range. `schema` shows the range. |

## See also

- [commit](./commit.md): needs your name and email.
- [remote](./remote.md): add servers and store their tokens.
- [Configuration reference](../reference/config.md): every `config.toml` setting.
- [Environment Variables](../reference/environment.md)
