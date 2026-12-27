# Settings

This page explains where Takewhale keeps its settings and how you change them. Read it when you want to set your name, tune a repository or connect a server.

For every key in full detail, see the [Configuration Reference](./reference/config.md).

## Where settings live

Takewhale reads settings from four places. Each place is read by a different program, so a setting only works in the right place.

| Place | What it holds | Read by |
|-------|---------------|---------|
| `~/.takewhaleconfig` | Your name and email, for every repository | `takewhale` |
| `.takewhale/config.toml` | Settings for one repository | `takewhale` |
| `takewhale-server.toml` | Settings for the server | `takewhale-server` |
| Environment variables | Short-term overrides, mostly for tuning and scripts | both programs |

This picture shows which program reads which place.

```mermaid
flowchart LR
    U["~/.takewhaleconfig"] --> CLI["takewhale"]
    R[".takewhale/config.toml"] --> CLI
    E["Environment variables"] --> CLI
    E --> SRV["takewhale-server"]
    S["takewhale-server.toml"] --> SRV
    CLI -->|"talks over HTTP"| SRV
```

> **Note:** The server never reads a repository's `config.toml`. The `takewhale` program never reads `takewhale-server.toml`. A server setting placed in a repository file does nothing.

`~/.takewhaleconfig` sits in your home folder. Takewhale finds your home folder from `HOME`, then `USERPROFILE`. Only a full path counts.

## Change settings with `takewhale config`

You can edit `config.toml` by hand, but the `config` command is safer. It checks each value before it saves it.

| Command | What it does |
|---------|--------------|
| `takewhale config set <key> <value>` | Saves a value |
| `takewhale config get <key>` | Shows one value |
| `takewhale config list` | Shows every key you can set, with its value |
| `takewhale config unset <key>` | Removes a value, so the default applies again |
| `takewhale config schema` | Shows each key's type, default and a short description |

Add `--global` to work with `~/.takewhaleconfig` instead of the repository. `--global` only accepts `author.name` and `author.email`.

```bash
takewhale config set --global author.name "Your Name"
takewhale config set --global author.email you@example.com
takewhale config get --global author.name
```

## Keys you can set

Run these inside a repository. Keys marked secret ask you for the value when you leave it out, so it stays out of your shell history.

| Key | What it does | Default |
|-----|--------------|---------|
| `author.name` | Name saved on your commits | not set |
| `author.email` | Email saved on your commits | not set |
| `performance.upload_concurrency` | How many chunks `push` uploads at once | 32 |
| `performance.download_concurrency` | How many chunks `pull` and `fetch` download at once | 32 |
| `performance.pack_workers` | How many pack-writing workers the server uses | 8 |
| `storage.create_dirs` | Disk storage: create missing folders | `true` |
| `storage.sync` | Disk storage: flush each write to disk (slower, safer) | `false` |
| `storage.file_permissions` | Disk storage: permissions for stored files | `0644` |
| `storage.region` | S3 storage: bucket region | not set |
| `storage.endpoint` | S3 storage: address of an S3-compatible service | not set |
| `storage.access_key_id` | S3 storage: access key (secret) | not set |
| `storage.secret_access_key` | S3 storage: secret key (secret) | not set |
| `storage.credentials_path` | Google Cloud Storage: service-account file | not set |
| `remotes.<name>.url` | Server address for a remote | not set |
| `remotes.<name>.fetch` | Different address for fetching | the `url` |
| `remotes.<name>.push` | Different address for pushing | the `url` |
| `remotes.<name>.token` | Sign-in token (secret, kept in the OS keychain) | not set |
| `remotes.<name>.api_key` | API key (secret, kept in plain text in `config.toml`) | not set |

A `performance` key you set wins. When it is not set, Takewhale reads an environment variable: `TAKEWHALE_UPLOAD_CONCURRENCY`, `TAKEWHALE_DOWNLOAD_CONCURRENCY` or `TAKEWHALE_PACK_WORKERS`. When neither is set, the default in the table applies. Pack downloads use 24 instead of 32.

> **Note:** `storage.create_dirs`, `storage.sync` and `storage.file_permissions` are checked and saved, but nothing uses them yet. Changing them has no effect today.

