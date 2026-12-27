# Core commands

These commands save your work and show what changed.
You use them every day.

## The commands

- [init](./init.md): make a new repository.
- [config](./config.md): set your name, email and other settings.
- [add](./add.md): choose the files for the next version.
- [commit](./commit.md): save a version.
- [status](./status.md): see what changed since the last version.
- [ls-files](./ls-files.md): list every file with its status.
- [log](./log.md): see the history.
- [diff](./diff.md): see what changed between versions.
- [show](./show.md): see one version in detail.

## How a file becomes a version

This picture shows the path from a changed file to a saved version.

```mermaid
flowchart LR
    W["Working folder"] -- "add" --> S["Staging area"]
    S -- "commit" --> V["Saved version"]
    V -- "log, diff, show" --> L["History"]
```

## Save your first version

1. Make the repository.

   ```bash
   takewhale init my-project
   cd my-project
   ```

2. Tell Takewhale who you are. You do this once per computer.

   ```bash
   takewhale config set --global author.name "Your Name"
   takewhale config set --global author.email you@example.com
   ```

3. Put a file in the folder, then choose it.

   ```bash
   takewhale add hero.psd
   ```

4. Save the version.

   ```bash
   takewhale commit -m "Add hero artwork"
   ```

5. Check the result.

   ```bash
   takewhale status
   takewhale log --oneline
   ```
