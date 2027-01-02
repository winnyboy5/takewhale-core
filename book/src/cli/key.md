# takewhale key

`key` turns on and manages at-rest encryption for one repository.
Encryption is set per repository, and only when the repository is new and empty.

## When to use it

- You start a repository that must be stored encrypted on disk and on the server.
- You lost your master key and need the recovery code.
- You want to change the master key, for example after a laptop was stolen.

## Usage

```bash
takewhale key init
takewhale key status
takewhale key recover [CODE]
takewhale key rotate-master [--new-keyfile <PATH>]
```

## Subcommands

| Subcommand | What it does |
|---|---|
| `init` | Make this repository's encryption key and turn encryption on. Prints a one-time recovery code. |
| `status` | Show whether the repository is encrypted, how it unlocks, and whether the key opens the stored data. |
| `recover [CODE]` | Unlock with the recovery code and lock the key again under this computer's master key. |
| `rotate-master` | Lock the repository key under a new master key. |

| Flag | What it does | Default |
|---|---|---|
| `--new-keyfile <PATH>` | With `rotate-master`: the file that holds the new master key. Needed when you move from one key file to another. | the usual sources |

The [global options](./README.md#options-every-command-takes) work too.

> **Tip:** Leave out `CODE` for `recover`. You are asked for it, so it does not land in your shell history.

## The two keys

This picture shows how the two keys protect your data.

```mermaid
flowchart LR
    M["Master key<br/>(keyfile, keychain<br/>or passphrase)"] -- "locks" --> K["Repository key"]
    RC["Recovery code"] -- "also unlocks" --> K
    K -- "encrypts" --> O["Your stored data"]
```

- The **repository key** encrypts the data. It never changes.
- The **master key** locks the repository key. It is not stored in the repository.
- The **recovery code** is the only other way in.

Takewhale takes the master key from the first of these it finds:

1. The file named by `TAKEWHALE_ENCRYPTION_KEYFILE`.
2. The OS keychain.
3. A passphrase you type.

## Turn on encryption

`key init` refuses once the repository holds data. Encrypting data that is already there would mean rewriting all of it. So run it first:

1. Make the repository.

   ```bash
   takewhale init my-project
   cd my-project
   ```

2. Turn on encryption, before the first `add`.

   ```bash
   takewhale key init
   ```

3. Write the recovery code down and keep it safe.
4. Work as usual.

   ```bash
   takewhale add .
   takewhale commit -m "First version"
   ```

Keep the master key on removable media instead of the keychain:

```bash
TAKEWHALE_ENCRYPTION_KEYFILE=/media/usb/takewhale.key takewhale key init
```

Takewhale cannot turn encryption off, encrypt an existing repository, or replace the repository key. Each would mean rewriting every object.

## Change the master key

```bash
takewhale key rotate-master
takewhale key rotate-master --new-keyfile /media/usb/new.key
```

`rotate-master` changes only what protects the repository key. No data is rewritten, and the recovery code keeps working. Use it after a lost laptop, to change a passphrase, or to move between the keychain and a key file.

## Work with a server

- The first `push` gives the server a copy of the repository key, locked, so it can serve data it never sees in the clear.
- `clone` takes the key back and locks it under your computer's master key. An encrypted repository clones like any other.

Takewhale refuses, before it sends anything, when the two sides disagree:

- You push to a server that holds a different key.
- You push an unencrypted repository to a server that holds a key.
- You pull encrypted data into a repository with no key.

> **Warning:** If you lose both the master key and the recovery code, nobody can recover the data. Not Takewhale, not anyone.

## Environment

| Variable | What it does |
|---|---|
| `TAKEWHALE_ENCRYPTION_KEYFILE` | Path to a file that holds the master key. Used before the keychain. |
| `TAKEWHALE_NO_KEYRING` | Do not use the OS keychain. |

## Common errors

| Message | What to do |
|---|---|
| `key init` refuses: the repository already holds objects | Start a new repository and run `key init` before the first `add`. |
| Wrong recovery code | Check the code and try again. |
| `Not a terminal; pass the recovery code with --code ...` | No terminal to ask in. Pass `--code`, or send it on stdin with `--machine --secret-stdin`. |
| `Not a terminal; set TAKEWHALE_ENCRYPTION_KEYFILE ...` | No terminal to ask for the passphrase. Set `TAKEWHALE_ENCRYPTION_KEYFILE`, or send the passphrase on stdin with `--machine --secret-stdin`. |
| `Not a terminal; send the passphrase on stdin ...` | The repository is wrapped with a passphrase and there is no terminal to ask for it. Send it on stdin with `--machine --secret-stdin`. |
| `pass the recovery code on stdin with --secret-stdin, not as an argument` | With `--machine`, send the code on stdin with `--secret-stdin`. |
| `wrong key file: the key in ... opens none of the N encrypted object(s) checked` | The key file is another repository's, or the data checked is damaged. Every command that reads or writes data stops and changes nothing. Put this repository's own `.takewhale/encryption-key` back. `key status` shows the same check. |
| A push or pull refused over keys | The two sides have different keys, or one has none. Check that you push to and pull from the right repository. |

## See also

- [Security architecture](../architecture/security.md)
- [auth](./auth.md): server logins and API keys. These are not encryption keys.
