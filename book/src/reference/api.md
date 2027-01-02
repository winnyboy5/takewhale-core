# Server API

This page lists every HTTP route that `takewhale-server` answers.
You need it if you write your own client, a script, or a monitor for the server.

The `takewhale` command line and the desktop app already use these routes for you.

## How a request is checked

The server checks each request in a fixed order.
The diagram shows the checks on an upload route, such as `PUT /{repo}/chunks/{chunk_id}`.

```mermaid
flowchart LR
    A[Request] --> B{"Signed in?"}
    B -->|no| E1["401"]
    B -->|yes| C{"Server busy?"}
    C -->|yes| E2["503 + Retry-After"]
    C -->|no| D{"Body too big?"}
    D -->|yes| E3["413"]
    D -->|no| F{"Allowed?"}
    F -->|no| E4["403"]
    F -->|yes| G["Run the route"]
```

- The sign-in check runs only when the server has `enable_auth = true`.
- The busy check runs only on the routes marked **Busy check** below.
- A request whose `Content-Length` is over 2 GiB gets `413` before any other check.
- `/health` and `/healthz` skip every check.

## Send your credential

When sign-in is on, send one of these headers.

| Header | What it holds |
|--------|---------------|
| `Authorization: Bearer <token>` | An access token from `POST /auth/login` |
| `X-API-Key: <key>` | An API key from `POST /auth/keys` |

The server tries the bearer token first, then the API key.
It looks up your account on every request.
So a removed, disabled or demoted account loses access on its next request.

See [Authentication](./authentication.md) for roles and per-repository grants.

## Send the protocol version

Every route under `/{repo}/` except `tree` and `files` needs this header:

| Header | What it holds |
|--------|---------------|
| `x-takewhale-protocol: 1` | The protocol version the client speaks |

Without it, or with another number, the server answers `426 Upgrade Required`:

```json
{"code":"protocol_mismatch","message":"This server speaks Takewhale protocol 1 and the client sent none. Upgrade the client.","server_protocol":1,"client_protocol":null,"upgrade":"client"}
```

- A missing header counts as too old. So 0.9.x clients cannot use a v1 server, and v1 clients refuse a 0.9.x server.
- The check runs after the sign-in check. A request without a valid credential gets `401` first.
- Every answer of these routes carries `x-takewhale-protocol` with the server's number, a `404` too.
- `GET /{repo}/info/refs` also returns `protocol_version` and `server_version`.
- The number changes only for a change that breaks old clients. Additions are announced as capabilities.
- Sign-in, administration, health, `tree` and `files` routes do not need the header.

## Status codes you may see

| Code | When |
|------|------|
| `400` | The request is not valid, for example a bad id or path. |
| `401` | Sign-in is on and the request has no valid credential. |
| `403` | You are signed in but lack the permission for this route. |
| `404` | The repository, object or route does not exist. |
| `409` | A conflict, for example a file that someone else has locked. |
| `413` | The request body is over the limit for that route. See below. |
| `424` | A chunk delta arrived before its base chunk. Retry after the base is stored. |
| `426` | The client and server speak different protocol versions. See above. |
| `429` | Rate limiting is on and you sent too many requests. Wait for `Retry-After`. |
| `503` | The server is busy. Wait for `Retry-After` seconds, then retry. |

### Size limits (413)

Each route has a body size limit.
A request over the limit gets `413 Payload Too Large`.

| Routes | Limit |
|--------|-------|
| `refs/update`, `locks`, every `/auth/*` and `/admin/*` route | 1 MiB |
| `chunks/{chunk_id}` and `chunk-deltas/{chunk_id}` uploads | 64 MiB plus 64 KiB and 5 bytes (one pack entry) |
| `manifests/{oid}` uploads | 256 MiB |
| `packs/{pack_id}` uploads | The upload memory budget, or about 1.1 GiB (the largest pack a client can build), whichever is larger |
| Every other route | 2 GiB |

`POST /{repo}/packs/complete` also returns `413` when a pack entry is longer than one chunk can be.
The message names the entry and the limit.

### Busy answers (503)

Three limits protect the server from too much work at once.

| Limit | Routes | Set with | Default |
|-------|--------|----------|---------|
| Pack jobs | `GET` and `POST /{repo}/objects/pack` | `TAKEWHALE_MAX_PACK_JOBS` | CPU count, at least 4 |
| Upload memory | `PUT` of a chunk, chunk delta, manifest or proxied pack | `TAKEWHALE_UPLOAD_MEMORY_MB` | 2048 MiB, or a quarter of memory if that is less |
| Browse memory | `GET /{repo}/files/{path}` for a file not stored in chunks | `TAKEWHALE_UPLOAD_MEMORY_MB` (a budget of its own, of the same size) | as above |

A streamed download (packs, batches, files and chunks stored on their own) is
ended with an error when the client reads nothing for 60 seconds.
Time the server spends fetching the data does not count.
A chunk served from a pack, a chunk delta and a manifest have no idle limit.

