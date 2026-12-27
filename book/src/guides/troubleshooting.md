# Troubleshooting

This page helps you fix common problems with Takewhale.
Start with the picture below, then jump to the section that matches your problem.

## Find your problem

The diagram is a decision tree. Follow the answers to the right section.

```mermaid
flowchart TD
    A[Something failed] --> B{"Which command?"}
    B -- "commit, merge, tag, lock" --> C["Set your name and email"]
    B -- "push, pull, clone" --> D{"Error mentions?"}
    D -- "cannot reach" --> E["Network errors"]
    D -- "access, credentials" --> F["Storage sign-in errors"]
    D -- "slow or timeout" --> G["Slow transfers"]
    B -- "any, odd results" --> H["Check the repository"]
```

## Set your name and email

### "author identity is not configured" (`author_missing`)

`commit`, `merge`, annotated `tag`, `revert`, `rebase`, `cherry-pick`, `lock create`, `lock unlock` and the merge made by `pull` need a name and email.
Takewhale does not guess them. Set both once for your user account:

```bash
takewhale config set --global author.name "Your Name"
takewhale config set --global author.email you@example.com
```

`lock unlock --force` needs no identity.
In the desktop app, a dialog asks once and saves the answer user-wide.

### The wrong name is on my versions

Takewhale uses the first name it finds, in this order:

1. The `--author "Name <email>"` option
2. `TAKEWHALE_AUTHOR_NAME` and `TAKEWHALE_AUTHOR_EMAIL`
3. `[author]` in the repository's `.takewhale/config.toml`
4. `[author]` in your user-wide `~/.takewhaleconfig`

Check which value is set with `takewhale config get author.name`.

## Network errors

### Push or pull cannot reach the server

1. Check the remote address.

   ```bash
   takewhale remote show origin
   ```

2. Check that the server answers.

   ```bash
   takewhale remote ping http://media-server.example.com:3000
   ```

3. Fix the address if it is wrong.

   ```bash
   takewhale remote set-url origin http://media-server.example.com:3000/my-project
   ```

### "The server does not have that"

The server answered, but has no repository with that name.
Check the repository name at the end of the remote address.
An admin can list the hosted repositories with `takewhale remote repos list`.

### Asked to sign in, or "unauthorized"

Log in to the server once:

```bash
takewhale auth login --server http://media-server.example.com:3000
takewhale auth status
```

See [Authentication](../reference/authentication.md).

## Storage sign-in errors

### S3 upload fails with "Access Denied"

The `takewhale` command reads S3 keys from `.takewhale/config.toml` only.
`AWS_ACCESS_KEY_ID` and similar variables are not read.

```toml
[storage]
backend = "s3"
bucket = "my-media-bucket"
region = "us-east-1"
access_key_id = "AKIA..."
secret_access_key = "..."
```

Check these, in order:

1. Both keys are set. Without them, Takewhale stops with "S3 credentials are missing".
2. The keys are allowed to write to the bucket and prefix.
3. `region` matches the bucket's real region. A wrong region looks like a sign-in failure.
4. Key names are spelled right. An unknown key stops the load with an error naming it.

For MinIO and other S3-compatible services, add `endpoint` to the same `[storage]` section.
`takewhale-server` can also read `TAKEWHALE_S3_ACCESS_KEY_ID` and `TAKEWHALE_S3_SECRET_ACCESS_KEY`.

### Azure upload fails

`AZURE_STORAGE_*` variables are not read. Put the sign-in details in an `auth` block:

```toml
[storage]
backend = "azure"
container = "my-container"
auth = { type = "connection_string", value = "DefaultEndpointsProtocol=https;AccountName=...;AccountKey=...;EndpointSuffix=core.windows.net" }
```

### Google Cloud sign-in fails

Set `credentials_path` in `[storage]`, or point Application Default Credentials at a key file:

```bash
export GOOGLE_APPLICATION_CREDENTIALS=/path/to/service-account.json
```

### MinIO says the bucket does not exist

Create the bucket first. Takewhale never creates buckets.

```bash
mc mb myminio/media-bucket
```

See [Storage Backend Configuration](./storage-config.md).

## Slow transfers

### Push goes through the server instead of straight to the bucket

