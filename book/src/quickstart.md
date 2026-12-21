# Quickstart

This page walks you through your first session with Takewhale. You set your name, save a file, and push it to a server. It takes about ten minutes.

You need the `takewhale` and `takewhale-server` programs. If you do not have them yet, see [Installation](./installation/README.md).

## The steps at a glance

This picture shows the order of the steps on this page.

```mermaid
flowchart LR
    A["Set your name"] --> B["Make a repository"]
    B --> C["Add files"]
    C --> D["Save a version"]
    D --> E["Check history"]
    E --> F["Push to a server"]
```

## 1. Check that Takewhale works

```bash
takewhale --version
```

You see:

```text
takewhale 0.9.0-rc.1
```

## 2. Set your name and email

Every saved version records who made it. Takewhale does not guess your name, so you set it once.

```bash
takewhale config set --global author.name "Your Name"
takewhale config set --global author.email you@example.com
```

`--global` saves them in `~/.takewhaleconfig`, so every repository on this computer uses them. This option is new in 0.9.

> **Tip:** Leave out `--global` inside a repository to set a name for that repository only.

If you skip this step, `takewhale commit` stops and tells you how to set your name.

## 3. Make a repository

A repository is a project folder that Takewhale tracks.

```bash
takewhale init my-project
cd my-project
```

Takewhale creates a hidden `.takewhale` folder inside `my-project`. That folder holds every saved version. The first branch is called `main`.

## 4. Add files

Make a file to work with. You can also copy your own media files into the folder.

```bash
echo "first draft" > notes.txt
takewhale add notes.txt
```

`add` marks the file to go into the next saved version. This is called staging. Use `takewhale add --all` to stage every change in the folder.

## 5. Check what is staged

```bash
takewhale status
```

You see `notes.txt` under "Changes to be committed".

## 6. Save a version

Saving a version is called a commit. Give it a short message that says what changed.

```bash
takewhale commit -m "Add notes"
```

## 7. Look at the history

```bash
takewhale log --oneline
```

You see one line for each saved version, newest first. The line starts with a short ID:

```text
0bf7098 Add notes
```

Your ID will be different. Run `takewhale log` without `--oneline` to see the author and date too.

## 8. Push to a server

A server lets your team share the repository. For this first try, you run a server on your own computer.

1. Open a second terminal, outside `my-project`. Make an empty repository for the server to hold:

   ```bash
   takewhale init --bare ./server-data/my-project
   ```

   The server only accepts pushes to a repository that already exists in its data folder.

2. In the same terminal, start the server:

   ```bash
   takewhale-server --data-dir ./server-data
   ```

   With no settings file, the server listens on `127.0.0.1:3000` with sign-in turned off. It warns you about both. That is fine for a test on one computer. Leave this terminal open.

3. Go back to your first terminal, inside `my-project`. Connect it to the server and push:

   ```bash
   takewhale remote add origin http://127.0.0.1:3000/my-project
   takewhale push -u origin main
   ```

   `origin` is the usual name for your main server. `-u` remembers it, so next time a plain `takewhale push` is enough.

You see "Push successful!".

> **Warning:** Do not run a server with sign-in turned off on a shared network. See [Working with Remote Repositories](./guides/remote-repos.md) and [Authentication](./reference/authentication.md) before you share a server with your team.

## 9. Get the repository on another computer

Anyone who can reach the server can now copy the repository:

```bash
takewhale clone http://127.0.0.1:3000/my-project my-project-copy
```

## What you learned

| Command | What it does |
|---------|--------------|
| `takewhale config set --global author.name "…"` | Sets your name for every repository |
| `takewhale init <folder>` | Makes a new repository |
| `takewhale add <file>` | Stages a file for the next version |
| `takewhale status` | Shows what changed and what is staged |
| `takewhale commit -m "…"` | Saves a version |
| `takewhale log --oneline` | Lists saved versions |
| `takewhale remote add origin <url>` | Connects a server |
| `takewhale push -u origin main` | Sends your versions to the server |
| `takewhale clone <url>` | Copies a repository from a server |

## Next steps

- [Basic Workflow](./guides/basic-workflow.md): daily work with branches, pull and merge.
- [Desktop App](./guides/desktop-app.md): the same work without a terminal.
- [Settings](./configuration.md): where settings live and how to change them.
- [Command Reference](./cli/README.md): every command and option.
- [Troubleshooting](./guides/troubleshooting.md): what to do when something goes wrong.
