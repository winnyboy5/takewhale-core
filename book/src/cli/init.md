# takewhale init

`init` makes a new, empty Takewhale repository in a folder.
You run it once, at the start of a project.

## When to use it

- You start a new project on your own computer.
- You seed an empty repository folder for a server.

If the project is already on a server, use [clone](./clone.md) instead.

## Usage

```bash
takewhale init [OPTIONS] [PATH]
```

`PATH` is the folder to use. Leave it out to use the current folder. Takewhale makes the folder if it does not exist.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--initial-branch <BRANCH>` | Name of the first branch. | `main` |
| `--bare` | Kept for familiarity. It makes the same layout as a plain `init`. | off |
| `-q`, `--quiet` | Print less. | off |
| `-v`, `--verbose` | Print more. | off |

The [global options](./README.md#options-every-command-takes) work too.

## Examples

Make a repository in the current folder:

```bash
takewhale init
```

```text
🎬 Initializing Takewhale repository in /home/sam/my-project
✅ Initialized empty Takewhale repository in /home/sam/my-project/.takewhale
  Initial branch: main
  At-rest encryption: off. `takewhale key init` enables it, and only while the repository is empty
```

Make a repository in a new folder:

```bash
takewhale init my-project
```

Start on a branch called `develop`:

```bash
takewhale init --initial-branch develop
```

> **Tip:** Want at-rest encryption? Run `takewhale key init` straight after `init`, before your first `add`. See [key](./key.md).

## What init creates

This picture shows the folders `init` makes inside your project.

```mermaid
flowchart TD
    P["Your project folder"] --> T[".takewhale"]
    T --> C["config.toml"]
    T --> H["HEAD"]
    T --> O["objects"]
    T --> R["refs: heads, tags, remotes"]
```

- `config.toml` holds the repository settings.
- `HEAD` names the branch you are on.
- `objects/` stores your saved data.
- `refs/` holds branches, tags and remote branches.

The staging area file (`index`) appears after your first `add`.

## The config file

A new `config.toml` looks like this. The seed, namespace and id differ for each repository.

```toml
cdc_seed = 4722926395271223462
repo_namespace = "my-project"
layout_version = 2
repo_id = "a57b696b9271814d"
config_version = 4

[storage]
backend = "filesystem"
base_path = ".takewhale/objects"
create_dirs = true
sync = false
file_permissions = "0644"

[performance]

[author]

[remotes]

[branches]

[protected_branches]

[custom]
```

`base_path` is relative, so a copied or moved repository finds its own objects.
Change settings with [config](./config.md) rather than by hand.

## Common errors

| Message | What to do |
|---|---|
| `Repository already initialized at <path>` | The folder is already a repository. Use it as it is, or pick another folder. |

## See also

- [config](./config.md): set your name and email.
- [add](./add.md) and [commit](./commit.md): save your first version.
- [Configuration reference](../reference/config.md)
