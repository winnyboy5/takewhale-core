# Amazon S3 Backend

The S3 backend keeps your data in an Amazon S3 bucket. The same `backend = "s3"` value also serves MinIO, and Backblaze B2 and DigitalOcean Spaces (untested), through the `endpoint` key.

Pick it when your team already uses AWS, or when people in many places push and pull large files.

## Minimal config

Put this in the repository's `.takewhale/config.toml`. Leave out `endpoint` for AWS.

```toml
[storage]
backend = "s3"
bucket = "my-media-bucket"
region = "eu-west-1"
access_key_id = "AKIA..."
secret_access_key = "..."
```

On a server, you can leave out the two keys and set them in the environment instead. See [Where the keys come from](#where-the-keys-come-from).

## Settings

| Setting | What it does | Default |
|---------|--------------|---------|
| `bucket` | The bucket name. The bucket must exist already | required |
| `region` | The bucket's AWS region, such as `eu-west-1` | required |
| `endpoint` | The address of an S3-compatible service. Leave it out for AWS | not set |
| `prefix` | A folder inside the bucket | `""` |
| `access_key_id` | The access key | needed, unless the server has it in the environment |
| `secret_access_key` | The secret key | needed, unless the server has it in the environment |

Bucket name rules:

- 3 to 63 characters.
- Lowercase letters, digits and hyphens. On AWS a name with dots also works: Takewhale then uses path-style addresses, because the AWS certificate does not cover dotted names. With an `endpoint`, dots are refused.

## Where the keys come from

- **`takewhale-server`** reads `TAKEWHALE_S3_ACCESS_KEY_ID` and `TAKEWHALE_S3_SECRET_ACCESS_KEY` first. If one is not set, it reads that key from the config file.
- **The `takewhale` command** reads the keys from the config file only.
- Standard AWS variables such as `AWS_ACCESS_KEY_ID` are not read. Instance roles are not used either.

The keys need these permissions on the bucket: `s3:GetObject`, `s3:PutObject`, `s3:DeleteObject` and `s3:ListBucket`.

> **Warning:** The config file holds secrets in plain text. Takewhale keeps `config.toml` readable by you only. On a server, prefer the two environment variables.

## How data moves

The server signs links, and your computer sends data straight to the bucket. Large packs upload in parts. If a link cannot be used, the data goes through the server instead. See [Storage Backends](./storage-backends.md#when-a-direct-link-fails).

## Check that it works

Test the bucket and keys from the server machine:

```bash
printf 'access-key-id=KEY\nsecret-access-key=SECRET\n' | \
  takewhale-server storage-test --storage s3 --storage-bucket my-media-bucket \
    --storage-region eu-west-1 --storage-secret-stdin
```

You see `{"ok":true}` when the bucket works.

## Tune it

You rarely need these. They are environment variables on the machine that talks to the bucket.

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_AWS_MAX_ATTEMPTS` | How many times one call is tried | `5` |
| `TAKEWHALE_AWS_CONNECT_TIMEOUT_SECS` | Seconds to wait for a connection | `10` |
| `TAKEWHALE_MPU_PART_SIZE` | Part size in bytes for uploads in parts. Must be 5 MiB to 5 GiB | worked out from the size |

## Common errors

| What you see | What to do |
|--------------|------------|
| `bucket '<name>' does not exist` | Create the bucket first. Takewhale never creates one |
| `The bucket '<name>' is in region <r>; set the region to <r>.` | Set `region` to the region shown |
| `The storage server refused access to bucket '<name>' ...` | Check the keys, and that the bucket belongs to that account |
| `S3 credentials missing: ...` | The server found no keys. Set the environment variables or the config keys |
| `S3 credentials are missing. Set storage.access_key_id ...` | The `takewhale` command found no keys in the config file. Add them |
