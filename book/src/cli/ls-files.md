# takewhale ls-files

`ls-files` lists every file in your working folder, each with its status.
`status` lists only what changed. `ls-files` lists everything, so a file browser can show the whole folder.

## When to use it

- You want one list of all files, changed or not.
- You build a tool or script that shows the project's files.

## Usage

```bash
takewhale ls-files [OPTIONS] [PATHS]...
```

`PATHS` are files or folders inside the repository. Only files under them are listed. Leave them out to list everything.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--ignored` | Also list files that `.takewhaleignore` matches. | off |

The [global options](./README.md#options-every-command-takes) work too.

## How to read the list

Each line starts with a status letter, then a staged mark, then the path.

| First mark | Status |
|---|---|
| blank | `unchanged`: same as the last version. |
| `M` | `modified`: changed since the last version. |
| `N` | `new`: not in the last version. |
| `D` | `deleted`: in the last version, gone from disk. |
| `!` | `ignored`: matched by `.takewhaleignore`. Shown only with `--ignored`. |

The second mark is `*` when the staging area holds a change for that path.

`ls-files` uses the same rules as `status`. It never looks inside `.takewhale`.

## Examples

List every file:

```bash
takewhale ls-files
```

```text
   hero.psd
N  new.txt
M  notes.txt
```

List one folder, ignored files included:

```bash
takewhale ls-files --ignored assets/
```

## Machine output

`takewhale --machine ls-files` returns one JSON envelope:

```json
{"v":1,"ok":true,"data":{"files":[{"path":"notes.txt","status":"unchanged","staged":false,"size":12}]}}
```

Paths are sorted and use forward slashes. `size` is bytes on disk, or `null` for a deleted file.

## See also

- [status](./status.md): only what changed.
- [add](./add.md): stage files.