The upload limit counts each body by its `Content-Length` header.
A request that cannot get its share within about one second gets `503` with `Retry-After: 1`.
The `takewhale` client waits and retries by itself.

## Health

| Method | Path | Sign-in | What it does |
|--------|------|---------|--------------|
| GET | `/health` | No | Returns `{"status":"ok","version":"…","service":"takewhale-server"}` |
| GET | `/healthz` | No | Same as `/health` |

## Versions and branches (refs)

| Method | Path | Permission | What it does |
|--------|------|------------|--------------|
| GET | `/{repo}/info/refs` | `repo:read` | Lists branches, tags and HEAD, plus `capabilities`, `protocol_version` and `server_version` |
| POST | `/{repo}/refs/update` | `repo:write` | Creates, moves or deletes refs |

### Capabilities

`GET /{repo}/info/refs` returns a `capabilities` list.
A client reads it to learn what the server supports.

| Capability | Meaning |
|------------|---------|
| `pack-v1` | The pack transfer format |
| `api-v1` | The frozen shape of every request and response body |
| `partial-v1` | `POST /objects/want` accepts a `filter` (see below) |
| `cdc-seed=<n>` | The repository's chunk seed. Sent only when it is not 0. |

`api-v1` may gain new fields, always optional.
Removing, renaming or retyping a field needs a new token, `api-v2`.
New routes do not change the token.

## Object transfer

| Method | Path | Permission | Busy check | What it does |
|--------|------|------------|------------|--------------|
| POST | `/{repo}/objects/want` | `repo:read` | No | Sends want and have lists |
| GET | `/{repo}/objects/pack` | `repo:read` | Yes | Downloads the pack. Needs the `X-Request-ID` header from the want step. |
| POST | `/{repo}/objects/pack` | `repo:write` | Yes | Uploads a pack as a stream |
| POST | `/{repo}/objects/verify-integrity` | `repo:read` | No | Re-hashes stored objects on the server |

### Leave large files out (partial-v1)

Add `"filter": "large"` to the want body to leave large files out of the pack:

```json
{"want": ["<oid>"], "have": [], "filter": "large"}
```

- Commits, folders, tags and small files always come.
- A large file comes only when its id is in `want`.
- Any other `filter` value gets `400`.

`takewhale clone --partial` uses this.

## Chunks

Large files travel as chunks.
A chunk is a piece of a file, named by its hash.

| Method | Path | Permission | Busy check | What it does |
|--------|------|------------|------------|--------------|
| POST | `/{repo}/chunks/check` | `repo:write` | No | Says which chunks the server already has |
| POST | `/{repo}/chunks/upload-urls` | `repo:write` | No | Gives signed URLs to upload straight to storage |
| POST | `/{repo}/chunks/download-urls` | `repo:read` | No | Gives signed URLs to download straight from storage |
| POST | `/{repo}/chunks/complete` | `repo:write` | No | Confirms that signed-URL uploads finished |
| GET | `/{repo}/chunks/{chunk_id}` | `repo:read` | No | Downloads one chunk |
| PUT | `/{repo}/chunks/{chunk_id}` | `repo:write` | Yes | Uploads one chunk |
| POST | `/{repo}/chunks/mpu/start` | `repo:write` | No | Starts a multipart upload of one chunk |
| POST | `/{repo}/chunks/mpu/complete` | `repo:write` | No | Finishes a multipart upload |
| POST | `/{repo}/chunks/mpu/abort` | `repo:write` | No | Cancels a multipart upload |
| POST | `/{repo}/chunks/locate` | `repo:read` | No | Says which pack holds each chunk |
| POST | `/{repo}/chunks/verify-integrity` | `repo:read` | No | Re-hashes stored chunks on the server |

## Chunk deltas

A chunk delta stores only the difference from a similar chunk.

| Method | Path | Permission | Busy check | What it does |
|--------|------|------------|------------|--------------|
| POST | `/{repo}/chunk-deltas/check` | `repo:read` | No | Says which deltas exist |
| GET | `/{repo}/chunk-deltas/{chunk_id}` | `repo:read` | No | Downloads one delta |
| PUT | `/{repo}/chunk-deltas/{chunk_id}` | `repo:write` | Yes | Uploads one delta. `424` if the base chunk is not stored yet. `422` if the server refuses the delta. |

## Manifests

A manifest lists the chunks of one large file, in order.

| Method | Path | Permission | Busy check | What it does |
|--------|------|------------|------------|--------------|
| GET | `/{repo}/manifests/{oid}` | `repo:read` | No | Downloads a manifest |
| PUT | `/{repo}/manifests/{oid}` | `repo:write` | Yes | Uploads a manifest |

## Packs

A pack bundles many chunks into one stored file.

