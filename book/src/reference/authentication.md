# Authentication

This page explains how a Takewhale server checks who you are, and how the `takewhale` command finds your credential.
You need it when you run a server with sign-in, or when you push and pull from one.

Sign-in is off by default.
A server with `enable_auth = false` asks for no credential at all.

## Turn on sign-in on the server

The quickest way is the setup wizard.
It writes `takewhale-server.toml` and can create the first admin account.

```bash
takewhale-server init --enable-auth
takewhale-server --config takewhale-server.toml
```

You can also set the two keys by hand in `takewhale-server.toml`:

```toml
enable_auth = true
jwt_secret = "a long random secret"
```

Or give the secret in the environment instead:

```bash
TAKEWHALE_JWT_SECRET=a-long-random-secret takewhale-server
```

- If both are set, the environment variable wins and the server logs a warning.
- With `enable_auth = true` and no secret anywhere, the server does not start.

> **Warning:** With sign-in off, the server refuses to listen on a network address other than the local machine.
> Set `TAKEWHALE_ALLOW_INSECURE_BIND=1` only if you really want an open server.

## How a team gets set up

The diagram shows who does what, from setup to the first push.

```mermaid
flowchart LR
    A["Admin runs<br/>server init"] --> B["Server starts"]
    B --> C["User runs<br/>auth login"]
    C --> D["Credential saved<br/>in keychain"]
    D --> E["clone, push, pull<br/>just work"]
```

1. The admin runs `takewhale-server init --enable-auth`.
2. The admin starts the server.
3. Each user signs in once per server:

   ```bash
   takewhale auth login --server https://host
   ```

4. Takewhale saves the credential in the system keychain, keyed by the server address.
5. Later `clone`, `push` and `pull` commands find it by themselves.

One `auth login` covers every repository on the same server.
The key is the scheme, host and port, for example `https://host:443`.

## Roles

Every account has one role.
The role gives a fixed set of permissions.

| Role | Permissions |
|------|-------------|
| `Read` | `repo:read` |
| `Write` | `repo:read`, `repo:write` |
| `Admin` | `repo:read`, `repo:write`, `repo:admin`, `user:manage` |

Self sign-up is off by default (`allow_open_registration = false`).
When you turn it on, `POST /auth/register` makes a `Read` account.
A caller cannot ask for a higher role there.

Manage accounts from the command line with `takewhale auth admin`, or with `takewhale-server admin` while the server is stopped.

## Send a credential

The server accepts two kinds of credential.
It tries them in this order.

| Order | Header | Where it comes from |
|-------|--------|---------------------|
| 1 | `Authorization: Bearer <token>` | `POST /auth/login` |
| 2 | `X-API-Key: <key>` | `POST /auth/keys`, or `takewhale auth key create` |

A request with no valid credential gets `401`.
A request whose account lacks the permission gets `403`.

The server reads your account on every request.
So these changes work on your next request, not when your token runs out:

- an admin deletes your account,
- an admin disables your account,
- an admin changes your role.

## Tokens

`POST /auth/login` returns two tokens.

| Token | Lasts | Used for |
|-------|-------|----------|
| Access token | 24 hours | Every request, as `Authorization: Bearer` |
| Refresh token | 30 days | `POST /auth/refresh`, to get a new access token |

`POST /auth/logout` revokes the access token you send with it.
Your other sessions keep working.

Password rules:

- at least 8 characters,
- at most 72 bytes, because the password hash ignores the rest,
- usernames have at least 3 characters.

Passwords are stored as bcrypt hashes, never as plain text.

## API keys

An API key suits scripts and build machines.

```bash
takewhale auth key create
takewhale auth key list
```

- Takewhale shows the key once, when you make it.
- The server keeps only a SHA-256 hash of it.
- An admin may make a key for another user.

## Grants for one repository

A grant gives one user a level on one repository.
The levels are `read`, `write` and `admin`.
A higher level includes the lower ones.

The diagram shows how the server decides, for each request.

```mermaid
flowchart TD
    R[Request] --> A{"Sign-in on?"}
    A -->|no| OK["Allow"]
    A -->|yes| U{"Signed in?"}
    U -->|no| E1["401"]
    U -->|yes| AD{"Admin role?"}
    AD -->|yes| OK
    AD -->|no| G{"Grants used<br/>for this repository?"}
    G -->|no| ROLE{"Role allows it?"}
    G -->|yes| GR{"Grant level<br/>high enough?"}
    ROLE -->|yes| OK
    ROLE -->|no| E2["403"]
    GR -->|yes| OK
    GR -->|no| E2
```

`TAKEWHALE_GRANTS_ENFORCE` decides when grants are used.

| Value | Grants are used |
|-------|-----------------|
| unset (default) | Only on repositories that have, or once had, a grant |
| `strict` | On every repository. A repository with no grants refuses everyone but admins. |
| `0` | Never. Only roles count. |

A grant on one repository never changes how other repositories are checked.

Removing the last grant, or deleting the only granted user, does not open the repository again. Only admins can open it until someone gets a grant. This also holds for a new repository with the name of a deleted one if the removed grant was made by an old version that did not record which repository it was for.
Every refusal also writes an audit event.

## Where the server keeps accounts

With sign-in on, the server saves accounts, API keys and grants to disk.
The folder is `auth_store_dir` in `takewhale-server.toml`.
By default it is an `auth/` folder next to `repos_dir`.

| File | Holds |
|------|-------|
| `users.jsonl` | Accounts |
| `api_keys.jsonl` | API key hashes |
| `grants.jsonl` | Repository grants |

- Each change rewrites the file through a temporary file, so a crash cannot leave half a file.
- A file that cannot be read stops the server at start. It is never treated as empty.
- `TAKEWHALE_AUTH_PERSIST=0` keeps everything in memory only, for tests.

## How the client finds your credential

For `clone`, `push`, `pull`, `fetch`, `download` and `lock`, Takewhale looks in three places.
It uses the first one that has a credential.

```mermaid
flowchart LR
    A["1. Environment<br/>TAKEWHALE_TOKEN"] -->|none| B["2. Remote config<br/>remotes.NAME.token"]
    B -->|none| C["3. System keychain"]
    C -->|none| D["No credential"]
```

| Order | Source | Details |
|-------|--------|---------|
| 1 | Environment | `TAKEWHALE_TOKEN` (bearer token), then `TAKEWHALE_API_KEY`. A blank value counts as unset. |
| 2 | Remote config | `remotes.<name>.token`, then `remotes.<name>.api_key`, in `.takewhale/config.toml` |
| 3 | System keychain | The entry for the server address. Skipped when `TAKEWHALE_NO_KEYRING` is set. |

With no credential, a server with sign-in answers `401`.

After a request succeeds, Takewhale copies the credential into the keychain.

- It never copies a credential from the environment. A script cannot overwrite your own sign-in.
- If a keychain credential gets `401`, Takewhale deletes that entry and tries the next source once.

> **Tip:** `takewhale remote add --token` stores the token in the keychain, not in `config.toml`.
> In scripts, `--token-stdin` with `--machine --secret-stdin` keeps the token out of your shell history.

Check which source is in use:

```bash
takewhale auth status
```

## See also

- [Server API](./api.md) — every route and its permission
- [takewhale lock](../cli/lock.md) — locks use your signed-in name
- [Security](../architecture/security.md) — the wider security model
- [Configuration Reference](./config.md) — the `[remotes]` section
