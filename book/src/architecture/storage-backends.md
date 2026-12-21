# Storage Backends

A storage backend is the place where Takewhale keeps the pieces of your files. It can be a folder on a disk or a bucket in a cloud service.

Read this page when you set up a server, or when you want your versions stored in the cloud.

## The backends you can use

You pick a backend with the `backend` key under `[storage]` in `.takewhale/config.toml`. There are four values.

| `backend` value | Where your data goes | Page |
|-----------------|----------------------|------|
| `filesystem` | A folder on a disk. This is the default | [Local folder](./backend-local.md) |
| `s3` | Amazon S3, or any S3-compatible service | [Amazon S3](./backend-s3.md) |
| `azure` | Azure Blob Storage | [Azure Blob Storage](./backend-azure.md) |
| `gcs` | Google Cloud Storage | [Google Cloud Storage](./backend-gcs.md) |

S3-compatible services use `backend = "s3"` with an `endpoint` key. These have their own pages:

- [MinIO](./backend-minio.md), which you run yourself (tested)
- [Backblaze B2](./backend-b2.md) (untested)
- [DigitalOcean Spaces](./backend-do.md) (untested)

B2 and Spaces use the same code as MinIO, but no test has run against the real services yet.

The config schema also has a `multi` value. It is not supported. A repository set to `multi` fails the config check.

## Pick a backend

Answer the questions in this chart from the top. Each path ends at one backend.

```mermaid
flowchart TD
    A{"Do you need a server?"} -->|"No, just me"| L["Local folder"]
    A -->|Yes| B{"Where should data live?"}
    B -->|"Your own machines"| C{"One disk is enough?"}
    C -->|Yes| L
    C -->|No| M["MinIO"]
    B -->|"A cloud service"| D{"Which cloud?"}
    D -->|AWS| S["Amazon S3"]
    D -->|Azure| Z["Azure Blob"]
    D -->|Google| G["Google Cloud Storage"]
    D -->|Other| O["B2 or Spaces (untested)"]
```

- Pick the cloud your team already uses. Keys and billing then stay in one place.
- Use the local folder while you try Takewhale out.

## How Takewhale talks to a backend

Your computer does not get the bucket keys. It talks to `takewhale-server`, and the server holds the keys.

This chart shows who talks to whom when you push and pull.

```mermaid
flowchart LR
    C["takewhale on your computer"] -->|"push, pull, clone"| S["takewhale-server"]
    S -->|"reads repository config"| B["Storage backend"]
    S -->|"hands out signed links"| C
    C -->|"direct upload and download"| B
```

1. You run `takewhale push`. Your computer asks the server where to send the data.
2. The server answers with signed links. A signed link is a web address that works for a short time, for one object only.
3. Your computer sends the data straight to the bucket with those links.
4. Your computer tells the server it is done. The server then moves the branch to your new version.

Pull and clone work the same way in reverse. Your computer downloads straight from the bucket.

The remote address is always the server's `http://` or `https://` address. You never give a bucket address such as `s3://` to `takewhale clone` or `takewhale remote add`.

## Data travels in packs

For cloud backends, Takewhale does not store each chunk as its own object. It bundles chunks into packs of up to 64 MiB or 1024 chunks. This keeps the number of objects in the bucket small.

Large packs upload in parts. A failed part is sent again on its own, not the whole pack. All four cloud backend types support this.

See [Cloud Packs](./cloud-packs.md) for the full design.

## When a direct link fails

Sometimes the server cannot sign a link, or a direct transfer fails. Takewhale then sends that data through the server instead. The push or pull keeps going.

This chart shows how Takewhale picks the path for each object.

```mermaid
flowchart TD
    A["Ask server for a signed link"] --> B{"Link given?"}
    B -->|Yes| D["Transfer straight to bucket"]
    B -->|No| P["Send through the server"]
    D --> E{"Worked?"}
    E -->|Yes| F["Done"]
    E -->|No| P
    P --> F
```

- A missing link is not an error. Only that one object goes through the server. The others still go direct.
- A download that gets "not found" waits a moment, then tries through the server. A new object can take a moment to appear in some clouds. The wait is `TAKEWHALE_404_FALLBACK_DELAY_MS`, in milliseconds. The default is 500.
- To send every download through the server, set `TAKEWHALE_DOWNLOAD_DIRECT_DISABLE=1`.

## Where the setting lives

Each repository has its own `[storage]` table in `.takewhale/config.toml`.

- On a server, each served repository uses its own `[storage]` table.
- New repositories made through the admin API use `default_storage` from `takewhale-server.toml`.
- `takewhale-server init --storage s3` (or `gcs`, `azure`) writes `default_storage` for you.

See [Storage Backend Configuration](../guides/storage-config.md) for every key and flag.

## Check that a bucket works

Run `takewhale-server storage-test` before you use a bucket. It writes, reads and deletes one small test object.

```bash
printf 'access-key-id=KEY\nsecret-access-key=SECRET\n' | \
  takewhale-server storage-test --storage s3 --storage-bucket media \
    --storage-region us-east-1 --storage-secret-stdin
```

It prints `{"ok":true}` when the bucket works. Otherwise it prints `{"ok":false,"error":"..."}` and exits with code 1.

## Rules all cloud backends share

- Takewhale never creates a bucket or a container. Create it first. A missing one gives the error `bucket '<name>' does not exist`.
- `prefix` is a folder inside the bucket. It is empty by default.
- Each repository gets its own folder inside the prefix, so repositories in one bucket do not mix.
- Deleting a repository on the server does not delete its cloud data. Remove the objects yourself.

## Move a repository to another backend

Takewhale does not copy data from one bucket to another. Do this instead:

1. Set up a server repository that uses the new backend.
2. Push your repository to it.
3. Have your team clone from the new address.
