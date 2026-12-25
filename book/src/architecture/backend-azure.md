# Azure Blob Storage Backend

The Azure backend keeps your data in a container in Azure Blob Storage. A container is Azure's word for a bucket.

Pick it when your team already uses Microsoft Azure.

## Minimal config

```toml
[storage]
backend = "azure"
container = "media"
auth = { type = "account_key", account_name = "mystorageaccount", account_key = "..." }
```

Create the `media` container in Azure first. Takewhale never creates a container.

## Settings

| Setting | What it does | Default |
|---------|--------------|---------|
| `container` | The container name, 3 to 63 characters. It must exist already | required |
| `prefix` | A folder inside the container | `""` |
| `auth` | How Takewhale signs in. Pick one of the four types below | required |

## Ways to sign in

The `auth` table has a `type` and the fields for that type.

| `type` | Fields | Use it for |
|--------|--------|------------|
| `account_key` | `account_name`, `account_key` | The storage account's shared key |
| `connection_string` | `value` | A full Azure connection string |
| `sas` | `account_name`, `token` | A shared access signature token. A leading `?` is fine |
| `emulator` | none | The local Azurite emulator, for testing |

Examples:

```toml
auth = { type = "connection_string", value = "DefaultEndpointsProtocol=https;AccountName=...;AccountKey=...;EndpointSuffix=core.windows.net" }
```

```toml
auth = { type = "sas", account_name = "mystorageaccount", token = "sv=...&sig=..." }
```

```toml
auth = { type = "emulator" }
```

Azure keys come from the config file only. There are no environment variables for them.

> **Warning:** The config file holds secrets in plain text. Takewhale keeps `config.toml` readable by you only.

## Older config files

Before config version 3, the keys sat directly under `[storage]`, with no `auth` table. Takewhale moves such a file to the new shape when it opens it, and keeps a `.bak` copy of the old file.

If a file says `config_version = 3` or later but still has the old keys, Takewhale stops with an error. The error shows the `auth` line to write.

## How data moves

The server signs links for each object, and your computer sends data straight to Azure. Large packs upload in blocks, which is Azure's way to upload in parts. If the server cannot sign a link, the data goes through the server.

> **Note:** Signed links do not work with the Azurite emulator. Azurite rejects the link format that real Azure accepts. Use a real Azure account to test direct transfers.

## Check that it works

Test the container and key from the server machine:

```bash
printf 'account-key=KEY\n' | \
  takewhale-server storage-test --storage azure --storage-container media \
    --storage-account mystorageaccount --storage-secret-stdin
```

To test a connection string, send the line `connection-string=...` instead and leave out `--storage-account`. `storage-test` has no option for a SAS token.

You see `{"ok":true}` when the container works.

## Tune it

| Variable | What it does | Default |
|----------|--------------|---------|
| `TAKEWHALE_AZURE_PUT_BLOCK_CONCURRENCY` | How many blocks of one upload are sent at once | `8` |
| `TAKEWHALE_AZURE_IO_TIMEOUT_SECS` | Seconds before one storage call gives up | `120` |
| `TAKEWHALE_AZURE_DISABLE_MPU` | Set to any value to send each pack in one piece. Uses much more memory | not set |

## Common errors

| What you see | What to do |
|--------------|------------|
| `bucket '<name>' does not exist` | Create the container first |
| `container name must be 3-63 characters long` | Pick a longer or shorter name |
| `storage.auth` is missing | Add an `auth` line. See [Ways to sign in](#ways-to-sign-in) |
| `Azure storage config uses the removed flat format ...` | Replace the old keys with the `auth` line the error shows |
