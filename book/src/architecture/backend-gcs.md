# Google Cloud Storage Backend

The GCS backend keeps your data in a Google Cloud Storage bucket.

Pick it when your team already uses Google Cloud.

## Minimal config

```toml
[storage]
backend = "gcs"
bucket = "my-media-bucket"
project_id = "my-gcp-project"
credentials_path = "/etc/takewhale/gcs-key.json"
```

Create the bucket in Google Cloud first. Takewhale never creates a bucket.

## Settings

| Setting | What it does | Default |
|---------|--------------|---------|
| `bucket` | The bucket name. The bucket must exist already | required |
| `project_id` | Your Google Cloud project ID | required |
| `credentials_path` | Path to a service-account key file in JSON | not set: uses Application Default Credentials |
| `prefix` | A folder inside the bucket | `""` |

On the server, a relative `credentials_path` starts at the repository folder. A path that starts with `~` starts at your home folder.

## Where the keys come from

Takewhale looks in this order:

1. The file named in `credentials_path`.
2. Application Default Credentials. These are Google's standard sign-in for programs. They come from `GOOGLE_APPLICATION_CREDENTIALS`, a `gcloud auth application-default login` session, or the machine's own Google Cloud account.

The keys must be able to sign links. A service-account key file can always sign. Other credentials need the `iam.serviceAccounts.signBlob` permission.

If the keys cannot sign, Takewhale stops with an error. It does not quietly send all data through the server. To choose that slower path on purpose, set `TAKEWHALE_GCS_DISABLE_PRESIGN=1`.

## How data moves

The server signs links, and your computer sends data straight to the bucket. Large packs upload in parts. If one link fails, that object goes through the server.

## Check that it works

Test the bucket and key file from the server machine:

```bash
printf 'credentials-path=/etc/takewhale/gcs-key.json\n' | \
  takewhale-server storage-test --storage gcs --storage-bucket my-media-bucket \
    --storage-project my-gcp-project --storage-secret-stdin
```

Leave out the `printf` line and `--storage-secret-stdin` to test Application Default Credentials instead.

You see `{"ok":true}` when the bucket works.

## Tune it

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_GCS_DISABLE_PRESIGN` | Set to any value to send all data through the server | not set |
| `TAKEWHALE_GCS_DISABLE_MPU` | Set to any value to send each pack in one piece. Uses much more memory | not set |
| `TAKEWHALE_GCS_UPLOAD_CONCURRENCY` | How many uploads run at once when data goes through the server | `4` |
| `TAKEWHALE_GCS_IO_TIMEOUT_SECS` | Seconds before one storage call gives up | `120` |

## Common errors

| What you see | What to do |
|--------------|------------|
| `GCS signer unavailable (...): these credentials cannot sign V4 URLs ...` | Use a service-account key file, or grant `iam.serviceAccounts.signBlob` |
| `bucket '<name>' does not exist` | Create the bucket first |
| `GCS credentials build failed: ...` | Check that `credentials_path` points to a valid key file |
| `storage.project_id` is missing | Add `project_id` |
