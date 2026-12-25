# takewhale media

`media info` prints the details inside a media file: size in pixels, length, codecs, layers or 3D counts. Use it to check a file without opening it in its own app.

## When to use it

- You want the size, length or codec of a video or image.
- You want the layer count of a PSD, or the vertex count of a 3D model.
- A script needs these details as JSON.

## Usage

```bash
takewhale media info [OPTIONS] <PATH>
```

- `PATH` is a file on disk, relative to where you are. It is not read from history.
- You do not need to be inside a repository.

`info` is the only subcommand today.

## Flags

| Flag | What it does | Default |
|---|---|---|
| `--json` | Print every detail as JSON instead of `label: value` lines. | Off |

## Supported files

| Kind | Extensions |
|---|---|
| Image | `jpg`, `jpeg`, `png`, `tif`, `tiff`, `webp` |
| Video | `mp4`, `mov`, `m4v` |
| Audio | `wav`, `mp3`, `flac`, `aac`, `ogg`, `m4a` |
| Photoshop | `psd` |
| 3D | `obj`, `fbx`, `blend`, `gltf`, `glb`, `stl`, `usd`, `usda`, `usdc`, `usdz`, `ply` |
| Adobe layout and motion | `ai`, `ait`, `indd`, `indt`, `aep`, `aet`, `prproj` |

## Rules to know

- Files larger than 256 MB are skipped with a one-line message.
- An unknown extension prints `Unsupported media type: '.<ext>'` and exits `0`. It is not an error.
- With `--machine`, both of those cases are errors instead.
- `status`, `show` and `stats` print a shorter `media: …` line for changed media files. Set `TAKEWHALE_MEDIA_META=0` to turn that line off.

## Examples

### An image

```bash
takewhale media info assets/hero.png
```

This prints lines such as `format:`, `width:`, `height:` and `file_size:`.

### A video, as JSON

```bash
takewhale media info assets/clip.mp4 --json
```

### A 3D model

```bash
takewhale media info assets/character.glb
```

## Common errors

| Message | What to do |
|---|---|
| `Failed to stat '<file>'` | Check the path. The file must exist on disk. |
| `Not a recognized media file: <file>` | The file has no extension. Rename it with the right one. |
| `<file>: … exceeds the 256 MB media-metadata cap, skipping` | The file is too large for `info`. |
| A parse error | The file is damaged, or not the format its extension says. |

## See also

- [takewhale status](./status.md): shows a `media: …` line for changed files
- [takewhale show](./show.md): details of a version
