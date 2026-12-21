# takewhale log

`log` shows the history of saved versions, newest first.
You can filter it by count, date, author, message, branch or file.

## When to use it

- You want to see what was saved, by whom and when.
- You need a version id for `diff`, `reset`, `cherry-pick` or `bisect`.
- You want to see what one branch has that another does not.

## Usage

```bash
takewhale log [OPTIONS] [REVISION] [PATHS]...
```

`REVISION` is where the history starts: a branch, tag, version id or `HEAD~N`. It defaults to `HEAD`. It can also be a range (see below).

`PATHS` keep only versions that touched those files. Give a revision first, for example `takewhale log HEAD hero.psd`.

> **Warning:** `takewhale log -- hero.psd` does not work. Takewhale reads the file name as a revision and fails. Write `takewhale log HEAD hero.psd` instead.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `-n`, `--max-count <NUM>` | Show at most this many versions. `-5` works as a shortcut. | all |
| `--skip <NUM>` | Skip this many versions first. | 0 |
| `--oneline` | One line per version: short id and subject. | off |
| `--graph` | Draw the branch lines beside each version. | off |
| `--stat` | List the files each version changed. | off |
| `--author <PATTERN>` | Only versions whose author name or email contains this text. | all |
| `--grep <PATTERN>` | Only versions whose message contains this text. | all |
| `--since <DATE>` | Only versions on or after this date. | none |
| `--until <DATE>` | Only versions on or before this date. | none |
| `--format <TMPL>` | Print each version with a template (see below). | full layout |
| `--all` | Start from every branch. | off |
| `-v`, `--verbose` | Print more. | off |
| `-q`, `--quiet` | Print less. | off |

The [global options](./README.md#options-every-command-takes) work too.

- `--author` and `--grep` match exact text. Upper and lower case count.
- `--since` and `--until` take `YYYY-MM-DD` or an RFC 3339 time such as `2026-01-31T14:30:00Z`. Words like "2 weeks ago" are not accepted.

## Template placeholders

| Placeholder | Shows |
|---|---|
| `%H` | Full version id (64 hex characters). |
| `%h` | Short id (7 characters). |
| `%s` | Subject: the first line of the message. |
| `%an`, `%aN` | Author name. |
| `%ae` | Author email. |
| `%ad` | Author date. |
| `%n` | A new line. |
| `%%` | A `%` sign. |

## Examples

Full history:

```bash
takewhale log
```

```text
commit a1ee6322add3e06faf422888889efd61e32ba1e85e05b2cc6c2944551683723c
Author: Sam Lee <sam@example.com>
Date:   2026-12-20 23:14:20.751128071 UTC

    Edit notes
```

One line each:

```bash
takewhale log --oneline
```

```text
a1ee632 Edit notes
0ca0dbe Add hero
```

The last 3 versions:

```bash
takewhale log -n 3
```

Your own template:

```bash
takewhale log --format="%h - %an : %s"
```

```text
a1ee632 - Sam Lee : Edit notes
0ca0dbe - Sam Lee : Add hero
```

Files changed in the last version:

```bash
takewhale log --stat -n 1
```

```text
 notes.txt | modified
 1 file(s) changed, 0 added, 1 modified, 0 deleted
```

Versions that touched one file:

```bash
takewhale log --oneline HEAD hero.psd
```

Versions in a date range:

```bash
takewhale log --since 2026-01-01 --until 2026-12-31
```

Every branch, as a graph:

```bash
takewhale log --all --graph --oneline
```

## Compare two branches with a range

A range picks versions by which branch has them.

```mermaid
gitGraph
    commit id: "A"
    branch feature
    checkout feature
    commit id: "F1"
    commit id: "F2"
    checkout main
    commit id: "M1"
```

- `main..feature` shows what `feature` has that `main` does not: `F1` and `F2`.
- `main...feature` shows what either side has that the other does not: `F1`, `F2` and `M1`.
- An empty side means `HEAD`, as in `..feature` or `main..`.

```bash
takewhale log --oneline main..feature
takewhale log --oneline main...feature
```

`--all` cannot be used with a range. Takewhale stops and asks you to drop one of them.

## Common errors

| Message | What to do |
|---|---|
| `Invalid revision: <word>` | `log` read your word as a revision. Check the name. For a file, put a revision first: `takewhale log HEAD <file>`. |
| `--since: could not parse "<text>" as a date` | Use `YYYY-MM-DD` or an RFC 3339 time. |
| `No commits to show` | No version matched your filters. Check case in `--grep` and `--author`. |

## See also

- [show](./show.md): see one version in detail.
- [diff](./diff.md): compare versions.
- [reflog](./reflog.md): where branches pointed before.
