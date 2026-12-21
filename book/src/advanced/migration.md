# Moving Files into Takewhale

This page shows how to bring existing media into a new Takewhale repository.
Use it when your files live in Git LFS, in a Git repository, or in plain folders.

Takewhale has no import command.
You copy in the current files, include them, and save a first version.
Older history from another tool does not come across.

## The steps in one picture

The diagram shows the steps every move follows.

```mermaid
flowchart LR
    A["Get the files<br/>on disk"] --> B["takewhale init"]
    B --> C["takewhale add"]
    C --> D["takewhale commit"]
    D --> E["takewhale push"]
    E --> F["Check with<br/>fsck and stats"]
```

## Before you start

Set your name once, or `commit` stops with an error:

```bash
takewhale config set --global author.name "Your Name"
takewhale config set --global author.email you@example.com
```

## From Git LFS

1. Download every Git LFS file into your working folder.

   ```bash
   git lfs pull
   ```

2. Make a Takewhale repository in the same folder.

   ```bash
   takewhale init
   ```

3. Tell Takewhale to skip the Git folder and your code.
   Takewhale does not skip `.git/` by itself.

   ```bash
   printf '.git/\nsrc/\n' > .takewhaleignore
   ```

   Change `src/` to the folders that Git should keep.

4. Include every file that is left.

   ```bash
   takewhale add --all
   ```

5. Save the first version.

   ```bash
   takewhale commit -m "Import from Git LFS"
   ```

6. Add your server and push.

   ```bash
   takewhale remote add origin https://media-server.example.com/my-project
   takewhale push -u origin main
   ```

7. In Git, stop tracking the media files.
   Remove their lines from `.gitattributes`.

After the move, Git keeps your code and Takewhale keeps your media:

```
project/
├── .git/              Git, for code
├── .takewhale/        Takewhale, for media
├── .takewhaleignore   lists .git/ and the code folders
├── src/               kept by Git
└── assets/            kept by Takewhale
```

## From a Git repository with large files

1. Find the large files in the current version.
   This lists files over 10 MiB:

   ```bash
   find . -path ./.git -prune -o -type f -size +10M -print
   ```

2. Copy them to a new folder.

   ```bash
   mkdir ../media
   cp -r assets ../media/
   ```

3. Make the Takewhale repository there and save.

   ```bash
   cd ../media
   takewhale init
   takewhale add --all
   takewhale commit -m "Import from Git"
   ```

Removing the large files from Git's own history is a separate Git task.
Takewhale does not do it.

## From plain folders

```bash
cd /path/to/media
takewhale init
takewhale add --all
takewhale commit -m "First import"
```

For a very large collection, save one folder at a time.
Each version stays small, and a stop halfway loses less work.

```bash
for dir in */; do
  takewhale add "$dir"
  takewhale commit -m "Import $dir"
done
```

> **Tip:** `takewhale add` uses one worker per CPU core, up to 8.
> Set `--jobs` to change it, for example `takewhale add --jobs 4 --all`.

## Check the result

```bash
takewhale fsck
takewhale stats
```

- `fsck` checks that every stored object is intact.
- `stats` shows how much space your repository uses.

For a deeper check of every version:

```bash
takewhale verify --checksums
takewhale verify --detailed
```

`verify` checks versions, not single files.
There is no flag to check one file on its own.

## How much space you save

It depends mostly on whether your files are already compressed.
The figures below were measured on test files, as listed in [BENCHMARKS.md](https://github.com/winnyboy5/takewhale-core/blob/main/BENCHMARKS.md).

| File type | Space saved over several versions |
|-----------|-----------------------------------|
| WAV audio | about 95% |
| NPZ arrays | about 77% |
| PSD and SVG | about 67% |
| Safetensors | about 45% |
| Illustrator (AI) | about 26% |
| JPEG, PNG, FLAC, video | 0%. They are already compressed and are stored as is. |

On a mixed set of real files, the measured saving was about 26.5%.
That number is from an older release, 0.2.8-beta.1.
Most real repositories hold many already compressed files, which save nothing.

After you save a few versions, run `takewhale stats` to see your own numbers.

## See also

- [Takewhale and Git LFS](../reference/vs-git-lfs.md)
- [Large Files](./large-files.md)
- [Storage Backend Configuration](../guides/storage-config.md)
- [Basic Workflow](../guides/basic-workflow.md)