## What a new repository looks like

`takewhale init` writes a `config.toml` like this one. The numbers and ID differ in every repository.

```toml
cdc_seed = 14394672090105936255
repo_namespace = "my-project"
layout_version = 2
repo_id = "675026be7964b8af"
config_version = 4

[storage]
backend = "filesystem"
base_path = ".takewhale/objects"
create_dirs = true
sync = false
file_permissions = "0644"

[performance]

[author]

[remotes]

[branches]

[protected_branches]

[custom]
```

> **Warning:** Do not change `cdc_seed`, `repo_namespace`, `layout_version` or `repo_id`. Takewhale sets them once. Changing them can make stored data unreachable.

## Which name and email Takewhale uses

Takewhale checks these places in order and uses the first one that is set:

1. The `--author "Name <email>"` option on the command.
2. The `TAKEWHALE_AUTHOR_NAME` and `TAKEWHALE_AUTHOR_EMAIL` environment variables.
3. `[author]` in the repository's `config.toml`.
4. `[author]` in `~/.takewhaleconfig`.

If none is set, `commit`, `merge`, `rebase`, `cherry-pick`, `revert`, annotated `tag` and `lock create` stop with an error. Takewhale never guesses a name from your computer account.

## How Takewhale finds your server sign-in

When a command talks to a server, Takewhale looks for a sign-in in this order. It uses the first one it finds.

```mermaid
flowchart TD
    A["Command needs a sign-in"] --> B{"TAKEWHALE_TOKEN or<br/>TAKEWHALE_API_KEY set?"}
    B -->|yes| C["Use it"]
    B -->|no| D{"token or api_key<br/>in config.toml?"}
    D -->|yes| C
    D -->|no| F{"Saved in the<br/>OS keychain?"}
    F -->|yes| C
    F -->|no| G["Send no sign-in"]
```

- `takewhale auth login` and `takewhale remote add --token` save the sign-in in your operating system's keychain. So does `takewhale config set remotes.<name>.token`.
- A `token` or `api_key` written into `config.toml` is stored as plain text. After it works once, Takewhale also copies it into the keychain.
- Sign-ins from environment variables are never copied into the keychain.
- Set `TAKEWHALE_NO_KEYRING` to skip the keychain completely.

See [Authentication](./reference/authentication.md) for the full sign-in guide.

## Things you cannot set

- **Compression.** There is no compression setting. Takewhale picks the method from the file type.
- **Unknown keys.** A key Takewhale does not know is an error, not silently ignored. Put your own keys under `[custom]`, which Takewhale keeps but never reads.
- **Removed sections.** `[app]`, `[observability]`, `[security]`, `[performance.cache]` and `performance.buffer_size` were removed in `config_version` 4. An older file is updated by itself the first time you load it. A backup is kept as `config.toml.bak`.

These environment variables were removed in v0.4.0 and do nothing: `TAKEWHALE_APP_*`, `TAKEWHALE_LOG_LEVEL`, `TAKEWHALE_METRICS_ENABLED`, `TAKEWHALE_METRICS_PORT`, `TAKEWHALE_COMPRESSION_ENABLED`, `TAKEWHALE_COMPRESSION_LEVEL`, `TAKEWHALE_MAX_CONCURRENCY`, `TAKEWHALE_BUFFER_SIZE`, `TAKEWHALE_HTTPS_ENABLED` and `TAKEWHALE_AUTH_ENABLED`.

> **Tip:** To turn on server metrics, use `TAKEWHALE_METRICS_ADDR` (for example `127.0.0.1:9090`). To see more log output from `takewhale`, set `TAKEWHALE_LOG=debug`.

## Server settings

The server reads `takewhale-server.toml` from the folder you start it in. Use `--config <path>` to point at another file. Run `takewhale-server init` to create the file with a short set of questions.

Options on the command line, such as `--port`, `--host` and `--data-dir`, win over the file.

## Learn more

- [Configuration Reference](./reference/config.md): every key, including server keys.
- [Environment Variables](./reference/environment.md): every variable and its default.
- [Storage Backend Configuration](./guides/storage-config.md): set up S3, Azure or Google Cloud Storage.
- [config command](./cli/config.md): every option of `takewhale config`.
