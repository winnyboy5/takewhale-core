# BLAKE3 Hashing

Takewhale names every piece of data with a BLAKE3 hash. Read this page if you want to know why BLAKE3 was chosen and how it keeps big files fast to save.

## What gets a BLAKE3 name

Everything that Takewhale stores by content:

- blobs (small files)
- trees (folders)
- commits (saved versions)
- tags
- chunks of big files

The hash is taken over the uncompressed bytes.

## What a name looks like

- A BLAKE3 hash is 32 bytes.
- Takewhale shows it as 64 lowercase hex characters, for example `e578269adc4c94bc8e782187ee5c42d38432f39bd7bf0385d1cc22b334af7fb9`.
- On disk, the first four characters pick the folders: `objects/e5/78/e578269a...`.

## Why BLAKE3

Big media files make hashing a real cost when you save. BLAKE3 was picked for speed without giving up safety.

| Property | SHA-256 | BLAKE3 |
|----------|---------|--------|
| Hash size | 32 bytes | 32 bytes |
| Shown as | 64 hex characters | 64 hex characters |
| Uses many CPU cores on one input | No | Yes |
| Collision security | 128-bit | 128-bit |

BLAKE3 builds its hash as a tree. It can hash parts of a big input on different cores at the same time, then join the results.

## Hashing big inputs on many cores

This diagram shows how one large input is hashed in parallel.

```mermaid
flowchart LR
    IN["Large input"] --> P1["Part 1"]
    IN --> P2["Part 2"]
    IN --> P3["Part N"]
    P1 --> J["Join the part results"]
    P2 --> J
    P3 --> J
    J --> OID["32-byte name"]
```

- An input of 256 KiB or more uses the parallel path.
- A smaller input uses the normal path, because the parallel path is slower there.
- Both paths give exactly the same hash.

For files of 5 MiB or more, `takewhale add` hashes the whole file through a memory map on many cores. Set `TAKEWHALE_HASH_PARALLEL=0` to hash one core at a time.

## One place for hashing

All object hashing goes through one wrapper, `crates/takewhale-versioning/src/hash.rs`. This keeps the meaning of a name the same in the object database, chunking, deltas and packs.

SHA-256 is still in the code, but only in `takewhale-security` for API keys. It is never used to name objects.

## Upgrading from early betas

Takewhale switched from SHA-256 to BLAKE3 during the beta phase. Repositories from before the switch cannot be read and must be made again.

Before 1.0 there is no promise of backward compatibility. A format change is allowed when correctness needs it. Readers must stop with a clear error instead of misreading data.

## Read next

- [Content-Addressable Storage](./cas.md)
- [Object Database (ODB)](./odb.md)
- [Security](./security.md)
