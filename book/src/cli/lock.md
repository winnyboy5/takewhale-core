# takewhale lock

`lock` claims a file on the server, so others know you are editing it.
The server can then refuse pushes from others that change that file.

## When to use it

- You edit a file that cannot be merged, such as a `.psd`, `.blend` or video.
- You want to stop work being thrown away because two people changed the same file.

Every `lock` subcommand talks to the server. Nothing is stored on your computer.

## Usage

```bash
takewhale lock create <PATH> [--owner <OWNER>] [--remote <REMOTE>]
takewhale lock unlock [PATH] [--id <LOCK_ID>] [--force] [--remote <REMOTE>]
takewhale lock list [--json] [--remote <REMOTE>]
```

`PATH` is the file's path inside the repository.

Shortcuts: `takewhale lock` runs `lock list`, and `lock ls` is the same as `lock list`. To lock a file, type `lock create <path>`: a bare `takewhale lock <path>` locks nothing and prints that form.

## Flags

### create

| Flag | What it does | Default |
|---|---|---|
| `--owner <OWNER>` | Name to record as the lock owner. A server with logins ignores it and uses your account. | your author name |
| `--remote <REMOTE>` | Server to talk to. | `origin` |

### unlock

Give `PATH` or `--id`.

| Flag | What it does | Default |
|---|---|---|
| `--id <LOCK_ID>` | Release this lock id. Without it, Takewhale finds the id from the path. | none |
| `--force` | Release someone else's lock. Needs `repo:admin`. | off |
| `--remote <REMOTE>` | Server to talk to. | `origin` |

### list

| Flag | What it does | Default |
|---|---|---|
| `--json` | Print the locks as JSON. | off |
| `--remote <REMOTE>` | Server to talk to. | `origin` |

With no locks, `lock list` prints `No locks. Lock a file: takewhale lock create <path>`. With `--quiet`, it prints nothing.

The [global options](./README.md#options-every-command-takes) work too.

## Who owns your lock

When you do not pass `--owner`, and always for `unlock`, Takewhale uses your author name. It checks these in order:

1. `TAKEWHALE_AUTHOR_NAME`
2. `author.name` in the repository's `config.toml`
3. `author.name` in your user-wide `~/.takewhaleconfig`

If none is set, `lock` stops with `author_missing`. It never guesses a name. Set one with `takewhale config set --global author.name "Your Name"`.

This only matters on a server without logins. A server with logins uses your account. A lock made with a different `--owner` can only be released with `--force`.

## A lock from start to finish

This picture shows a lock taken, blocking a push, then released.

```mermaid
sequenceDiagram
    participant A as You
    participant S as Server
    participant B as Teammate
    A->>S: lock create hero.psd
    S-->>A: Locked (id 3f2a9c1b)
    B->>S: push that changes hero.psd
    S-->>B: Refused: hero.psd is locked by you
    A->>S: push your changes
    A->>S: lock unlock hero.psd
    S-->>A: Unlocked 3f2a9c1b
```

## Examples

Lock a file before you edit it:

```bash
takewhale lock create textures/hero_diffuse.psd
```

```text
✅ Locked 'textures/hero_diffuse.psd' as Sam Lee (id 3f2a9c1b)
```

List locks. Each line shows path, owner, id and time made:

```bash
takewhale lock list
```

```text
textures/hero_diffuse.psd	Sam Lee	3f2a9c1b	1731600000
```

List as JSON:

```bash
takewhale lock list --json
```

```json
[
  {
    "lock_id": "3f2a9c1b",
    "path": "textures/hero_diffuse.psd",
    "owner": "Sam Lee",
    "created_at": 1731600000
  }
]
```

Release your lock:

```bash
takewhale lock unlock textures/hero_diffuse.psd
```

Release someone else's lock, as an admin:

```bash
takewhale lock unlock --id 3f2a9c1b --force
```

## How the server checks a push

This picture shows how the server decides whether a push may go through.

```mermaid
flowchart TD
    P["Push arrives"] --> E{"Locks enforced?"}
    E -- no --> OK["Allow"]
    E -- yes --> Z{"Any locks?"}
    Z -- no --> OK
    Z -- yes --> C{"Too many versions<br/>to check?"}
    C -- yes --> W["Allow and log a warning"]
    C -- no --> T{"Touches a locked file<br/>owned by someone else?"}
    T -- no --> OK
    T -- yes --> R["Refuse the push"]
```

The server's settings:

- `TAKEWHALE_LOCKS_ENFORCE=0` turns push checks off. Locks still work, but pushes are never refused. Checks are on by default.
- `TAKEWHALE_LOCKS_MAX_COMMITS` caps how many versions a push check reads. The default is 1000. A bigger push is allowed unchecked, and the server logs `Lock enforcement fail-open for '<repo>'`.

> **Warning:** On a server without logins, the server cannot tell who pushes. So any push that touches any locked file is refused, even the lock owner's. Turn on logins if owners need to push their locked files.

Paths are compared after tidying: backslashes become `/`, and a leading `./` or `/` is dropped. So `assets\a.psd` on Windows matches `assets/a.psd`.

The server keeps locks in memory and in `<repo>/.takewhale/locks.jsonl`, so they survive a restart.

## Common errors

| Message | What to do |
|---|---|
| `takewhale lock unlock requires a PATH or --id <LOCK_ID>` | Give the path or the id. |
| `No active lock found for '<path>'` | Run `lock list` to check the path. |
| `cannot lock: author identity is not configured.` | Set your name with [config](./config.md), or pass `--owner`. |
| A conflict error on `create` | Someone else holds the lock. `lock list` shows who. |
| `Remote 'origin' not found in configuration` | Add the remote, or pass `--remote`. |

## See also

- [push](./push.md): refused when it touches someone else's locked file.
- [auth](./auth.md): log in to a server.
- [Authentication](../reference/authentication.md)
