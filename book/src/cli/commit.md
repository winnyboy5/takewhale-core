# takewhale commit

`commit` saves the staged files as a new version on your current branch.
Each version records the files, your name and email, the time and a message.

## When to use it

- You staged files with `add` and want to save them.
- You want to save every change to tracked files in one step (`-a`).

## Usage

```bash
takewhale commit [OPTIONS]
```

## Flags

| Flag | What it does | Default |
|---|---|---|
| `-m`, `--message <MESSAGE>` | The message for this version. | none |
| `-F`, `--file <FILE>` | Read the message from a file. | none |
| `-e`, `--edit` | Write the message in your text editor. | off |
| `-a`, `--all` | First stage changed and deleted tracked files. New files are not added. | off |
| `--include [<PATHS>...]` | First stage these paths. | none |
| `--author <NAME <EMAIL>>` | Save the version under this name and email, as `"Name <email>"`. | your configured identity |
| `--date <DATE>` | Use this date, in RFC 3339 form such as `2026-01-15T10:30:00Z`. | now |
| `--allow-empty` | Save a version even with nothing staged. | off |
| `-s`, `--signoff` | Add a `Signed-off-by: Name <email>` line, once. | off |
| `--dry-run` | Check what would be saved. Saves nothing. | off |
| `-q`, `--quiet` | Print less. | off |
| `-v`, `--verbose` | Also print the message and author. | off |

The [global options](./README.md#options-every-command-takes) work too.

### Where the message comes from

1. `-m` wins.
2. Then `-F`.
3. Then `-e`, or no message flag in a terminal, opens your editor.

The editor is `$VISUAL`, then `$EDITOR`, else Notepad on Windows and `vi` elsewhere. The value may hold arguments, such as `code -w`. On Windows, write `code.cmd -w`.

With no message flag and no terminal, `commit` cannot ask, so give `-m` or `-F`.

## Before your first commit

Takewhale needs your name and email. It never guesses them, because a saved version's author cannot be changed later.

```bash
takewhale config set --global author.name "Sam Lee"
takewhale config set --global author.email sam@example.com
```

See [config](./config.md#which-name-wins) for the order Takewhale checks.

## Examples

Save staged files:

```bash
takewhale commit -m "Add hero artwork"
```

```text
🔄 Creating commit...
✅ Created commit 0ca0dbe1644956e3bd21aaca1f37365f09f69341e67fc73a35f49c2458cad629
```

Stage changed tracked files and save in one step:

```bash
takewhale commit -am "Update texture maps"
```

Read a long message from a file:

```bash
takewhale commit -F message.txt
```

Save under someone else's name:

```bash
takewhale commit -m "Apply design notes" --author "Ana Ruiz <ana@example.com>"
```

Save a version with no changes:

```bash
takewhale commit --allow-empty -m "Mark review point"
```

## Squash merges

After a squash merge, a plain `commit` with no `-m` or `-F` uses the saved merge message. It does not open an editor. Add `-e` to edit it.

## When commit refuses

`commit` stops when another operation owns the branch. The message names the next command.

| Situation | Next command |
|---|---|
| A merge is stopped | `takewhale merge --continue` or `--abort` |
| A rebase is stopped | `takewhale rebase --continue` or `--abort` |
| A cherry-pick is stopped | `takewhale cherry-pick --continue` or `--abort` |
| A revert is stopped | `takewhale revert --continue` or `--abort` |
| A bisect is running | `takewhale bisect reset` |

## Common errors

| Message | What to do |
|---|---|
| `nothing to commit` | Stage files with `add` first, or use `--allow-empty`. |
| `cannot commit: author identity is not configured.` | Set your name and email (see above), set `TAKEWHALE_AUTHOR_NAME` and `TAKEWHALE_AUTHOR_EMAIL`, or pass `--author`. With `--machine` the error code is `author_missing`. |
| `--author must be "Name <email>"` | Write the author as `"Your Name <you@example.com>"`. |
| `A <operation> is in progress. Finish it first: …` | Run one of the two commands it names. |
| `Editor exited with an error, aborting commit` | Fix or change your editor, or use `-m`. |

## See also

- [add](./add.md): stage files.
- [status](./status.md): see what is staged.
- [log](./log.md): see saved versions.
- [config](./config.md): set your name and email.
