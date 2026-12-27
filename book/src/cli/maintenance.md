# Maintenance commands

These commands keep a repository healthy and small. Use them to check data, free space and see what happened to branches.

## Commands

| Command | Use it to |
|---|---|
| [gc](./gc.md) | Free space and pack old data tightly. |
| [fsck](./fsck.md) | Run a full check of the repository, with repair. |
| [verify](./verify.md) | Run a quick check, for example in CI. |
| [stats](./stats.md) | See storage use, versions, files and authors. |
| [reflog](./reflog.md) | See where branches pointed before, and get lost work back. |

## Which check should I run?

This picture helps you pick a command.

```mermaid
flowchart TD
    Q{"What do you need?"} -->|"Quick health check"| V["verify"]
    Q -->|"Full audit or repair"| F["fsck"]
    Q -->|"Free disk space"| G["gc"]
    Q -->|"Numbers about the repository"| S["stats"]
    Q -->|"Find lost work"| R["reflog"]
```

## A simple routine

```bash
# Now and then: free space and pack old versions
takewhale gc --repack

# Often, or in CI: quick check
takewhale verify --quick

# Before a release or after a disk problem: full check
takewhale fsck

# Any time: see the numbers
takewhale stats
```

Takewhale also cleans up by itself now and then, after `add`, `commit`, `pull` and `clone`. It only deletes data when its thresholds are passed. A manual `gc` waits about 10 seconds if another `gc` is running in the same repository, then fails with the code `gc_running`.
