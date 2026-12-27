# DigitalOcean Spaces Backend

> **Untested:** Takewhale has not been tested against a real DigitalOcean Spaces account yet. It uses the same S3-compatible code as MinIO, which is tested, so it should work. Check it with a test repository before you rely on it.

DigitalOcean Spaces is a cloud storage service with an S3-compatible API. Takewhale talks to it with `backend = "s3"` and the Spaces `endpoint` address.

Pick it when your team already runs its servers on DigitalOcean.

## Minimal config

```toml
[storage]
backend = "s3"
bucket = "my-media-space"
region = "nyc3"
endpoint = "https://nyc3.digitaloceanspaces.com"
access_key_id = "<Spaces access key>"
secret_access_key = "<Spaces secret key>"
```

The endpoint has the form `https://<region>.digitaloceanspaces.com`. Use the region where you made the Space, such as `nyc3` or `sfo3`.

## Settings

| Setting | What it does | Default |
|---------|--------------|---------|
| `endpoint` | The Spaces address for your region | required for Spaces |
| `bucket` | The Space name. The Space must exist already | required |
| `region` | The region requests are signed for. Use the region your provider shows for the bucket | required |
| `prefix` | A folder inside the Space | `""` |
| `access_key_id` | The Spaces access key | needed, unless the server has it in the environment |
| `secret_access_key` | The Spaces secret key | needed, unless the server has it in the environment |

The Space name must use lowercase letters, digits and hyphens only. It must not start or end with a hyphen.

Keys work the same as for [Amazon S3](./backend-s3.md#where-the-keys-come-from). The server reads `TAKEWHALE_S3_ACCESS_KEY_ID` and `TAKEWHALE_S3_SECRET_ACCESS_KEY` first.

## How data moves

Spaces uses the same S3-compatible path as [MinIO](./backend-minio.md). The server signs links, and your computer sends data straight to Spaces. Large packs upload in parts. If a link cannot be used, the data goes through the server.

## Check that it works

Takewhale's cloud test runs cover MinIO, AWS, Azure and Google Cloud. Run this test before you rely on Spaces:

```bash
printf 'access-key-id=KEY\nsecret-access-key=SECRET\n' | \
  takewhale-server storage-test --storage s3 --storage-bucket my-media-space \
    --storage-endpoint https://nyc3.digitaloceanspaces.com --storage-secret-stdin
```

You see `{"ok":true}` when the Space works.

## Common errors

| What you see | What to do |
|--------------|------------|
| `bucket '<name>' does not exist` | Create the Space first |
| `The storage server refused access to bucket '<name>' ...` | Check the access key and secret key |
| `Invalid endpoint: must start with http:// or https://` | Write the full `https://` address |
