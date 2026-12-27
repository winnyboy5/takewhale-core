# Local Folder Backend

The local backend keeps your data in a folder on a disk. It is the default, so a new repository uses it with no setup.

Pick it when you work alone, when you try Takewhale out, or for a server that keeps its data on its own disk.

## Minimal config

`takewhale init` writes this for you:

```toml
[storage]
backend = "filesystem"
base_path = ".takewhale/objects"
```

## Settings

| Setting | What it does | Default |
|---------|--------------|---------|
| `base_path` | The folder for your data. A relative path starts at the repository folder | `./data`, which means the `.takewhale` folder. `init` writes `.takewhale/objects` |
| `create_dirs` | Accepted and checked. The current code always creates a missing folder | `true` |
| `sync` | Accepted and checked. The current code always waits for the disk after each write | `false` |
| `file_permissions` | Accepted and checked. It must be an octal code such as `"0644"`. The current code does not apply it | `"0644"` |

A relative `base_path` keeps the data inside the repository. If you copy or move the repository folder, the data moves with it.

## Check that it works

1. Make a repository and save a version:

   ```bash
   takewhale init my-project
   cd my-project
   echo "hello" > note.txt
   takewhale add note.txt
   takewhale commit -m "First version" --author "Your Name <you@example.com>"
   ```

   You can leave out `--author` once you have set `author.name` and `author.email` with `takewhale config set --global`.

2. Check the saved data:

   ```bash
   takewhale verify
   ```

## Common errors

| What you see | What to do |
|--------------|------------|
| `storage.base_path` is missing | Set `base_path` to a folder path |
| `storage.file_permissions` must be valid octal | Use an octal code such as `"0644"` |
| The path exists but is not a folder | Point `base_path` at a folder, not a file |
