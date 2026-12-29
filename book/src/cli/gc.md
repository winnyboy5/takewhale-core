# takewhale gc

`gc` deletes stored data that no version uses any more, and can pack the rest more tightly.
"gc" stands for garbage collection.

## When to use it

- You removed or replaced many large files and want the space back.
- You want loose objects packed (`--repack`).
- You want to see how much space could be freed, without deleting (`--dry-run`).

Takewhale also runs a light `gc` by itself after some commands. See [Automatic clean-up](#automatic-clean-up).

## Usage

```bash
takewhale gc [OPTIONS]
```

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--dry-run` | Show what would be done. Deletes and writes nothing. | off |
| `--no-prune` | Report unused data, but do not delete it. | prune on |
| `-y`, `--yes` | Do not ask before deleting. | ask above 100 objects |
| `--auto` | Run only if there is enough to clean. Never asks. | off |
| `--repack` | Pack loose objects into pack files, and store some older versions as differences. | off |
| `--max-pack-size <N>` | Most objects per pack file. `0` means no limit. | `0` |
| `-q`, `--quiet` | Print less. | off |
| `-v`, `--verbose` | Print more. | off |

The [global options](./README.md#options-every-command-takes) work too.

## What gc keeps and what it deletes

This picture shows how `gc` decides what to keep.

```mermaid
flowchart TD
    A["Stored object"] --> R{"Reachable from a branch,<br/>tag, HEAD or staging area?"}
    R -- yes --> K["Keep"]
    R -- no --> G{"Written in the<br/>last hour?"}
    G -- yes --> K
    G -- no --> D["Delete"]
```

The steps of a run:

1. Find everything reachable from branches, tags, `HEAD` and the staging area.
2. Find stored objects that nothing reaches.
3. Delete them. Above 100 objects, `gc` asks first, unless you pass `--yes` or `--auto`.
4. Delete unused chunks, chunk lists and stored differences.
5. With `--repack`, pack what is left (see below).

Only one `gc` runs on a repository at a time. It holds `.takewhale/gc.lock`. A second `gc` waits about 10 seconds, then fails with the error code `gc_running`. `gc --auto` skips at once and tries again next time.

Other commands that store data, such as `add` and `fetch`, wait while `gc` deletes. They print `waiting for gc to finish` once, on standard error. With `--quiet` or `--machine` they wait silently.

### The grace period

Unused is not always garbage. Another person may have uploaded data that their next version will point to. Deleting it would lose their work.

So `gc` keeps anything unused that was written in the last `TAKEWHALE_GC_GRACE_SECS` seconds. The default is `3600`, one hour.

- A recent chunk list keeps every chunk it names.
- A recent version keeps every object it names, even old ones.
- A file stored as differences keeps every older version it is built on.
- If `gc` cannot read an object's age, it keeps the object and warns.

> **Warning:** Setting `TAKEWHALE_GC_GRACE_SECS=0` removes this protection. Only do it on a repository nobody else writes to.

Every storage type reports age: file times on local disk, `LastModified` on S3-compatible storage, `create_time` on GCS and `Last-Modified` on Azure.

## Examples

See what would be freed:

```bash
takewhale gc --dry-run
```

```text
ℹ Running in dry-run mode (no changes will be made)
✅ gc: checked 7 objects, would remove 0, would free 0 bytes (0.01s)
```

Add `-v` to see each step and the full statistics table.

Clean up without being asked:

```bash
takewhale gc --yes
```

Only report, never delete:

```bash
takewhale gc --no-prune
```

`--no-prune` stops after the report. It does not look at chunks or differences.

Pack and store older versions as differences:

```bash
takewhale gc --repack
```

Limit pack files to 500 objects:

```bash
takewhale gc --repack --max-pack-size 500
```

## Automatic clean-up

`add`, `commit`, `pull` and `clone` count as triggers. Every 100 triggers, Takewhale runs `gc --auto`. Set `TAKEWHALE_AUTO_GC_INTERVAL` to change the count.

`gc --auto` does nothing unless unused data is at least 50 MiB, or at least 100 objects. With `-v` it says why it skipped.

- In a terminal, the clean-up runs inside the command and prints "Cleaning up unused data...".
- In the desktop app, the save returns at once. The app then runs `gc --auto` in the background.
- Under `--machine`, the reply carries `"gc_due": true` when a clean-up is due. The field is absent otherwise.

## What --repack does

> **Known issue:** Today `gc --repack` adds no differences for most files. In the 2026-12-28 benchmark it stored none on any of 9 media formats, and saved 0 bytes. See [#254](https://github.com/winnyboy5/takewhale-core/issues/254).

`add` already stores many new versions and pieces as differences. `--repack` leaves those where they are. The rules below say when it makes a new one.

### Small files

- An older version is stored as the difference from the next newer version.
- The newest version stays whole, so checking out the latest version stays fast.
- A chain of differences is at most 10 deep. Then a whole copy starts a new chain.
- A difference is kept only when it is smaller than the whole object.
- Every read is checked against the version's BLAKE3 hash. A mismatch is an error.
- A loose copy is deleted only after the packed copy reads back correctly.
- Earlier `--repack` packs are rewritten only when that saves space, and only while they total 256 MiB or less. An old pack is deleted only after every object in it reads back from the new pack. If that check fails, `gc` keeps it and prints "Old pack kept: read-back check failed".
- Packs that `push` and `clone` make are never rewritten.

### Large files

A large file is one that `add` stored in chunks.

- This runs only with `--repack`, and not with `--dry-run` or `--auto`.
- The newest version stays as chunks. An older version becomes one difference from the next newer version.
- A chain is at most 4 deep. A version over 64 MiB stays as it is.
- A difference is kept only when it is smaller than the chunks only that version uses.
- With remotes set up, only a version that every remote already has is converted. Push first.
- `push` sends such a version as chunks, so a server never stores these differences.

The space is freed later. The chunks a conversion leaves unused are new, so the grace period keeps them. A later `gc` deletes them and reports "Freed from large files".

`gc` prints a count line only when it is not 0:

```text
Large files stored as differences: 2
Large files kept: not on every remote: 1
Large files kept: no space saved: 1
Freed from large files: 0 bytes
Freed after the grace period.
```

If writers hold the chunk lock for 30 seconds, `gc` skips the chunk clean-up in that run and prints "Chunk clean-up skipped: writers are busy. The next clean-up tries again." The other steps still run.

### Measured results

On one machine, three chains of a file's versions shrank by 68%, 44% and 29.8% with large-file differences. `add` took up to 1.11 times as long, newest checkout up to 1.13 times and oldest checkout up to 1.34 times. `gc --repack` took 2.0 to 2.3 times as long. These are single-machine figures from the project's own benchmark notes (`FUTURE_TODOS.md`), so treat small ratios as noise.

## Machine output

With `--machine`, the `gc` report adds these numbers. They are 0 unless `--repack` ran, and always 0 on a `--dry-run`.

| Field | Matches the line |
|---|---|
| `packed_objects` | Packed objects |
| `stored_as_differences` | Stored as differences |
| `pack_bytes` | Pack size |
| `pack_bytes_saved` | Saved |
| `loose_objects_removed` | Loose objects removed |
| `large_stored_as_differences` | Large files stored as differences |
| `large_bytes_freed` | Freed from large files |
| `large_kept_remote` | Large files kept: not on every remote |
| `large_kept_depth` | Large files kept: chain too long |
| `large_kept_gain` | Large files kept: no space saved |

`chunk_sweep_skipped` is `true` when the chunk clean-up was skipped. The desktop app's Maintenance view shows the same words.

## Common errors

| Message | What to do |
|---|---|
| Error code `gc_running` | Another `gc` is running. Wait and try again. |
| Asked to confirm, with no terminal | Add `--yes`. |
| "Old pack kept: read-back check failed" | Nothing was lost. Run `takewhale fsck` to check the repository. |

## See also

- [fsck](./fsck.md): check and repair the repository.
- [stats](./stats.md): see repository size.
- [Delta compression](../guides/delta-compression.md)
