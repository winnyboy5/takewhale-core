# Security

This page explains how Takewhale protects your data: who can reach a server, how data is checked, how it can be encrypted, and how the server guards itself under load. Read it before you run a server for other people.

## Who can reach a server

| Setting | What it does | Default |
|---------|--------------|---------|
| `enable_auth` in `takewhale-server.toml` | Turns on logins with JWT tokens and API keys | Off |
| `jwt_secret` | The secret that signs login tokens. Needed when auth is on | none |
| `TAKEWHALE_ALLOW_INSECURE_BIND=1` | Lets a server with auth off listen on a network address | Not set |

A server with auth off listens only on `127.0.0.1` or `localhost`. On any other address it refuses to start, unless you set `TAKEWHALE_ALLOW_INSECURE_BIND=1`.

> **Warning:** A server with auth off and `TAKEWHALE_ALLOW_INSECURE_BIND=1` lets anyone on the network read and write every repository.

See the [Authentication reference](../reference/authentication.md) for endpoints, token details and how the client finds its login.

### Where accounts are kept

With auth on, the server keeps accounts in three files in its auth store folder:

- `users.jsonl`
- `api_keys.jsonl`
- `grants.jsonl`

Each change is written to a temporary file, then renamed into place. A file that cannot be read stops the server at start-up. It never starts with an empty user list by mistake. Set `TAKEWHALE_AUTH_PERSIST=0` to keep accounts in memory only.

### Access per repository

Each user has a role: Read, Write or Admin. A grant gives a user a level on one repository.

| `TAKEWHALE_GRANTS_ENFORCE` | What happens |
|----------------------------|--------------|
| Not set | Grants apply only to repositories that have, or once had, a grant. Others use roles only |
| `0` | Grants are ignored. Roles only |
| `strict` | Grants apply to every repository. A repository with no grants refuses everyone except admins |

Admin users can always reach every repository.

When the last grant of a repository is removed, the repository stays closed to everyone but admins until someone gets a grant.

### File locks

`takewhale lock` lets a user lock a file on the server. A push that changes a file locked by someone else is refused. Set `TAKEWHALE_LOCKS_ENFORCE=0` to turn this check off.

With auth off, a push cannot prove who owns a lock. So any push that changes a locked file is refused. See [takewhale lock](../cli/lock.md).

## How data is checked

- Every object is named by its BLAKE3 hash. Takewhale checks the hash when it reads the object back.
- A chunk read from a pack is checked against its hash before use.
- `takewhale fsck` checks a whole repository. `takewhale verify` checks commits and their signatures.

### Uploads cannot overwrite

Since 0.9.0-rc.1, chunks, packs, chunk deltas and loose objects are written once on S3-compatible storage, Azure and GCS. If the object already exists, the store answers "already there". Takewhale counts that as success and never replaces the stored bytes.

### Keys that try to escape

Every storage backend checks each key before use. It refuses `..` parts, absolute paths and Windows drive or network paths. The server also requires chunk and object names to be exactly 64 hex characters. This stops one repository from reading or writing another's data.

## Encryption of stored data

Takewhale can encrypt every object it stores. This is called at-rest encryption.

| Part | What Takewhale uses |
|------|---------------------|
| Cipher | XAES-256-GCM |
| Key from a passphrase | Argon2id |
| Envelope | Each sealed object starts with `MGEN` and version byte `2` |

### Turn it on

Run `takewhale key init` in a new, empty repository. It refuses a repository that already holds objects. Encrypting an existing repository is not supported.

| Command | What it does |
|---------|--------------|
| `takewhale key init` | Makes and stores this repository's key |
| `takewhale key status` | Shows whether the repository is encrypted and how it unlocks |
| `takewhale key recover` | Unlocks with the recovery code and locks the key again under this computer's master key |
| `takewhale key rotate-master` | Locks the repository key under a new master key |

The master key can come from a passphrase, the system keychain, or a key file named by `TAKEWHALE_ENCRYPTION_KEYFILE`. `key init` prints a recovery code. Keep it somewhere safe. With no key set, stored bytes are exactly the same as without the feature.