| Method | Path | Permission | Busy check | What it does |
|--------|------|------------|------------|--------------|
| POST | `/{repo}/packs/upload-urls` | `repo:write` | No | Gives signed URLs to upload packs |
| PUT | `/{repo}/packs/{pack_id}` | `repo:write` | Yes | Uploads a pack through the server, for storage without signed URLs. The body must be the pack with that id, else `400` |
| POST | `/{repo}/packs/complete` | `repo:write` | No | Registers an uploaded pack |
| POST | `/{repo}/packs/mpu/start` | `repo:write` | No | Starts a multipart pack upload |
| POST | `/{repo}/packs/mpu/complete` | `repo:write` | No | Finishes a multipart pack upload |
| POST | `/{repo}/packs/mpu/abort` | `repo:write` | No | Cancels a multipart pack upload |
| POST | `/{repo}/packs/presign-download-urls` | `repo:read` | No | Gives signed URLs to read parts of packs |
| POST | `/{repo}/packs/batch-get` | `repo:read` | No | Reads many chunks from one pack in one request |
| POST | `/{repo}/packs/rebuild-index` | `repo:write` | No | Rebuilds a pack's index |

## Encryption key store

These routes return `404` when `[encryption]` is off on the server.

| Method | Path | Permission | What it does |
|--------|------|------------|--------------|
| PUT | `/{repo}/encryption-key` | `repo:write` | Stores the repository's wrapped key |
| GET | `/{repo}/encryption-key` | `repo:read` | Returns the wrapped key |

## File locks

| Method | Path | Permission | What it does |
|--------|------|------------|--------------|
| GET | `/{repo}/locks` | `repo:read` | Lists active locks |
| POST | `/{repo}/locks` | `repo:write` | Locks a path. `201` when created, `409` if it is already locked. |
| DELETE | `/{repo}/locks/{lock_id}` | `repo:write` | Releases a lock. Releasing someone else's lock needs `repo:admin`. |

## Read files on the server

| Method | Path | Permission | What it does |
|--------|------|------------|--------------|
| GET | `/{repo}/files/{path}?ref=HEAD` | `repo:read` | Streams one file from a saved version |
| GET | `/{repo}/tree/{path}?ref=HEAD` | `repo:read` | Lists a folder as JSON |
| GET | `/{repo}/tree?ref=HEAD` | `repo:read` | Lists the top folder as JSON |

## Accounts

These routes exist only when `enable_auth = true`.

| Method | Path | Sign-in | What it does |
|--------|------|---------|--------------|
| POST | `/auth/register` | No | Creates a `Read` account. `403` unless `allow_open_registration = true`. |
| POST | `/auth/login` | No | Returns an access token and a refresh token |
| POST | `/auth/refresh` | No | Swaps `{refresh_token}` for a new access token |
| POST | `/auth/logout` | No | Revokes the bearer token in the header, if any. Always returns `204`. |
| GET | `/auth/me` | Yes | Your account details |
| GET | `/auth/whoami` | Yes | Your identity, role and repository grants |
| POST | `/auth/password` | Yes | Changes your own password |
| POST | `/auth/keys` | Yes | Makes an API key for you. An admin may name another `user_id`. |
| GET | `/auth/keys/mine` | Yes | Lists your own API keys |
| DELETE | `/auth/keys/{id}` | Yes | Revokes your own key. An admin may revoke any key. |

## Administration

These routes need the `Admin` role (`user:manage`).

| Method | Path | What it does |
|--------|------|--------------|
| GET | `/auth/users` | Lists users, including who is disabled |
| POST | `/auth/users` | Creates a user with a chosen role |
| DELETE | `/auth/users/{id}` | Deletes a user and their grants |
| PATCH | `/auth/users/{id}/role` | Changes a user's role |
| PATCH | `/auth/users/{id}/disabled` | Suspends or restores a user |
| PATCH | `/auth/users/{id}/password` | Resets a user's password |
| GET | `/auth/users/{id}/grants` | Lists one user's repository grants |
| POST | `/auth/users/{id}/grants` | Adds or changes a repository grant |
| DELETE | `/auth/users/{id}/grants` | Removes a repository grant |
| GET | `/auth/keys` | Lists all API keys (no secrets) |
| GET | `/admin/repos` | Lists repositories with size, object count and last change |
| POST | `/admin/repos` | Creates an empty repository `{"name"}`. `409` if it exists. |
| DELETE | `/admin/repos/{name}?confirm=<name>` | Deletes a repository. See the rules below. |
| GET | `/admin/repos/{name}/grants` | Lists who has a grant on one repository |

Rules for deleting a repository:

- `confirm` must equal the name, or you get `400`.
- A repository with refs or locks needs `&force=true`, or you get `409`.
- A repository with a transfer in progress always gets `409`.

Rules for a new repository name:

- It must be one folder name that works on every system.
- A trailing dot or space, or a Windows device name such as `CON`, gets `400`.
- The server picks the storage. A client cannot choose it.
