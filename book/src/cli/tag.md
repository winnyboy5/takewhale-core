# takewhale tag

A tag is a fixed name for one version, such as `v1.0` or `approved-2026-q4`. Use tags to mark releases and sign-offs, so you can find them again.

## When to use it

- You ship or hand over a version and want to name it.
- A client approved a version and you want a record.
- You want to sign a release so others can check it was not changed.

## Usage

```bash
takewhale tag create <NAME> [COMMIT] [OPTIONS]
takewhale tag list [PATTERN] [OPTIONS]
takewhale tag show <NAME> [--full]
takewhale tag verify <NAME>
takewhale tag delete <NAME>...
```

`COMMIT` is the version to tag: a branch, a tag, a short or full id, or a form like `HEAD~2`. The default is `HEAD`, your latest version.

## Two kinds of tag

This picture shows how each kind points at a version.

```mermaid
flowchart LR
    L["Lightweight tag"] --> V["Version"]
    A["Annotated tag"] --> T["Tag object: message, tagger, signature"]
    T --> V
```

| Kind | How to make it | What it holds |
|---|---|---|
| Lightweight | `tag create <NAME>` | Just a name that points at the version. |
| Annotated | `tag create <NAME> -m "<message>"` | A tag object with a message, a tagger, a date and an optional signature. |

Tags live under `.takewhale/refs/tags/`. `push --tags` sends them to the server.

## Who the tag is by

An annotated tag needs a tagger name and email. Takewhale uses `--tagger` and `--email` if you give them. Otherwise it uses your configured author. It never guesses. If none is set, it refuses with the code `author_missing`.

## Flags

`tag create`:

| Flag | What it does | Default |
|---|---|---|
| `-a`, `--annotated` | Make an annotated tag. Needs `-m`. | Off |
| `-m`, `--message <MESSAGE>` | Make an annotated tag with this message. | None |
| `--tagger <NAME>` | Tagger name for an annotated tag. | Your `author.name` |
| `--email <EMAIL>` | Tagger email for an annotated tag. | Your `author.email` |
| `-f`, `--force` | Replace a tag that already has this name. | Off |

Giving `-m`, `--tagger` or `--email` also makes the tag annotated.

`tag list`:

| Flag | What it does | Default |
|---|---|---|
| `PATTERN` | Only list tags that match this glob, such as `v1.*`. | All tags |
| `-n`, `--info` | Show the version each tag points at. | Off |
| `--sort <KEY>` | `refname` (or `name`) sorts by name. `version` sorts by version number. | `refname` |
| `--reverse` | Reverse the order. | Off |

`tag show`:

| Flag | What it does | Default |
|---|---|---|
| `--full` | Show full details of the tagged version. | Off |

`tag delete`:

| Flag | What it does | Default |
|---|---|---|
| `NAME...` | One or more tags to delete. | None |
| `-y`, `--yes` | Accepted. Delete does not ask in any case. | Off |

Each delete prints the id the tag pointed to, for example `Deleted tag 'v1.0' (was <id>)`. `<id>` is the full 64-character id. To make the tag again, run `takewhale tag create v1.0 <id>`.

## Signing a tag

You can sign annotated tags with your existing OpenSSH ed25519 key. Signing is off by default.

1. Set `TAKEWHALE_SIGN` to `1`, `true` or `on`.
2. Takewhale uses `~/.ssh/id_ed25519`. Set `TAKEWHALE_SIGN_KEY` to use another key file.
3. Create the tag with a message.

```bash
TAKEWHALE_SIGN=1 takewhale tag create v1.0 -m "Q4 release"
takewhale tag verify v1.0
```

`tag verify` prints one of these:

- `valid signature, signed by <fingerprint>`. The tag is exactly what that key signed.
- `INVALID signature — contents do not match signature`. The command exits non-zero.
- `unsigned`.

The public key travels inside the signature. So any clone can check a tag with no setup. Whether you trust the person behind the key is your call: compare the fingerprint with them directly.

> **Warning:** A key with a passphrase is refused. Passphrase prompts are not built yet. Takewhale also does not check key file permissions, so protect the file yourself.

The signature format is Takewhale's own. It reuses your SSH key, but it is not Git's tag-signing format.

## Examples

### Tag the latest version

```bash
takewhale tag create v1.0
```

### Tag with a message

```bash
takewhale tag create v2.0 -m "Approved asset set"
```

### Tag an older version

```bash
takewhale tag create approved-2026-11 3f9a2c1
```

### List release tags, newest version first

```bash
takewhale tag list 'v*' --sort version --reverse
```

With no tags, `tag` prints `No tags. Create one: takewhale tag create <name>`. With a pattern that matches nothing, it prints `No tags match <pattern>`. With `--quiet`, an empty list prints nothing.

### See a tag's details

```bash
takewhale tag show v2.0
```

The version id is shown as 7 characters. Add `-v` to see it in full.

### Delete two tags

```bash
takewhale tag delete v1.0 v1.1
```

Deleting a tag removes the name only. `gc` cleans up the tag object later.

## Naming tips

- Releases: `v1.0`, `v1.2.3`
- Approvals: `approved/2026-q4`
- Milestones: `milestone/alpha`

A tag name cannot be empty and cannot contain spaces. Use `/` to group tags.

## Common errors

| Message | What to do |
|---|---|
| `Tag '<name>' already exists. Use --force to overwrite.` | Pick another name, or add `--force`. |
| `annotated tag requires --message` | Add `-m "<message>"`. |
| `Tag '<name>' does not exist` | Check the name with `takewhale tag list`. |
| `Warning: Tag '<name>' does not exist` (on delete) | That name was skipped. The others were deleted. |
| `Tag name cannot contain whitespace` | Use `-` or `/` instead of spaces. |
| `cannot tag: author identity is not configured` | Set `author.name` and `author.email`, or pass `--tagger` and `--email`. |
| `TAKEWHALE_SIGN is enabled but signing the tag failed` | Check the key path, and use a key without a passphrase. |

## See also

- [takewhale log](./log.md): versions with their tags
- [takewhale show](./show.md): details of a tag or version
- [takewhale push](./push.md): `--tags` sends tags
