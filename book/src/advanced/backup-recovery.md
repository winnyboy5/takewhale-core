# Backup and Recovery

This page shows how to back up a Takewhale repository and get it back after a failure.
Read it before you trust a repository with important work.

## What to back up

Everything Takewhale stores lives in the `.takewhale/` folder at the top of your repository.

```text
.takewhale/
├── objects/       stored file data, versions and chunk lists
├── refs/          branches, tags and remote branches
├── logs/          reflog: where each branch has pointed
├── HEAD           the branch you are on
├── index          what is included in the next version
├── config.toml    repository settings
└── stats/         records of past push, fetch and switch runs
```

- `objects/` holds all file content. It is the most important part.
- `refs/` and `logs/` are small, but you need them. `logs/` lets you bring back deleted branches.
- With a cloud storage backend, the file data lives in the bucket, not in `objects/`.
- A partial clone (`clone --partial`) does not hold every large file. Back up a full copy, or the server, instead.

> **Warning:** An encrypted repository needs its key. The master key is not stored in the repository. Keep the recovery code from `takewhale key init` somewhere safe and separate. Without the key and the code, nobody can read the data.

## Choose a backup method

The diagram shows three ways to keep a second copy.

```mermaid
flowchart LR
    R[Your repository] -- "push" --> S["Second server (best)"]
    R -- "tar archive" --> A[Archive file]
    R -- "rsync" --> B[Backup disk]
```

### Push to a second server (recommended)

A second remote always has your latest saved versions.

```bash
takewhale remote add backup http://backup-server.example.com:3000/my-project
takewhale push origin main
takewhale push backup main
```

To send every branch and tag:

```bash
takewhale push --all backup
takewhale push --tags backup
```

> **Tip:** A push only holds saved versions. Unsaved edits in your working folder are not backed up.

### Make an archive of the folder

```bash
tar czf takewhale-backup-$(date +%Y%m%d-%H%M%S).tar.gz .takewhale/
```

To run it every night at 02:00, add a cron line like this:

```bash
0 2 * * * tar czf /backups/takewhale-$(date +\%Y\%m\%d).tar.gz -C /path/to/repo .takewhale
```

Stop other Takewhale commands on the repository while the archive runs.

### Copy only what is new

Stored data never changes once written. So a copy tool only needs to send new files:

```bash
rsync -a .takewhale/ backup-host:/backup/my-project/.takewhale/
```

## Before a risky step

Check the repository and take a copy before a rebase, a big merge, or `gc`:

```bash
takewhale fsck
tar czf before-rebase.tar.gz .takewhale/
takewhale rebase main
```

## Get your work back

### Restore from an archive

1. Move the damaged folder out of the way.

   ```bash
   mv .takewhale .takewhale-damaged
   ```

2. Unpack the archive.

   ```bash
   tar xzf takewhale-backup-20260101-020000.tar.gz
   ```

3. Check it.

   ```bash
   takewhale fsck
   takewhale log --oneline -n 5
   ```

### Restore from a remote

If your copy is damaged but the server is fine, clone again:

```bash
takewhale clone http://media-server.example.com:3000/my-project my-project-restored
cd my-project-restored
takewhale fsck
```

### Repair damaged data

The diagram shows the repair steps in order.

```mermaid
flowchart LR
    A["fsck"] --> B{"Problems?"}
    B -- no --> OK[Done]
    B -- yes --> C["fsck --repair --dry-run"]
    C --> D["fsck --repair"]
    D --> E["fsck again"]
```

```bash
takewhale fsck
takewhale fsck --repair --dry-run
takewhale fsck --repair
takewhale fsck
```

`--repair` restores damaged data from your working files when it can, then tries the remote.
Damaged copies are moved to `.takewhale/quarantine`. `fsck` lists any files that can no longer be restored.

If the remote may have good data, you can also push with a check:

```bash
takewhale push --repair
```

This checks the server's copy and sends again anything the server reports as damaged.
It ends with an error if something cannot be repaired. Then run it on another computer that still has the files.

### Bring back a deleted branch

The reflog remembers where a branch pointed.

1. Find the last version of the branch.

   ```bash
   takewhale reflog
   ```

2. Make the branch again at that version.

   ```bash
   takewhale branch create recovered-branch <commit-id>
   ```

### Find lost versions

`takewhale fsck --lost-found` lists versions and data that nothing points to any more.
It only prints them. It writes nothing to disk.

```bash
takewhale fsck --lost-found
takewhale show <id>
takewhale branch create rescued <id>
```

Unused data stays until `takewhale gc` removes it. So look before you run `gc`.

## A simple recovery plan

1. Push to a second server, on a different machine or cloud account.
2. Archive `.takewhale/` every day and keep copies off-site.
3. Run `takewhale fsck` every week.
4. Test a restore every month.
5. Write down the steps for your team.
6. For encrypted repositories, store the recovery code apart from the backups.

## How big is a backup?

```bash
du -sh .takewhale/objects/
du -sh .takewhale/
```

With a cloud backend, the data is already in the bucket. Back up the bucket with your provider's own tools.
The local `refs/`, `logs/`, `HEAD` and `config.toml` are small.

## Related pages

- [takewhale fsck](../cli/fsck.md)
- [takewhale verify](../cli/verify.md)
- [takewhale gc](../cli/gc.md)
- [Storage Backend Configuration](../guides/storage-config.md)