### Push and clone with encryption

The server needs the repository key, because uploads go straight to the bucket and the server must still check them. This diagram shows how the key travels.

```mermaid
flowchart LR
    C1["Your computer"] -->|"first push: send key"| S["Server"]
    S -->|"wrap with master key"| K["key.json in the repository"]
    C2["Another computer"] -->|"clone: ask for key"| S
    S -->|"key, with read access"| C2
```

- The server wraps the key with its own master key. The master key is read from the file set in `[encryption] master_key_path` in `takewhale-server.toml`.
- A server with `[encryption] enabled = true` and no readable master key refuses to start.
- A clone gets the key with read access, then locks it under its own master key.
- A different key for the same repository is refused with `409 Conflict`. Replacing it would make all sealed data unreadable.

This protects you if the bucket leaks. It does not protect you if the server itself is taken over.

### Cloud bucket encryption

Takewhale does not set server-side encryption on cloud buckets. There is no setting for it. Encryption that you turn on in the bucket itself still applies.

`config.toml` rejects unknown keys. So a made-up key such as `encryption = true` under `[storage]` stops the command with an error. It is not silently ignored.

## Encryption in transit

| Setting in `takewhale-server.toml` | What it does | Default |
|-------------------------------------|--------------|---------|
| `enable_tls` | Turns on the TLS listener | Off |
| `tls_port` | Port for TLS | 3443 |
| `tls_cert_path`, `tls_key_path` | Your certificate and key | none |
| `tls_self_signed` | Makes a self-signed certificate | Off |
| `tls_min_version` | `"1.3"`, or `"1.2"` for older clients | TLS 1.3 |

Any other `tls_min_version` value fails to load. Client certificates (mTLS) are not supported.

## How the server protects itself

### Request size limits

| Request | Largest body |
|---------|--------------|
| Most requests | 2 GiB |
| `/auth/*`, ref updates, locks | 1 MiB |
| Upload of one chunk or chunk delta | 64 MiB plus 64 KiB and a 5-byte header |
| Upload of one manifest | 256 MiB |
| Upload of one pack through the server | The upload memory budget, or about 1.1 GiB (the largest pack a client can build), whichever is larger |

### Busy limits

Some work costs a lot of memory or CPU. The server limits how much runs at once. Since 0.9.0-rc.1, it says "busy" instead of taking on too much.

| Setting | What it limits | Default |
|---------|----------------|---------|
| `TAKEWHALE_MAX_PACK_JOBS` | Pack downloads and uploads that walk history, at the same time | Number of CPUs, at least 4 |
| `TAKEWHALE_UPLOAD_MEMORY_MB` | Memory for upload bodies in flight. Whole-file browse downloads have a second budget of the same size. | 2048, or a quarter of the machine's memory if less |

When a request cannot get its share after a short wait, the server answers `503` with `Retry-After: 1`. The client waits and tries again, within `TAKEWHALE_RETRY_BUDGET_SECS`. A streamed download keeps its share until it has been sent.

When a client reads nothing for 60 seconds, the server ends the download with an error and frees what it held. Time the server spends fetching the data does not count. This covers the streamed downloads (packs, batches and files) and chunks that are stored on their own. A chunk served from a pack, a chunk delta and a manifest are sent as one fixed body, with no idle limit.

A browse download (`/files/`) of a file that is not stored in chunks reads the whole file into memory. The server reads at most 8 such files at once and counts each against the browse budget until it is sent. A file larger than the budget takes all of it.

### Rate limits

`enable_rate_limiting`, `rate_limit_rps` and `rate_limit_burst` in `takewhale-server.toml` limit requests per IP address.

## Good habits

1. Turn on `enable_auth` for any server other people can reach.
2. Use a storage key limited to one bucket. Keep `config.toml` readable by you only.
3. Turn on versioning in your cloud bucket.
4. Run `takewhale fsck` from time to time.
5. On a server with many teams, use grants per repository.

## Read next

- [Authentication](../reference/authentication.md)
- [takewhale lock](../cli/lock.md)
- [takewhale key](../cli/key.md)
- [Configuration Reference](../reference/config.md)
