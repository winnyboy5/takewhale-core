# takewhale show

`show` prints the details of one version: who saved it, when, the message and which files changed. It can also print a file as it was in an old version.

## When to use it

- You want to see what one version changed.
- You want the list of every file in a version.
- You want to get a file out of an old version without changing your working files.

## Usage

```bash
takewhale show [OPTIONS] [OBJECT]
takewhale show [--output <FILE>] <REV>:<PATH>
```

- `OBJECT` is a version id (full or short), a branch, a tag, `HEAD`, `HEAD~N` or `HEAD^`. The default is `HEAD`.
- `<REV>:<PATH>` means "this file, as it was in this version". For example `HEAD~2:art/hero.psd`.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--tree` | With a version: list every file in it as `<size>` then a tab then `<path>`, sorted by path. Not with `<REV>:<PATH>`. | Off |
| `--output <FILE>` | With `<REV>:<PATH>`: write the file to FILE instead of the screen. Required with `--machine`. | Screen |
| `-v`, `--verbose` | Also print the tree id and the parent ids. | Off |
| `-q`, `--quiet` | Print nothing. | Off |

## What the output shows

For a version, `show` prints:

1. `commit` and the full id.
2. `Author:` with name and email.
3. `Date:` and then the message.
4. A line `---`, then one line per changed file: `new file`, `modified` or `deleted`.
5. A summary: `<n> file(s) changed, <a> added, <m> modified, <d> deleted`.

For an annotated tag it prints the tag, its message and its tagger first.

## Examples

### Show the latest version

```bash
takewhale show
```

### Show an older version

```bash
takewhale show HEAD~1
```

### Show the tip of a branch

```bash
takewhale show feature/new-assets
```

### List every file in a version

```bash
takewhale show --tree HEAD
```

### Save an old copy of a file

```bash
takewhale show --output hero-old.psd HEAD~2:art/hero.psd
```

Your working copy of `art/hero.psd` does not change.

## About version ids

Takewhale names every object by its BLAKE3 hash. A full id is 64 hex characters. A short form of 7 or more characters works wherever an id is expected.

## Common errors

| Message | What to do |
|---|---|
| `Cannot resolve object: <name>` | Check the name with `takewhale log` or `takewhale tag list`. |
| `--output requires <rev>:<path>` | Use the `<REV>:<PATH>` form with `--output`. |
| `--tree takes a commit, not <rev>:<path>` | Give a version, not a file path. |

## See also

- [takewhale log](./log.md): list versions
- [takewhale diff](./diff.md): compare versions
- [takewhale media](./media.md): details of a media file
