# takewhale download

`download` gets one file from a server by its path.
With a full URL it works without any local repository, which suits scripts and CI.

## When to use it

- A build script needs one asset, not the whole project.
- You want one file from a server without cloning.
- Inside a repository, you want a file from `origin` at a given branch or tag.

## Usage

```bash
takewhale download [OPTIONS] <REMOTE_PATH>
```

`REMOTE_PATH` is either:

- a full URL, `http(s)://host[:port]/<repo>/<path>`. The first part after the host is the repository name. The rest is the file path inside it.
- a path inside the repository, when you run it in a Takewhale repository. It uses the `origin` remote.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--ref <REF>` | Branch, tag or version id to take the file from. | the server's `main`, else `master`, else its first branch |
| `-o`, `--output <PATH>` | Where to write the file. | the file's name, in the current folder |
| `--force` | Replace the output file if it already exists. | off |
| `-q`, `--quiet` | Print less. | off |
| `-v`, `--verbose` | Print more. | off |

The [global options](./README.md#options-every-command-takes) work too.

## How download finds the file

This picture shows the two ways `download` finds the server.

```mermaid
flowchart LR
    A["download PATH"] --> U{"Full URL?"}
    U -- yes --> S["Use that server and repository"]
    U -- no --> O["Use origin of this repository"]
    S --> F["Stream the file to disk"]
    O --> F
```

`download` asks for one file. It does not clone or fetch. A progress bar shows bytes, speed and time left.

## Examples

Get a file by full URL, with no repository:

```bash
takewhale download http://server:3000/my-project/assets/logo.png
```

```text
✅ Downloaded 'assets/logo.png' (2145839 bytes) to logo.png
```

Get it at a tag:

```bash
takewhale download http://server:3000/my-project/assets/logo.png --ref v1.0
```

Write it somewhere else:

```bash
takewhale download http://server:3000/my-project/assets/logo.png -o /tmp/logo.png
```

Inside a repository, from `origin`:

```bash
takewhale download assets/logo.png
```

## Existing files

`download` does not replace a file that is already there. Add `--force` to replace it, or `-o` to write somewhere else.

The bytes go to a temporary file beside the target first. If the download fails, the old file stays as it was.

## Logins and safety

Inside a repository with a repository path, `download` uses your login like `fetch` does: `TAKEWHALE_TOKEN` or `TAKEWHALE_API_KEY`, then the remote's config, then the OS keychain.

With a full URL, Takewhale sends a login only when the URL's host matches one of your repository's remotes. It never sends `TAKEWHALE_TOKEN` or `TAKEWHALE_API_KEY` to any other host. It prints a notice when it holds a login back.

A path that holds `..` or a backslash is refused before anything is sent.

## Common errors

| Message | What to do |
|---|---|
| `Remote 'origin' not found in configuration` | Add `origin`, or use a full URL. |
| `'<file>' already exists` | Add `--force` to replace it, or `-o` to write elsewhere. |
| `Empty remote file path` | Give the file's path. |
| `Remote file path must not contain '..'` | Give the plain path inside the repository. |
| `Remote file path must not contain backslashes` | Use `/` between folders. |
| A not-found error | Check the path and `--ref`. |

## See also

- [clone](./clone.md): copy the whole repository.
- [pull](./pull.md): get new versions into a repository.
