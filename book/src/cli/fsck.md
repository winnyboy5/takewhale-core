# takewhale fsck

`fsck` checks your repository for damage, and can repair it.
It reads every stored object, checks each reference, and checks that history links up.

## When to use it

- Something failed to read, or a checkout went wrong.
- You want a full health check, for example before a backup.
- You want to repair damaged or missing data (`--repair`).

For a fast check in CI, use [verify](./verify.md).

## Usage

```bash
takewhale fsck [OPTIONS]
```

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--full` | Also look for dangling objects: data nothing points to. Slower. | off |
| `--quick` | Check objects and references only. Skip the history links. | off |
| `--all` | Show every object checked. | off |
| `--lost-found` | Show dangling objects. | off |
| `--no-dangling` | Do not look for dangling objects. | |
| `--repair` | Repair damaged and missing objects. Never deletes them. | off |
| `--dry-run` | Show what `--repair` or `--purge-quarantine` would do. Changes nothing. | off |
| `--purge-quarantine` | Delete every copy in `.takewhale/quarantine`. Asks first. Runs no check. | off |
| `--yes` | Do not ask, with `--purge-quarantine`. Required with `--machine`. | off |
| `--max-objects <N>` | Check at most this many objects, in the same order every time. A run cut short says so. The check after `--repair` always reads everything. `--quick` ignores this option. `0` means no limit. | `0` |
| `-q`, `--quiet` | Print only errors. | off |
| `-v`, `--verbose` | Print the check settings and more detail for each issue. | off |

The [global options](./README.md#options-every-command-takes) work too.

## What each mode checks

| Check | `--quick` | default | `--full` |
|---|---|---|---|
| Objects read back and match their hash | yes | yes | yes |
| References point to real versions | yes | yes | yes |
| History and files link up | no | yes | yes |
| Chains of differences are sound | no | yes | yes |
| Dangling objects | no | no | yes |

`fsck` also reports a version whose file list holds an unsafe path, such as `//?/D:/work/file.txt` or a path with `..`. That version cannot be checked out. It is an error that `--repair` cannot fix. Versions made by this release cannot hold such a path.

## Examples

Basic check:

```bash
takewhale fsck
```

```text
🔍 Checking repository integrity at /home/sam/my-project/.takewhale

📊 Statistics:
  • Objects checked: 7
  • References checked: 3

✅ Repository integrity: PERFECT
```

Full check, with dangling objects:

```bash
takewhale fsck --full
```

See what a repair would do, then repair:

```bash
takewhale fsck --repair --dry-run
takewhale fsck --repair
```

## How repair works

This picture shows where `--repair` looks for a good copy of a damaged object.

```mermaid
flowchart TD
    D["Damaged or missing object"] --> W{"Matching file in<br/>working folder?"}
    W -- yes --> OK["Restored"]
    W -- no --> P{"Good copy in<br/>a pack file?"}
    P -- yes --> OK
    P -- no --> R{"Good copy on<br/>the remote?"}
    R -- yes --> OK
    R -- no --> Q["Moved to quarantine"]
```

- The remote is `origin`, or the only remote.
- If the remote cannot help, `fsck` says why in one line. For example: no remote, server not reached, login refused, or no good copy there.
- A damaged object that nothing can restore moves to `.takewhale/quarantine/<kind>/<object id>`. The object is then missing, so `fsck` still fails.
- `fsck` lists the files whose saved version is now lost. The file in your working folder may be fine.

```text
✖ 1 file(s) have saved versions that can no longer be restored:
    photo.bin
```

- When errors remain, `fsck` lists the files that need the missing or damaged data and prints `takewhale add --verify <paths>` for those in your working folder. Run it if those files are the saved versions: `add --verify` stores their pieces again.

```text
Files that need the missing or damaged data:
    plate.exr
💡 If the files in the working folder are those versions, store them again with: takewhale add --verify plate.exr
```

- A broken branch or tag is removed. Its value is saved first to `.takewhale/quarantine/refs/<name>`. `HEAD` and remote branches are never removed.
- A damaged pack file is read entry by entry. Each entry is checked against its own id, so one bad byte no longer hides the rest. Its good entries go to a new pack, and each is read back from it. Damaged entries are restored first, from the working folder or the remote. Only then does the old pack move to `.takewhale/quarantine/pack/`, with a list of the ids it held beside it. A pack whose end is cut off may have held objects nobody can name: it stays until everything the branches need reads again.
- A chunk pack's `.jsonl` index that no longer matches its pack is written again from the pack. The old one is kept in `.takewhale/quarantine/pack/`.
- Dangling objects are not repaired. [gc](./gc.md) deals with them.
- After a repair, `fsck` checks again. Its exit code describes the repository as it is afterwards.

The quarantine folder is always on your local disk, even when objects live in a bucket (S3, GCS, Azure).

## The quarantine folder

- Every `fsck` run, except `--dry-run`, deletes a quarantined copy whose object now reads back correctly. A quarantined pack goes once every id it held reads back.
- It also deletes a saved reference when the reference of the same name now holds the same version.
- Nothing else is deleted by itself. `gc` never touches the folder.
- When the folder is not empty, `fsck` prints how many entries it holds and their size.

`takewhale fsck --purge-quarantine` deletes every copy:

- It asks first. Without a terminal it refuses unless you pass `--yes`.
- It prints how many copies and bytes it deleted, and repeats the files that can no longer be restored.
- With `--dry-run` it only lists what it would delete.
- It deletes only the files it listed, never other files you put there.

## Notes you may see

A clone downloads one branch. Other branches stay on the server, and `fsck` prints a note for each. The check still passes.

```text
ℹ Branch origin/look-dev is not downloaded yet. Switch to it, or run fetch, to get it.
```

In a partial clone, `fsck` counts large files that are not downloaded yet. These are not errors:

```text
  • Large files not downloaded yet (partial clone): 12
```

A new repository with no versions yet is healthy.

## Machine output

`takewhale --machine fsck` adds `quarantine_count` and `quarantine_bytes`. After `--repair` it adds `restored`, `quarantined`, `refs_removed`, `unrestorable_files` and `repair_errors`. `--purge-quarantine` reports `deleted_count`, `deleted_bytes` and `unrestorable_files`.

## Exit codes

- `0`: no errors. Warnings and notes do not fail the check.
- Not `0`: errors found, files that can no longer be restored, a purge not confirmed, or `fsck` could not run. This holds with `--quiet` too.

## Common errors

| Message | What to do |
|---|---|
| `Repository integrity: FAILED` | Run `takewhale fsck --repair --dry-run`, then `--repair`. |
| `<n> issue(s) can be repaired with: takewhale fsck --repair` | Run the repair. |
| `store them again with: takewhale add --verify <paths>` | If those files are the saved versions, run the command. |
| A purge refused without a terminal | Add `--yes`. |

## fsck or verify?

| | fsck | verify |
|---|---|---|
| Speed | Thorough | Fast |
| Checks history links | Yes | No |
| Finds dangling objects | With `--full` | No |
| Can repair | Yes | No |
| Best for | Audits and recovery | Quick health checks and CI |

## See also

- [verify](./verify.md): fast integrity check.
- [gc](./gc.md): clean up dangling data.
- [Backup and recovery](../advanced/backup-recovery.md)
