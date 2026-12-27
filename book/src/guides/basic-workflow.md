# Basic Workflow

This page shows the everyday loop: change files, include them, save a version, and share it.
Use it once Takewhale is installed. For install steps, see the [Quickstart Guide](../quickstart.md).

## The loop in one picture

The diagram shows the four steps you repeat all day.

```mermaid
flowchart LR
    A[Change files] --> B["Include (add)"]
    B --> C["Save version (commit)"]
    C --> D["Share (push)"]
    D --> A
```

In the command line:

- `takewhale add` **includes** a file in the next version.
- `takewhale commit` **saves** a version of every included file.
- `takewhale push` **shares** your saved versions with a server.

## Set your name once

Takewhale records a name and email on every version you save.
Set them once for your user account:

```bash
takewhale config set --global author.name "Your Name"
takewhale config set --global author.email you@example.com
```

Without them, `commit` stops and tells you how to set them.

> **Tip:** Leave out `--global` to set a name for one repository only.

## Save your first version

1. Make a new repository and go into it.

   ```bash
   takewhale init my-project
   cd my-project
   ```

2. Add or change a file.

   ```bash
   echo "Hello" > greeting.txt
   ```

3. Include the file.

   ```bash
   takewhale add greeting.txt
   ```

4. Check what is included.

   ```bash
   takewhale status
   ```

5. Save a version with a short message.

   ```bash
   takewhale commit -m "Add greeting file"
   ```

6. See your saved versions.

   ```bash
   takewhale log --oneline
   ```

## Include many files at once

| Command | What it does |
|---|---|
| `takewhale add --all` | Includes every new, changed and deleted file |
| `takewhale add -u` | Includes changed and deleted files you already track, but no new files |
| `takewhale add --dry-run <files>` | Shows what would be included, without doing it |
| `takewhale commit -a -m "…"` | Includes changed and deleted tracked files, then saves. New files are not included |

## Undo before you save

- To take a file out of the next version, run `takewhale reset <file>`.
  Your edits to the file stay.
- To throw away your edits to a file, run `takewhale restore -- <file>`.
  It asks first.

> **Warning:** `restore` throws away unsaved edits for good. Takewhale has no copy of them.

## Next steps

- Share your work: [Working with Remote Repositories](./remote-repos.md).
- Work on side lines of work: [Branching Strategies](./branching-strategies.md).