With S3-compatible storage, your computer normally uploads large files straight to the bucket.
If it cannot reach the bucket, Takewhale sends the data through the server instead. The push still works, but slower.
With logging on, you see "falling back to proxy".

| Cause | Fix |
|---|---|
| The bucket only accepts traffic from a private network | Expected. The server route is correct |
| A firewall blocks the bucket address | Allow outgoing HTTPS to the bucket, or keep using the server route |
| The bucket policy only allows some IP addresses | Add your computer's public address to the policy |
| `endpoint` points to a host only the server can reach | Use an address both can reach, or keep using the server route |

To test if your computer can reach the bucket:

```bash
curl -I https://<your-bucket>.s3.<region>.amazonaws.com/
```

A `403` answer means the network is fine. A timeout means the network is blocked.

### Push times out on large files

Raise the time limits with environment variables:

| Variable | What it does | Default |
|---|---|---|
| `TAKEWHALE_DATA_READ_TIMEOUT_SECS` | Longest gap allowed between bytes | `300` |
| `TAKEWHALE_RETRY_BUDGET_SECS` | Total time to keep retrying one request | `120` |

```bash
TAKEWHALE_DATA_READ_TIMEOUT_SECS=1800 TAKEWHALE_RETRY_BUDGET_SECS=300 takewhale push
```

`TAKEWHALE_RETRY_BUDGET_SECS` replaced `TAKEWHALE_PACK_PUT_RETRY_BUDGET_SECS` in 0.9. The old name is no longer read.

### Clone, pull or push is slow

Try more parallel transfers:

```bash
TAKEWHALE_UPLOAD_CONCURRENCY=64 takewhale push
TAKEWHALE_DOWNLOAD_CONCURRENCY=64 takewhale pull
```

For a big repository, clone less data with `clone --partial` or `clone --sparse <DIR>`.
See [Performance Optimization](./performance.md).

### `add` is slow or uses a lot of memory

`add` uses one worker per CPU core, up to 8. Use fewer workers:

```bash
takewhale add --jobs 4 assets/
takewhale add --no-parallel assets/
```

## Check the repository

### `fsck` reports problems

1. See the full list.

   ```bash
   takewhale fsck --full
   ```

2. Preview a repair.

   ```bash
   takewhale fsck --repair --dry-run
   ```

3. Repair. Takewhale restores damaged data from your working files or the remote when it can.

   ```bash
   takewhale fsck --repair
   ```

Damaged copies are moved to `.takewhale/quarantine`. Delete them later with `takewhale fsck --purge-quarantine`.

### After a crash or power cut

1. Check the repository with `takewhale fsck`.
2. If it is clean, run `takewhale gc` to remove half-written data.
3. If it has problems, follow the steps above.

### "Not a takewhale repository"

You are not inside a repository, or its `.takewhale/` folder is missing.

```bash
ls .takewhale/
takewhale -C /path/to/repo status
```

`-C` runs the command as if you were in that folder.

### `gc` says another clean-up is running

Only one `gc` runs per repository at a time. A manual `gc` waits about 10 seconds, then stops with the error code `gc_running`.
Wait for the other `gc` to finish, then try again.

## File format questions

### Illustrator or InDesign files look bigger after `add`

They are not compressed bigger. InDesign files are stored as they are.
Illustrator files are compressed with zstd, and kept as they are if that would be bigger.
A larger repository comes from new content.

### Which 3D files are recognised?

`takewhale media info` reads these 3D extensions: `obj`, `fbx`, `blend`, `gltf`, `glb`, `stl`, `ply`, `usd`, `usda`, `usdc`, `usdz`.
Other 3D files are still versioned. They just show less detail.

## Turn on detailed logs

Logs go to standard error. Normal output stays the same.

```bash
TAKEWHALE_LOG=warn,takewhale=debug takewhale push
TAKEWHALE_LOG=debug takewhale --log-format json status
```

`TAKEWHALE_LOG` wins over `RUST_LOG` when both are set.

## Related pages

- [takewhale fsck](../cli/fsck.md)
- [takewhale gc](../cli/gc.md)
- [takewhale verify](../cli/verify.md)
- [Configuration Reference](../reference/config.md)
- [Environment Variables](../reference/environment.md)
