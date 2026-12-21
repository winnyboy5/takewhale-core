# Use cases

This page shows how teams use Takewhale today, step by step. Read it to see
whether your workflow fits, and to copy the commands.

Every command here works in version 0.9.0-rc.1. The test suite runs similar
steps for each kind of team in `dev-tests/qa-suite/scripts/03_persona_*.ps1`.

> **Tip:** The examples use a server at `http://127.0.0.1:3000`. Replace it
> with your own server's address. See [README.md](README.md) to start one.

## A studio day with a shared server

The picture shows one artist's day on a team that shares a server.

```mermaid
flowchart LR
    A["Clone or pull"] --> B["Lock the file"]
    B --> C["Edit and save version"]
    C --> D["Push"]
    D --> E["Unlock"]
    E --> F["Team pulls"]
```

1. Get the latest versions:

   ```bash
   takewhale pull
   ```

2. Lock the file, so nobody else pushes changes to it:

   ```bash
   takewhale lock create shots/sh010/comp.nk
   ```

3. Edit the file in your tool. Then save a version:

   ```bash
   takewhale add shots/sh010/comp.nk
   takewhale commit -m "sh010: new comp"
   ```

4. Send it to the server, then release the lock:

   ```bash
   takewhale push
   takewhale lock unlock shots/sh010/comp.nk
   ```

Run `takewhale lock list` to see who holds which lock. The server refuses a
push that changes a file someone else has locked.

## VFX: image sequences

A shot's EXR frames change a few at a time across review rounds. Only the
changed chunks use new space.

```bash
takewhale init shot010
cd shot010
takewhale add exr/
takewhale commit -m "shot010: first grade"

# Re-grade some frames, then save again
takewhale add exr/
takewhale commit -m "shot010: re-grade"
```

To work on the frames only, leave the other folders out of your working
folder:

```bash
takewhale sparse-checkout set exr
takewhale sparse-checkout disable   # bring all folders back
```

To find which version broke a frame, use `bisect`:

```bash
takewhale bisect start <bad-version> <good-version>
takewhale bisect good    # or: takewhale bisect bad. Repeat until found.
takewhale bisect reset
```

## Games: models and textures

Artists work on branches. Two people may change the same model.

```bash
takewhale init game-assets
cd game-assets
takewhale add --all
takewhale commit -m "Import game assets"

# Work on a branch, then move it onto the latest main
takewhale branch create feature/art
takewhale branch switch feature/art
takewhale rebase main

# Copy one fix from another branch
takewhale branch switch release-2
takewhale cherry-pick <fix-version>
```

When two branches change the same file, `merge` stops with a conflict:

1. Merge the other branch. Takewhale reports the conflict:

   ```bash
   takewhale merge side-b
   ```

2. Your branch's file stays in the folder. To keep the other branch's file
   instead, take it from that branch:

   ```bash
   takewhale restore --source side-b --yes -- model.glb
   ```

3. Save your choice and finish the merge:

   ```bash
   takewhale add model.glb
   takewhale merge --continue
   ```

To protect `main` and undo a mistake:

```bash
takewhale branch protect main
takewhale reflog
takewhale reset --hard <lost-version>
```

## Machine learning: models and datasets

Each new checkpoint is saved as a version. Chunks that did not change are
stored once.

```bash
takewhale init training
cd training
takewhale add model.safetensors
takewhale commit -m "Checkpoint v1"

# Save only files you already track that changed
takewhale add -u
takewhale commit -m "Checkpoint v2"

# Try ideas on branches, merge the best one, tag it
takewhale branch switch -c exp-1
takewhale branch switch main
takewhale merge exp-1
takewhale tag create model-v1
```

Share the history and keep the repository healthy:

```bash
takewhale remote add origin http://127.0.0.1:3000/training
takewhale push -u origin main --tags
takewhale gc --repack -y
takewhale fsck --full
takewhale stats --json
```

> **Tip:** For `.safetensors` chains you can try `TAKEWHALE_TENSOR_DELTA=1`.
> It saves more space but makes checkout slower. See
> [env-knobs.md](env-knobs.md).

## Large libraries: get only what you need

A clone does not need every large file at once.

```bash
# History and small files now, large files when you first open them
takewhale clone --partial http://127.0.0.1:3000/hdri-library

# Only some folders in the working folder
takewhale clone --sparse assets http://127.0.0.1:3000/game-assets
```

To fetch one file without a clone, use `download`:

```bash
takewhale download http://127.0.0.1:3000/hdri-library/env_courtyard.hdr
```

## Releases you can check later

Sign a tag, push it and check it after you sync.

```bash
TAKEWHALE_SIGN=1 takewhale tag create -a -m "Release v1.0" v1.0
takewhale push origin main --tags
takewhale tag verify v1.0
```

`TAKEWHALE_SIGN` signs with `~/.ssh/id_ed25519` by default. Set
`TAKEWHALE_SIGN_KEY` to use another key.

## What to expect

- **Edited raw media saves the most.** WAV, PSD and 3D files that change a
  little store only their changed chunks.
- **Already-compressed files save little.** JPG, PNG, MP3 and ZIP files change
  completely when saved again.
- **Video trims and inserts save a lot.** A colour grade or a full re-encode
  stores a full new copy.

See [BENCHMARKS.md](BENCHMARKS.md) for measured numbers and their sources.

## Not supported yet

- Plugins inside content tools such as Maya, Nuke or Houdini.
- Joining two edited versions of one media file. You pick one version.
- Speaking the Git protocol. Takewhale is its own system.
