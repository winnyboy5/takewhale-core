# Cloud Packs

A cloud pack bundles many chunks into one large file before it goes to a cloud bucket. Read this page to see why packs make push and clone much faster, and how a push and a pull move them.

## Why packs exist

One big media file can become thousands of chunks. If each chunk were its own cloud object, every clone would make thousands of requests. Cloud stores are slow and costly per request, not per byte.

A pack holds many chunks plus an index of where each one sits. So a clone fetches a few large objects instead of thousands of small ones.

## Pack limits

| Limit | Default | Setting |
|-------|---------|---------|
| Bytes per pack | 64 MiB | `TAKEWHALE_PACK_BYTES` |
| Chunks per pack | 1024 | `TAKEWHALE_PACK_CHUNKS` |

A pack is closed when it reaches either limit. Values out of range are clamped to a safe range. `gc --repack` uses the same limits.

## How a push moves packs

Your computer builds the packs. The server never builds them. This diagram shows one push to a cloud server.

```mermaid
sequenceDiagram
    participant C as Your computer
    participant S as takewhale-server
    participant B as Cloud bucket
    C->>S: Which chunks are new?
    S-->>C: List of missing chunks
    C->>S: Ask for upload links
    S-->>C: Signed upload links
    C->>B: Upload packs directly
    C->>S: Packs complete
    C->>S: Send commits and trees
    C->>S: Move the branch
```

1. Your computer asks which chunks the server lacks (`POST /chunks/check`).
2. It packs the missing chunks.
3. It asks for signed upload links (`POST /packs/upload-urls`). A signed link is a short-lived web address that allows one upload.
4. It uploads each pack straight to the bucket. Large packs go up in parts.
5. It tells the server the packs are done (`POST /packs/complete`). The server records where each chunk sits.
6. It sends commits, trees and small files (`POST /objects/pack`).
7. It moves the branch on the server (`POST /refs/update`).

If a link cannot be made, or the direct upload fails, that pack goes through the server instead (`PUT /packs/<id>`).

## How a pull or clone moves packs

This diagram shows one pull or clone from a cloud server.

```mermaid
sequenceDiagram
    participant C as Your computer
    participant S as takewhale-server
    participant B as Cloud bucket
    C->>S: Get branches
    C->>S: Get commits and trees
    C->>S: Where are these chunks?
    S-->>C: Pack, offset and length
    C->>S: Ask for download links
    S-->>C: Signed download links
    C->>B: Read only the needed slices
    C->>C: Check hashes and save
```

1. Your computer reads the server's branches (`GET /info/refs`).
2. It gets the commits, trees and small files it lacks (`POST /objects/want`, then `GET /objects/pack`).
3. It asks where each needed chunk sits (`POST /chunks/locate`). The answer is a pack, an offset and a length.
4. It asks for signed download links (`POST /packs/presign-download-urls`).
5. It reads only the needed byte ranges straight from the bucket.
6. It checks each chunk's hash, then saves it.

If a direct read fails, the chunk is fetched through the server instead.

## The parts in the code

| Part | Where | What it does |
|------|-------|--------------|
| `PackBuilder` | `takewhale-protocol/src/pack_builder.rs` | Fills packs up to the limits and uploads them |
| `StreamingPackWriter`, `StreamingPackReader` | `takewhale-versioning/src/streaming_pack.rs` | Write and read packs without holding a whole pack in memory |
| `StreamingPackIndex` | `takewhale-versioning/src/streaming_index.rs` | Builds and reads a pack's index |
| Pack handlers | `takewhale-server/src/handlers/` | Record and answer where each chunk sits |

## Busy servers

A server under heavy load may answer `503` with `Retry-After`. Your computer waits and tries again, within `TAKEWHALE_RETRY_BUDGET_SECS`. See [Security](./security.md#busy-limits) for the server's limits.

## Measured results

The release notes for 0.2.8-beta.1 in `CHANGELOG.md` record a test run on 2026-06-02. It passed 614 of 614 tests across MinIO, AWS S3, Azure Blob and GCS. Cloud storage savings were 26.3% to 26.5%.

## Read next

- [Storage Backends](./storage-backends.md)
- [Content-Addressable Storage](./cas.md)
- [Object Database (ODB)](./odb.md)
