# takewhale auth

`auth` logs you in to a Takewhale server and manages accounts, API keys and access.
Admins also use it to add users and grant access to repositories.

## When to use it

- The server needs a login before you clone, push or pull.
- You need an API key for CI.
- You are an admin and want to add a user or give access to a repository.

## Usage

```bash
takewhale auth login    [--server <URL>] [--username <NAME>] [--token <TOKEN> | --api-key <KEY>]
takewhale auth register [--server <URL>] [--username <NAME>] [--email <EMAIL>]
takewhale auth status   [--server <URL>]
takewhale auth logout   [--server <URL>] [--all]
takewhale auth passwd   [--server <URL>]
takewhale auth whoami   [--server <URL>]
takewhale auth key      <create | list | revoke> ...
takewhale auth admin    <subcommand> ...
```

Every subcommand takes `--server <URL>`. Inside a repository it defaults to the `origin` remote, so you rarely need it.

A server with logins turned off has no `auth` routes. These commands then say so plainly, instead of showing a raw HTTP error.

## Subcommands

| Subcommand | What it does |
|---|---|
| `login` | Log in and store the login. |
| `register` | Make a new account on the server. |
| `status` | Show which stored login is in use, and the server's login mode. |
| `logout` | Delete the stored login for a server. |
| `passwd` | Change your own password. |
| `whoami` | Show your name, role and the repositories you can reach. |
| `key` | Manage your own API keys. |
| `admin` | Manage users and access. Needs the admin role. |

### login flags

| Flag | What it does | Default |
|---|---|---|
| `--server <URL>` | Server to log in to. | `origin` |
| `--username <USERNAME>` | Username or email. | asked |
| `--token <TOKEN>` | Store this token instead of asking for a password. | none |
| `--api-key <API_KEY>` | Store this API key instead of asking for a password. | none |

`--token` and `--api-key` cannot be used together. With neither, you are asked for a password.

Inside a repository, a login also sets that repository's `author.name` and `author.email` to your account, so your saves carry your account's name.

### register flags

| Flag | What it does | Default |
|---|---|---|
| `--username <USERNAME>` | Username for the new account. | asked |
| `--email <EMAIL>` | Email for the new account. | asked |

When stdin is piped, `register` reads username, email and password one per line. `passwd` reads the current and new password the same way.

### logout flags

| Flag | What it does | Default |
|---|---|---|
| `--all` | Remove every stored login, not just this server's. | off |

### key subcommands

| Command | What it does |
|---|---|
| `key create --name <NAME> [--permissions <LIST>]` | Make an API key. `--name` is a label, such as `ci`. `--permissions` is a comma list. It defaults to your own permissions. |
| `key list` | List your keys: ids and details, never the secret. |
| `key revoke <ID> [--yes]` | Revoke a key. Admins can revoke anyone's. |

The key's secret is shown once, when you make it. Copy it straight away.

### admin subcommands

All need the admin role. Others get a 403 error. `<USER>` is a username or user id.

| Command | What it does |
|---|---|
| `admin list-users` | List every account. |
| `admin set-role <USER> <ROLE>` | Change a role: `read`, `write` or `admin`. |
| `admin create-user <USER> --role <ROLE> [--email <EMAIL>]` | Make an account, for servers with closed sign-up. |
| `admin reset-password <USER>` | Set a new password for a user who forgot theirs. |
| `admin disable-user <USER> [--yes]` | Suspend an account. Its sessions stop on their next request. |
| `admin enable-user <USER>` | Restore a suspended account. |
| `admin list-grants <USER>` | List the repositories a user can reach. |
| `admin repo-access <REPO>` | List who can reach a repository. |
| `admin grant <USER> <REPO> <LEVEL>` | Give access to one repository: `read`, `write` or `admin`. |
| `admin revoke-grant <USER> <REPO> [--yes]` | Remove access to one repository. |

`key revoke`, `admin disable-user` and `admin revoke-grant` ask before they act. Pass `--yes` to skip the question. With `--machine`, `--yes` is required.

The [global options](./README.md#options-every-command-takes) work with every subcommand.

## Which login Takewhale uses

Takewhale checks three places, in order. The first one with a login wins.

```mermaid
flowchart TD
    A["Need a login"] --> B{"TAKEWHALE_TOKEN or<br/>TAKEWHALE_API_KEY set?"}
    B -- yes --> BE["Use it"]
    B -- no --> C{"Token or API key<br/>for this remote in config?"}
    C -- yes --> CE["Use it"]
    C -- no --> D{"Login in the OS keychain?"}
    D -- yes --> DE["Use it"]
    D -- no --> E["Go without a login"]
```

`auth login` stores your login in the keychain. `auth status` shows which place is in use. That explains "it works in one terminal but not another": usually an environment variable hides a stored login.

Set `TAKEWHALE_NO_KEYRING` to skip the keychain.

## Roles and grants

`whoami` shows both a role and grants, because access has two layers.

- A **role** covers the whole account: `read`, `write` or `admin`.
- A **grant** covers one repository: `read`, `write` or `admin`.
- An **API key** has its own permission list. It is never wider than its owner's. Revoking a key does not change the owner's role or grants.

For an API key, `grants` lists the account's grants; the key's `permissions` limit them.

## Examples

Log in and check:

```bash
takewhale auth login --server https://takewhale.example.com
takewhale auth status
takewhale auth whoami
```

Make an API key for CI:

```bash
takewhale auth key create --name ci
```

In CI, give the key as `TAKEWHALE_API_KEY`. Never save it in a repository.

Revoke a key:

```bash
takewhale auth key list
takewhale auth key revoke <ID>
```

Give a user write access to one repository:

```bash
takewhale auth admin grant alex my-project write
```

Log out everywhere:

```bash
takewhale auth logout --all
```

## Environment

| Variable | What it does |
|---|---|
| `TAKEWHALE_TOKEN` | Login token. Checked first. |
| `TAKEWHALE_API_KEY` | API key. Checked with `TAKEWHALE_TOKEN`. |
| `TAKEWHALE_NO_KEYRING` | Skip the OS keychain. |
| `TAKEWHALE_AUTH_TIMEOUT_SECS` | Connect and read timeout for `auth` calls. Default `60`. `0` means no timeout. |

## Common errors

| Message | What to do |
|---|---|
| `Not a terminal; pass --username ...` (or `--email`), or `Not a terminal; pipe the password on stdin ...` | No terminal to ask in. Pass the flag it names, or pipe the value on stdin. A password can also go on stdin with `--machine --secret-stdin`. |
| `credential was rejected (401 Unauthorized)` | Log in again with `auth login`. Check `auth status` for an environment variable that hides your login. |
| A 403 error from `admin` | Your account does not have the admin role. |
| Server says logins are off | The server runs without logins. You do not need `auth` there. |
| A confirmation error with `--machine` | Add `--yes`. |

## See also

- [Authentication](../reference/authentication.md): how the server checks logins.
- [key](./key.md): repository encryption keys. These are not API keys.
- [Environment Variables](../reference/environment.md)
