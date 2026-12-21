# Introduction

Takewhale is version control for media and large files. You use it to save versions of images, video, audio, 3D files and other big files, and to share them with your team.

This book covers version 0.9.0-rc.1, a release candidate.

## What Takewhale does

Takewhale keeps every version of your files. You can go back to any saved version, work on branches, and share your work through a server.

It is a standalone tool. It is not built on Git, and it cannot read Git repositories. The commands still feel familiar if you know Git.

## How it fits together

This picture shows where your files go when you save and share them.

```mermaid
flowchart LR
    A["Your files"] -->|"add + commit"| B["Your repository<br/>(.takewhale folder)"]
    B -->|push| C["Takewhale server"]
    C --> D["Storage<br/>(disk or cloud)"]
    C -->|"pull or clone"| E["Your team"]
```

- **Your files** are the normal files in your project folder.
- **Your repository** is the `.takewhale` folder inside your project. It holds every saved version.
- **The server** is the `takewhale-server` program. Your team pushes to it and pulls from it.
- **Storage** is where the server keeps the data. It can be a local disk or a cloud bucket.

## Main features

- **Stores big files well.** Takewhale splits large files into chunks. It stores each chunk only once, even when many versions share it.
- **Compresses by file type.** It picks a compression method for each kind of file. Files that are already compressed, like JPEG or MP4, are stored as they are.
- **Full branching.** You can create, switch, merge and rebase branches. A protected branch cannot be deleted by accident.
- **File locks.** You can lock a file on the server, so nobody else changes it while you work.
- **Many storage choices.** The server can keep data on a local disk, Amazon S3, S3-compatible services such as MinIO (Backblaze B2 and DigitalOcean Spaces should work but are untested), Azure Blob Storage or Google Cloud Storage.
- **Encryption.** You can turn on encryption for a repository with `takewhale key init`. You must do this while the repository is still empty.
- **Desktop app.** A desktop app does the same work without a terminal. See [Desktop App](./guides/desktop-app.md).
- **Media details.** `takewhale media info` reads details from image, PSD, video, audio and 3D files.

> **Note:** Media-aware merging is not available yet. When two people change the same binary file, Takewhale finds the conflict. It cannot combine the two files for you. You pick which version to keep.

## Who it is for

Takewhale suits people who work with large files, for example:

- 3D and VFX artists
- game developers
- designers who work with PSD and other design files
- video and audio teams
- machine learning teams with large model files

## A short example

These commands set your name, make a repository and save one file.

```bash
takewhale config set --global author.name "Your Name"
takewhale config set --global author.email you@example.com
takewhale init my-project
cd my-project
echo "first draft" > notes.txt
takewhale add notes.txt
takewhale commit -m "Add notes"
takewhale log --oneline
```

The [Quickstart](./quickstart.md) explains each step. It also shows how to start a server and push your work to it.

## License

Takewhale is source available under the Business Source License 1.1 (BUSL-1.1). It is not open source in the OSI sense.

- You can read, change, fork and self-host the code.
- Evaluation, testing and other non-production use are free for everyone.
- Small organisations can use it in production for free. A small organisation has fewer than 10 people, under USD 250,000 yearly revenue and under USD 1 million of equity funding.
- Schools, non-profits and open-source projects also count as small organisations, under the terms in the license.
- Offering Takewhale to others as a hosted or managed service needs a commercial license.
- Each release changes to AGPL-3.0-or-later four years after it is published.

The [LICENSE](https://github.com/winnyboy5/takewhale-core/blob/main/LICENSE) file has the binding terms. [LICENSE-COMMERCIAL.md](https://github.com/winnyboy5/takewhale-core/blob/main/LICENSE-COMMERCIAL.md) explains what needs a commercial license.

## Where to go next

1. [Install Takewhale](./installation/README.md) on your computer.
2. Follow the [Quickstart](./quickstart.md) to save and share your first files.
3. Read [Settings](./configuration.md) to learn where settings live.
4. Look up any command in the [Command Reference](./cli/README.md).

## Get help

- Source code: [winnyboy5/takewhale-core](https://github.com/winnyboy5/takewhale-core)
- Report a problem: [GitHub Issues](https://github.com/winnyboy5/takewhale-core/issues)
