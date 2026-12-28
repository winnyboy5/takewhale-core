# takewhale clone

`clone` copies a repository from a server, or from a folder on your computer, into a new folder.
It sets up a remote called `origin` that points back to the source.

## When to use it

- You join a project that is already on a server.
- You want a second copy of a local repository.
- You want only part of a big project: use `--partial` or `--sparse`.

## Usage

```bash
takewhale clone [OPTIONS] <URL> [DIRECTORY]
```

- `URL` is an `http://` or `https://` server URL, or the path to a local Takewhale repository.
- `DIRECTORY` is the new folder. It defaults to the repository name from the URL. It must not exist, or must be empty.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `-b`, `--branch <BRANCH>` | Check out this branch. | `main` |
| `--partial` | Leave large files on the server. Each one downloads the first time a command needs it. Needs a server URL. | off |
| `--sparse <DIR>` | Check out only these folders. Repeat the flag or separate with commas: `--sparse shots,props`. | whole project |
| `-q`, `--quiet` | Print less. | off |
| `-v`, `--verbose` | Print more. | off |

The [global options](./README.md#options-every-command-takes) work too.

## What clone does

This picture shows the steps of a clone from a server.

```mermaid
flowchart LR
    C["clone URL"] --> S["Connect to server"]
    S --> D["Download history<br/>of one branch"]
    D --> L["List other branches,<br/>not downloaded"]
    L --> W["Write files<br/>to your folder"]
```

- A clone downloads one branch: `main`, or the one you name with `-b`.
- Other branches are listed but stay on the server. `takewhale branch switch <branch>` downloads one when you need it.
- If the server holds an encryption key for the repository, the clone takes it first, so an encrypted repository just works.

## Examples

Clone a project:

```bash
takewhale clone http://server:3000/my-project
```

```text
📦 Cloning into 'my-project'...
ℹ 2 other branch(es) available: feature, look-dev
  Use 'takewhale branch switch <branch>' to download and open one

✅ Cloned into 'my-project'
```

Clone into a folder of your choice:

```bash
takewhale clone http://server:3000/my-project my-copy
```

Clone a different branch:

```bash
takewhale clone -b production http://server:3000/my-project
```

Copy a local repository:

```bash
takewhale clone /work/my-project my-copy
```

## Partial and sparse clones

A partial clone keeps one version of each large file on your disk, not all of them. A sparse clone writes only some folders. Use both for the smallest copy.

```bash
takewhale clone --partial http://server:3000/my-project
takewhale clone --partial --sparse shots/seq010 http://server:3000/my-project
```

With `--partial`:

- Older versions of large files download from `origin` when a command reads them, so those commands need the server.
- `fetch` and `pull` from `origin` leave new large files on the server too. Other remotes send everything.
- `push` works only to `origin`. It never downloads old versions to push.
- `fsck` and `verify` count large files not downloaded yet. These are not errors.
- With `--sparse`, large files outside your folders never download.

## Resume a stopped clone

If a clone stops part way, run the same command again with the same URL and branch. Takewhale picks up where it stopped and skips data it already has.

A partial clone resumes too: keep `--partial` in the command. Large files it leaves out stay on the server. One exception: after `gc` on the server, a large file stored there as a difference downloads during the resume. That can cover many old versions.

## Common errors

| Message | What to do |
|---|---|
| `Destination path '<dir>' already exists and is not an empty folder` | Pick another folder, or empty it. |
| `Destination path '<dir>' holds an interrupted clone of a DIFFERENT source` | Remove the folder, or rerun with the same URL and branch. |
| `unsupported remote URL '<url>'` | Use an `http://` or `https://` URL, or a folder that holds `.takewhale`. |
| `--partial needs a server URL: a clone from a local path copies every object` | Drop `--partial`, or clone from the server. |
| `this server cannot leave large files out of a clone; clone again without --partial` | The server is too old for partial clones. Drop `--partial`. |
| `'<dir>' is a partial clone, so it lacks large files; clone from its server instead` | Clone from the server URL. |
| `--partial needs a URL without spaces; encode them as %20` | Write each space in the URL as `%20`. |

## See also

- [remote](./remote.md): manage remotes.
- [fetch](./fetch.md) and [pull](./pull.md): get new versions later.
- [sparse-checkout](./sparse-checkout.md): change which folders you keep.
- [auth](./auth.md): log in before cloning from a server that needs it.
