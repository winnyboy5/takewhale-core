# takewhale stats

`stats` prints numbers about your repository: storage use, versions, branches, files and authors. Use it to see how big a project is and how well it is compressed.

## When to use it

- You want to know how much disk the repository uses.
- You want to see how much compression and deduplication save.
- You want numbers for a monitoring tool, as JSON or Prometheus text.

## Usage

```bash
takewhale stats [OPTIONS]
```

With no section flag, every section is shown. With one or more section flags, only those sections are shown.

## Sections

| Section | What it shows |
|---|---|
| Recent Operations | The last pull, push and branch switch. Only shown when every section is shown. |
| Storage | Object count, original size, storage used and compression ratio. |
| Branches | Local branches, remote branches and tags. |
| Commits | Total versions, first and last version date. |
| Files | Tracked files, split into media, text and other. |
| Authors | Versions per author. |
| Compression | Method used, storage used and a per-file-type list for large chunked files. |

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--storage` | Show the Storage section. | Off |
| `--files` | Show the Files section. | Off |
| `--commits` | Show the Commits section. | Off |
| `--branches` | Show the Branches section. | Off |
| `--authors` | Show the Authors section. | Off |
| `--compression` | Show the Compression section. | Off |
| `--all` | Show every section. | On when no section flag is given |
| `--json` | Print JSON. | Off |
| `--prometheus` | Print Prometheus text, for monitoring tools. | Off |
| `-v`, `--verbose` | Add a storage breakdown, pack and manifest counts, the largest shard folder and this run's cache counters. | Off |
| `-q`, `--quiet` | Print nothing. This wins over `--json` and `--prometheus`. | Off |

## Examples

### See everything

```bash
takewhale stats
```

### See only storage, with detail

```bash
takewhale stats --storage -v
```

### Feed a script

```bash
takewhale stats --json
```

The JSON has the keys `storage`, `commits`, `branches`, `files` and `authors`.

### Feed a monitoring tool

```bash
takewhale stats --prometheus
```

This prints these gauges:

- `takewhale_storage_bytes_total`
- `takewhale_objects_total`
- `takewhale_commits_total`
- `takewhale_packs_total`
- `takewhale_chunks_total`

## Common errors

| Problem | What to do |
|---|---|
| `Not a takewhale repository` | Run the command inside a repository, or pass `-C <path>`. |
| Media counts by type are missing | Media details may be turned off with `TAKEWHALE_MEDIA_META=0`. |

## See also

- [takewhale gc](./gc.md): clean up and shrink storage
- [takewhale fsck](./fsck.md): check the repository
- [takewhale verify](./verify.md): quick integrity check
