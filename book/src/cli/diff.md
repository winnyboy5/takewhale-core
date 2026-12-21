# takewhale diff

`diff` shows which files changed between two states of your project.
For text files it can also show the changed lines.

## When to use it

- You want to see what you changed before you save.
- You want to see what is staged.
- You want to compare two saved versions.

## Usage

```bash
takewhale diff [OPTIONS] [REVISION1] [REVISION2] [-- <PATHS>...]
```

A revision is a branch, a tag, a version id (short ids work) or `HEAD~N`.

## What each form compares

This picture shows what each form of `diff` compares.

```mermaid
flowchart LR
    W["Working folder"] -- "diff" --> H["Last version (HEAD)"]
    S["Staging area"] -- "diff --cached" --> H
    A["Version A"] -- "diff A B" --> B["Version B"]
```

| You type | It compares |
|---|---|
| `takewhale diff` | Your working folder with the last version (`HEAD`). |
| `takewhale diff --cached` | The staging area with `HEAD`. |
| `takewhale diff A B` | Version `A` with version `B`. |
| `takewhale diff A` | Version `A` with `HEAD`. |

> **Warning:** `diff HEAD` compares `HEAD` with itself, so it shows no changes. To see unsaved work, run plain `takewhale diff`.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--cached` | Compare the staging area with `HEAD`. | off |
| `--stat` | Add a summary count of added, modified and deleted files. | off |
| `--summary` | Same summary count as `--stat`, when you compare two versions. | off |
| `-p`, `--patch` | Also show changed lines of text files. Binary and large files show sizes only. | off |
| `-q`, `--quiet` | Print nothing. Exit status is 0 with or without changes. | off |
| `-v`, `--verbose` | Print more. | off |
| `-- <PATHS>...` | Only show these files or folders. | all |

The [global options](./README.md#options-every-command-takes) work too.

`-p` shows lines only for a file that is not stored in chunks, is at most 8 MiB on each side, has no NUL byte and is valid UTF-8. Every other file is listed with its sizes.

## Examples

See unsaved changes:

```bash
takewhale diff
```

```text
📊 Diff: working tree vs HEAD (0ca0dbe)

  modified: notes.txt
```

See staged changes:

```bash
takewhale diff --cached
```

Compare the last two versions, with changed lines:

```bash
takewhale diff -p HEAD~1 HEAD
```

```text
📊 Comparing commits:
  From: 0ca0dbe… (Add hero)
  To:   a1ee632… (Edit notes)

  modified: notes.txt

--- a/notes.txt
+++ b/notes.txt
@@ -1,1 +1,2 @@
 hello
+world
```

Add a summary count:

```bash
takewhale diff --stat HEAD~1 HEAD
```

```text
Summary: 1 file(s) changed: 0 added, 1 modified, 0 deleted
```

Only look at one folder:

```bash
takewhale diff HEAD~1 HEAD -- assets/
```

## Common errors

| Message | What to do |
|---|---|
| `Cannot resolve from revision: <rev>` | Check the branch, tag or id. `takewhale log --oneline` lists ids. |
| `No commits yet` | Save a first version before comparing versions. |
| `No changes between commits` | The two versions hold the same files. For unsaved work, run plain `diff`. |

## See also

- [status](./status.md): a quick list of changed files.
- [log](./log.md): find version ids.
- [show](./show.md): see one version.
