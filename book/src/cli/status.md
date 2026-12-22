# takewhale status

`status` shows what changed in your working folder since the last saved version. Run it before you save, so you know what will go in.

## When to use it

- You want to see which files are new, changed or deleted.
- You want to check what is staged before you save a version.
- You want to know if your branch is ahead of or behind the server.
- A merge or rebase stopped and you want to see which files still conflict.

## Usage

```bash
takewhale status [OPTIONS]
```

`status` never talks to the server. Ahead and behind counts come from your local tracking refs. Run `takewhale fetch` first to get the newest server state.

## Where a file can be

This picture shows the states `status` reports, and the command that moves a file on.

```mermaid
flowchart LR
    U["Untracked"] -->|"add"| S["Staged"]
    M["Modified"] -->|"add"| S
    S -->|"commit"| C["Saved version"]
    C -->|"edit file"| M
```

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--tracked` | Show only staged, modified and deleted files. | Both shown |
| `--untracked` | Show only untracked files. | Both shown |
| `--ignored` | Also show files that `.takewhaleignore` excludes. | Off |
| `-s`, `--short` | Only one short `XY path` line per file, such as `A  new.psd` or ` M hero.psd`: no header, titles or hints. With `-b`, a `## <branch>` line comes first. | Off |
| `--porcelain` | Stable one-line-per-file output for scripts. | Off |
| `-b`, `--branch` | Show the branch line, with ahead and behind counts. Long output shows it anyway. | Off |
| `--json` | Print one JSON document. No colours or progress. | Off |
| `-v`, `--verbose` | Add the total size of changed files to the summary line. | Off |
| `-q`, `--quiet` | Print nothing except porcelain lines. | Off |

## What the long output looks like

```text
On branch: main
Changes to be committed:
  (use "takewhale reset <file>..." to unstage)
  new file:   project_video.mp4

Changes not staged for commit:
  (use "takewhale add <file>..." to update what will be committed)
  modified:   README.md
  deleted:    old_notes.txt

Untracked files:
  (use "takewhale add <file>..." to include in what will be committed)
  draft_design.psd

1 staged, 1 modified, 1 deleted, 1 untracked
```

- The summary line appears only when something changed.
- With `-v` it ends with `(total size: …)`.
- When nothing changed you see `Nothing to commit, working tree clean`.
- Changed media files can get an extra `media: …` line with details. Set `TAKEWHALE_MEDIA_META=0` to turn this off.

## Short and porcelain codes

| Code | Meaning |
|---|---|
| `M ` | Staged, and the file was already in the last version. |
| `A ` | Staged, and the file is new. |
| ` M` | Changed on disk, not staged. |
| ` D` | Deleted on disk, not staged. |
| `??` | Untracked. |
| `!!` | Ignored. Only with `--ignored`. |

Porcelain output has no headers and no colours. Paths are sorted in each group. Existing codes never change meaning, but new codes may be added.

## The branch line

With `-b`, the branch line shows the upstream when one is set:

| You see | Meaning |
|---|---|
| `On branch: main` | No upstream is set. |
| `On branch: main — origin/main` | Upstream set, but never fetched. No counts yet. |
| `On branch: main — origin/main: ahead 2` | You have 2 versions the server lacks. |
| `On branch: main — origin/main: behind 1` | The server has 1 version you lack. |
| `On branch: main — origin/main: ahead 2, behind 1` | Both sides have new versions. |
| `HEAD detached at <id>` | You are not on a branch. `<id>` is 7 characters; `-v` shows it in full. |

## JSON output

`--json` prints the same data as the other formats:

```json
{
  "format_version": 1,
  "branch": {
    "name": "main",
    "detached": false,
    "detached_oid": null,
    "has_commits": true,
    "upstream": { "name": "origin/main", "ahead": 2, "behind": 0 }
  },
  "staged": [{ "path": "project_video.mp4", "kind": "added" }],
  "modified": ["README.md"],
  "deleted": ["old_notes.txt"],
  "untracked": ["draft_design.psd"],
  "ignored": [],
  "operation": null,
  "unresolved": [],
  "summary": { "staged": 1, "modified": 1, "deleted": 1, "untracked": 1, "total_size": null }
}
```

- `format_version` changes only when the shape changes in a way that breaks readers.
- `branch.upstream` is `null` when no upstream is set.
- `ahead` and `behind` are `null`, not `0`, when the tracking ref was never fetched.
- `operation` is `null` unless a merge, rebase, cherry-pick or revert stopped part way. Then it holds `kind` (`merge`, `rebase`, `cherry_pick` or `revert`), `ours` and `theirs`.
- `unresolved` lists files still waiting for `takewhale add <path>`.
- `staged[].kind` is `added` or `modified`.
- `summary.total_size` is `null` unless you also pass `-v`.
- `ignored` is always filled. `--ignored` only changes the human and porcelain output.

## How status stays fast

`status` compares each file's content hash with the saved one. To avoid reading every file each time, it keeps a cache in `.takewhale/stat-cache`. The cache holds each file's size, change times, file id and hash.

- A file is read again only when one of those values changed.
- A file changed less than 2 seconds before it was cached is always read again.
- For images, the media line reads only the file header.

Set `TAKEWHALE_STAT_CACHE=0` to hash every file every time. Do this on these drives:

- A network drive whose clock is 2 or more seconds behind yours.
- FAT and exFAT drives, which keep no change time, so the cache has one less check.

On Windows, a rewrite that keeps both size and modified time is not seen by the cache.

## Examples

### Normal check

```bash
takewhale status
```

### Short list

```bash
takewhale status -sb
```

```text
## main
 M textures/hero.psd
?? renders/shot_010.exr
```

The first letter is the staged state and the second is the state on disk: `A` added, `M` modified, `D` deleted, `??` not tracked. The short form leaves out the hints about a merge or rebase in progress; run plain `status` to see them.

### Check against the server

```bash
takewhale fetch
takewhale status -b
```

### Include ignored files

```bash
takewhale status --ignored
```

### For a script

```bash
takewhale status --porcelain
```

## Common errors

| Message | What to do |
|---|---|
| `Not a takewhale repository` | Run it inside a repository, or pass `-C <path>`. |
| `HEAD reference is invalid` | Run `takewhale fsck` to check the repository. |
| No ahead or behind counts | Run `takewhale fetch` first. |

## See also

- [takewhale add](./add.md): stage files
- [takewhale commit](./commit.md): save a version
- [takewhale diff](./diff.md): see what changed inside files
- [takewhale fetch](./fetch.md): update tracking refs
