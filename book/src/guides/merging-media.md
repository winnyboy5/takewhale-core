# Merging Media Files

This page explains what happens when two branches change the same media file.
Read it before you merge branches that both touched images, video, audio or 3D files.

## Media files are never mixed together

Takewhale cannot blend two versions of a binary file into one.
When both branches changed the same binary file, the merge stops with a **conflict**.
A conflict is a file that needs you to choose what the result should be.

Takewhale then:

1. Writes one side into your working folder, so the file still opens. This is the version on your current branch.
2. Lists the file as a conflict.
3. Waits for you to finish the merge.

Text files are different. Takewhale writes conflict markers into them, like other version control tools.

## Resolve a media conflict

The diagram shows the steps to finish a merge that stopped on a media file.

```mermaid
flowchart LR
    A["merge stops"] --> B["Make the file you want"]
    B --> C["Include it (add)"]
    C --> D["merge --continue"]
    A --> E["merge --abort"]
```

1. Start the merge.

   ```bash
   takewhale merge feature-branch
   ```

2. Read the list of conflicts it prints.
3. Make the file you want. Open it in your editing tool, or copy in the other side's file.
4. Include the finished file.

   ```bash
   takewhale add art/poster.psd
   ```

5. Finish the merge.

   ```bash
   takewhale merge --continue
   ```

To give up and go back to how things were, run `takewhale merge --abort`.

## Get the other branch's copy of a file

You can write the other branch's version of a file to a new place and compare the two.

```bash
takewhale show feature-branch:art/poster.psd --output poster-theirs.psd
```

## Pick one side for every conflict

The `--strategy` option (`-s`) decides what happens to files that both branches changed.

| Strategy | What it does |
|---|---|
| `recursive` | Default. Merges what it can and stops on conflicts |
| `ours` | Keeps your current branch's version of each conflicting file |
| `theirs` | Keeps the other branch's version of each conflicting file |

```bash
takewhale merge -s theirs feature-branch
```

## Avoid media conflicts

The best fix is to stop two people editing the same file at once.

- Lock a file before you edit it: `takewhale lock create <file>`. See [Branching Strategies](./branching-strategies.md#lock-binary-files-before-you-edit-them).
- Keep branches short, so less changes on both sides.

## Look inside media files

`takewhale media info` shows facts about a media file, such as size, layers or streams.
This helps you check which version you have.

```bash
takewhale media info art/poster.psd
```

For how media parsing works, see [Media-Aware Merging](../architecture/media-merging.md).
