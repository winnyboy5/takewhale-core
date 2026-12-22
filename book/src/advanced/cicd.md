# CI/CD Integration

This page shows how to use Takewhale in automated build and test pipelines.
Use it when a CI job needs to read, check or publish files kept in Takewhale.

Takewhale repositories live on a `takewhale-server`, not in your CI system's own source checkout.
So a CI job usually clones from the server first.

## The CI flow

The diagram shows a typical job, from start to finish.

```mermaid
flowchart LR
    A[Install takewhale] --> B["Clone with an API key"]
    B --> C["Check: verify, fsck"]
    C --> D["Build or test"]
    D --> E["Optional: add, commit, push"]
```

## Give CI its own key

CI should sign in with an **API key**, not a person's password. An API key is a long secret made for scripts.

1. Make a key while you are logged in:

   ```bash
   takewhale auth key create --name ci --server http://media-server.example.com:3000
   ```

2. Copy the key it prints. It is shown only once.
3. Store it in your CI system's secret store as `TAKEWHALE_API_KEY`.

Takewhale sends `TAKEWHALE_API_KEY` in the `X-Api-Key` header.
`TAKEWHALE_TOKEN` is the other choice. It sends a bearer token, and it wins if both are set.

To limit what the key can do, add `--permissions`. To remove it later, run `takewhale auth key revoke`.
See [Authentication](../reference/authentication.md).

## Settings CI uses

| Variable | What it does |
|---|---|
| `TAKEWHALE_API_KEY` | API key for the server |
| `TAKEWHALE_TOKEN` | Bearer token for the server. Wins over the API key |
| `TAKEWHALE_AUTHOR_NAME` | Name on versions the job saves |
| `TAKEWHALE_AUTHOR_EMAIL` | Email on versions the job saves |
| `TAKEWHALE_LOG` | Turns on detailed logs, for example `warn,takewhale=debug` |

Storage keys are not among these. `AWS_*` and `AZURE_STORAGE_*` variables are not read.
See [Environment Variables](../reference/environment.md) for the full list.

## Install the command line

Release files are on the GitHub releases page. Linux archives hold the `takewhale` program at the top level.

```bash
VERSION="0.9.0-rc.1"
curl -fsSL "https://github.com/winnyboy5/takewhale-core/releases/download/v${VERSION}/takewhale-${VERSION}-x86_64-linux.tar.gz" \
  | sudo tar xz -C /usr/local/bin takewhale
takewhale --version
```

Other archives: `aarch64-linux`, `x86_64-macos`, `aarch64-macos` (`.tar.gz`) and `x86_64-windows` (`.zip`).

## Example: GitHub Actions

This job clones a repository, checks it, and prints its size.

```yaml
name: Takewhale checks

on: [push, workflow_dispatch]

jobs:
  check-assets:
    runs-on: ubuntu-latest
    env:
      TAKEWHALE_API_KEY: ${{ secrets.TAKEWHALE_API_KEY }}
      VERSION: "0.9.0-rc.1"
    steps:
      - name: Install Takewhale
        run: |
          curl -fsSL "https://github.com/winnyboy5/takewhale-core/releases/download/v${VERSION}/takewhale-${VERSION}-x86_64-linux.tar.gz" \
            | sudo tar xz -C /usr/local/bin takewhale

      - name: Clone
        run: takewhale clone --partial http://media-server.example.com:3000/my-project

      - name: Check integrity
        run: takewhale -C my-project verify

      - name: Show stats
        run: takewhale -C my-project stats
```

`--partial` skips large files until a step needs them. This keeps the job fast.

## Example: GitLab CI

```yaml
check-assets:
  image: ubuntu:24.04
  variables:
    VERSION: "0.9.0-rc.1"
  before_script:
    - apt-get update -qq && apt-get install -y -qq curl ca-certificates
    - curl -fsSL "https://github.com/winnyboy5/takewhale-core/releases/download/v${VERSION}/takewhale-${VERSION}-x86_64-linux.tar.gz" | tar xz -C /usr/local/bin takewhale
  script:
    - takewhale clone --partial http://media-server.example.com:3000/my-project
    - takewhale -C my-project verify
    - takewhale -C my-project stats
```

Store `TAKEWHALE_API_KEY` as a masked CI variable.

## Get one file without cloning

`takewhale download` fetches one file by its full address. It needs no repository.

```bash
takewhale download http://media-server.example.com:3000/my-project/assets/logo.png -o logo.png
takewhale download http://media-server.example.com:3000/my-project/assets/logo.png --ref v1.0
```

## Save and publish from CI

A job can save new files and push them back.

```bash
cd my-project
cp ../build/output/*.exr renders/
takewhale add renders/
TAKEWHALE_AUTHOR_NAME="CI Bot" TAKEWHALE_AUTHOR_EMAIL="ci@example.com" \
  takewhale commit -m "Automated render update"
takewhale push
```

The API key needs write access to the repository.

## Read results from a script

Add `--machine` to any command except `completions`. It prints one JSON result on standard output, and progress as JSON lines on standard error.
A command that would ask a question fails with the code `needs_input` instead of waiting.

```bash
takewhale --machine -C my-project status
```

Commands that ask before deleting, such as `restore` and `gc`, need `--yes` in scripts.
`stash clear` needs `--yes`, and so does `reset --hard` when it would discard unsaved changes.

## Test against a local MinIO

The repository includes a Compose file with storage emulators for tests.
It also makes two MinIO buckets: `takewhale-test` and `takewhale-repos`.

```bash
docker compose -f docker-compose.test.yml up -d
```

Then point a repository's `[storage]` at MinIO. The keys go in the config file, and `endpoint` selects MinIO:

```toml
[storage]
backend = "s3"
bucket = "takewhale-test"
region = "us-east-1"
access_key_id = "minioadmin"
secret_access_key = "minioadmin"
endpoint = "http://localhost:9000"
```

Stop the emulators afterwards:

```bash
docker compose -f docker-compose.test.yml down -v
```

## Make CI faster

- Cache the `takewhale` binary between runs, keyed on the version.
- Use `clone --partial` and `clone --sparse <DIR>` to download less.
- Match `add --jobs` to the runner's CPUs, for example `--jobs "$(nproc)"`.
- Use `verify` for quick checks. Keep `fsck` for a full check.
- Put cloud buckets in the same region as the runners.

## Fix CI problems

| Problem | Fix |
|---|---|
| `takewhale: command not found` | Check the install step put it in a folder on `PATH` |
| `401` or "unauthorized" | Check `TAKEWHALE_API_KEY` is set in the job and the key is not revoked |
| "The server does not have that" | Check the repository name in the address |
| `author_missing` | Set `TAKEWHALE_AUTHOR_NAME` and `TAKEWHALE_AUTHOR_EMAIL` |
| A command waits for an answer | Add `--yes`, or use `--machine` so it fails instead |
