# takewhale verify

`verify` checks that your repository's data is whole and readable. Use it for a quick health check, for example in CI or after a copy.

## When to use it

- You want a fast check before you push or ship.
- You copied or restored a repository and want to be sure it is intact.
- You want to check one version, or a range of versions.

For a full audit, with dangling objects and repair, use [fsck](./fsck.md).

## Usage

```bash
takewhale verify [OPTIONS] [COMMIT]
```

- With no `COMMIT`, Takewhale checks the whole repository.
- With `COMMIT`, it checks that version, the versions before it, and everything they use. `COMMIT` can be an id, a short id, a branch or `HEAD`.
- With `--start` and `--end`, it checks a range of versions.

## What verify checks

This picture compares `verify` with `fsck`.

```mermaid
flowchart LR
    V["verify"] --> O["Objects readable"]
    V --> R["Refs valid"]
    V --> X["No missing objects"]
    F["fsck"] --> O
    F --> R
    F --> X
    F --> D["Dangling objects"]
    F --> P["Repair"]
```

- Every object is read and checked.
- Every ref must point at an object that exists.
- A walk from every ref finds missing objects.
- Without `--quick`, the chains of stored chunk differences are checked too.
- In a partial clone, large files not yet downloaded are not reported as missing.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `COMMIT` | Check this version and its history. | Whole repository |
| `--start <COMMIT>` | Start of a range of versions to check. | The first version |
| `--end <COMMIT>` | End of the range, included. | `COMMIT`, else `HEAD` |
| `--quick` | Skip the chunk difference chain check. Objects, refs and missing objects are still checked. | Off |
| `--detailed` | Print statistics, the id or ref for each error, and warnings. | Off |
| `--checksums` | Accepted, but changes nothing today. Objects are always checked. | Off |
| `-v`, `--verbose` | Print statistics and per-version results. | Off |
| `-q`, `--quiet` | Print only errors. Use the exit code. | Off |

## Examples

### Check the whole repository

```bash
takewhale verify
```

When all is well it prints `All verifications passed`.

### Check one version

```bash
takewhale verify HEAD
```

### Check a range

```bash
takewhale verify --start 3f9a2c1 --end main
```

### Use in CI

```bash
takewhale verify --quick --quiet || exit 1
```

### See every detail

```bash
takewhale verify --detailed
```

## Exit codes

| Code | Meaning |
|---|---|
| `0` | All checks passed. |
| `1` | At least one error, or the repository could not be opened. |
| `2` | A flag or argument was wrong. |

## Common errors

| Message | What to do |
|---|---|
| `Verification failed with <n> error(s)` | Run `takewhale verify --detailed` to see which objects. Then run `takewhale fsck`. |
| `Failed to open repository. Is this a Takewhale repository?` | Run it inside a repository, or pass `-C <path>`. |

## See also

- [takewhale fsck](./fsck.md): full check, with repair
- [takewhale gc](./gc.md): clean up storage
- [takewhale stats](./stats.md): repository numbers
