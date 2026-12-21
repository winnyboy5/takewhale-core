# Backblaze B2 Backend

> **Untested:** Takewhale has not been tested against a real Backblaze B2 account yet. It uses the same S3-compatible code as MinIO, which is tested, so it should work. Check it with a test repository before you rely on it.

Backblaze B2 is a low-cost cloud storage service with an S3-compatible API. Takewhale talks to it with `backend = "s3"` and the B2 `endpoint` address.

Pick it when storage cost matters more than having the data next to other cloud services.

## Minimal config

```toml
[storage]
backend = "s3"
bucket = "my-media-bucket"
region = "us-west-002"
endpoint = "https://s3.us-west-002.backblazeb2.com"
access_key_id = "<B2 application key ID>"
secret_access_key = "<B2 application key>"
```

Use the endpoint shown on your bucket's page in Backblaze. It has the form `https://s3.<region>.backblazeb2.com`.

## Settings

| Setting | What it does | Default |
|---------|--------------|---------|
| `endpoint` | The B2 S3 address for your bucket's region | required for B2 |
| `bucket` | The bucket name. The bucket must exist already | required |
| `region` | The region requests are signed for. Use the region your provider shows for the bucket | required |
| `prefix` | A folder inside the bucket | `""` |
| `access_key_id` | The B2 application key ID | needed, unless the server has it in the environment |
| `secret_access_key` | The B2 application key | needed, unless the server has it in the environment |

The bucket name must use lowercase letters, digits and hyphens only. It must not start or end with a hyphen.

Keys work the same as for [Amazon S3](./backend-s3.md#where-the-keys-come-from). The server reads `TAKEWHALE_S3_ACCESS_KEY_ID` and `TAKEWHALE_S3_SECRET_ACCESS_KEY` first.

## How data moves

B2 uses the same S3-compatible path as [MinIO](./backend-minio.md). The server signs links, and your computer sends data straight to B2. Large packs upload in parts. If a link cannot be used, the data goes through the server.

## Check that it works

Takewhale's cloud test runs cover MinIO, AWS, Azure and Google Cloud. Run this test before you rely on B2:

```bash
printf 'access-key-id=KEY_ID\nsecret-access-key=APP_KEY\n' | \
  takewhale-server storage-test --storage s3 --storage-bucket my-media-bucket \
    --storage-endpoint https://s3.us-west-002.backblazeb2.com --storage-secret-stdin
```

You see `{"ok":true}` when the bucket works.

## Common errors

| What you see | What to do |
|--------------|------------|
| `bucket '<name>' does not exist` | Create the bucket in Backblaze first |
| `The storage server refused access to bucket '<name>' ...` | Check the key ID and key. Check the key may use this bucket |
| `Invalid endpoint: must start with http:// or https://` | Write the full `https://` address |
