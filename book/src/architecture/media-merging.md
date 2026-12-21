# Media-Aware Merging

This page explains what happens when two branches change the same media file. Read it before you merge work on PSDs, videos, audio or 3D files.

## What Takewhale does and does not do

Takewhale keeps binary files whole and valid during a merge. It does not combine two edited media files into one.

- It never writes conflict markers into a binary file.
- It never writes a half-merged PSD, video or audio file.
- It reports the conflict and leaves the choice to you.

Merging compares whole files. It does not look inside layers, tracks or channels.

## How a merge treats one file

This diagram shows what happens to one file during `takewhale merge`.

```mermaid
flowchart TD
    F["A file in the merge"] --> B{"Changed on both sides?"}
    B -->|"no"| TAKE["Take the changed side"]
    B -->|"yes"| SAME{"Same change?"}
    SAME -->|"yes"| TAKE
    SAME -->|"no"| BIN{"Binary file?"}
    BIN -->|"yes"| OURS["Keep your side, record conflict"]
    BIN -->|"no"| MARK["Write both versions with markers"]
```

A file counts as binary if either side holds a zero byte, or if it is a chunked big file. Chunked files are 5 MiB or more.

## Resolve a media conflict

1. Run the merge:

   ```bash
   takewhale merge feature-branch
   ```

2. Takewhale reports the conflict. Your side of the file stays in the working folder.
3. Make the file you want. For example, open both versions in Photoshop and combine the layers.
4. To use their side as is, restore it from their branch:

   ```bash
   takewhale restore --source feature-branch poster.psd
   ```

5. Stage the result. This clears the conflict:

   ```bash
   takewhale add poster.psd
   ```

6. Finish the merge. This saves the merge version:

   ```bash
   takewhale merge --continue
   ```

The merge message says "Conflict markers written" for every conflict. For a binary file, no markers are written. The file holds your side.

To take one side for every conflict, use a strategy: `takewhale merge -s ours feature-branch` or `takewhale merge -s theirs feature-branch`.

To stop the merge, run `takewhale merge --abort`.

## Look inside a media file

`takewhale media info` shows details of a media file. It helps you see what changed between two versions.

| File kind | What it shows |
|-----------|---------------|
| Images | Width, height, format and color space |
| PSD | Width, height, depth, color mode, channels, and how many layers and groups |
| Video | Codecs, length, size and tracks |
| Audio | Codec, length, sample rate, bit depth and channels |
| 3D models | Vertices, faces, objects, materials, textures, animation and rigging |

```bash
takewhale media info poster.psd
```

See [Merging Media](../guides/merging-media.md) for a full walk-through.
