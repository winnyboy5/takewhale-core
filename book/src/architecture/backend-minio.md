# MinIO Backend

MinIO is an S3-compatible storage server that you run on your own machines. Takewhale talks to it with `backend = "s3"` and an `endpoint` address.

Pick it when your data must stay on your own hardware, but one disk is not enough.

## Minimal config

```toml
[storage]
backend = "s3"
bucket = "media"
region = "us-east-1"
endpoint = "http://localhost:9000"
access_key_id = "..."
secret_access_key = "..."
```

Create the `media` bucket in MinIO first. Takewhale never creates a bucket.

## Settings

| Setting | What it does | Default |
|---------|--------------|---------|
| `endpoint` | The MinIO address. It must start with `http://` or `https://` | required for MinIO |
| `bucket` | The bucket name. The bucket must exist already | required |
| `region` | Required by the config check. For any `endpoint`, Takewhale signs requests as `us-east-1` | required |
| `prefix` | A folder inside the bucket | `""` |
| `access_key_id` | The MinIO access key | needed, unless the server has it in the environment |
| `secret_access_key` | The MinIO secret key | needed, unless the server has it in the environment |

Bucket name rules for an `endpoint`:

- 3 to 63 characters.
- Lowercase letters, digits and hyphens only. No dots.
- It must not start or end with a hyphen.

Keys work the same as for [Amazon S3](./backend-s3.md#where-the-keys-come-from). The server reads `TAKEWHALE_S3_ACCESS_KEY_ID` and `TAKEWHALE_S3_SECRET_ACCESS_KEY` first.

> **Tip:** Use `https://` for any MinIO that is not on your own machine. Signed links carry your data over that address.

## How data moves

Takewhale uses path-style addresses for an `endpoint`, such as `http://localhost:9000/media/...`. The server signs links, and your computer sends data straight to MinIO. Large packs upload in parts.

Your computer must be able to reach the `endpoint` address too, not only the server. If it cannot, direct transfers fail and the data goes through the server.

## Check that it works

```bash
printf 'access-key-id=KEY\nsecret-access-key=SECRET\n' | \
  takewhale-server storage-test --storage s3 --storage-bucket media \
    --storage-endpoint http://localhost:9000 --storage-secret-stdin
```

You see `{"ok":true}` when the bucket works.

## Tune it

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_MINIO_MPU_CONCURRENCY` | How many uploads in parts may start at once. `0` turns the limit off | `16` |
| `TAKEWHALE_MINIO_OP_CONCURRENCY` | How many storage calls may run at once. `0` turns the limit off | `64` |

## Common errors

| What you see | What to do |
|--------------|------------|
| `Invalid endpoint: must start with http:// or https://` | Add `http://` or `https://` to `endpoint` |
| `bucket '<name>' does not exist` | Create the bucket in MinIO first |
| `bucket name must contain only lowercase letters, numbers, and hyphens` | Rename the bucket. Dots are not allowed here |
| `The storage server refused access to bucket '<name>' ...` | Check the keys and the bucket policy |
