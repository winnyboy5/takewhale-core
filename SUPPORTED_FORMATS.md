# Supported formats

This page shows how Takewhale stores each kind of file. Read it to see which
of your files save the most space, and why some save none.

Takewhale accepts every file. The type only changes how it is split and
compressed. Takewhale finds the type from the file extension. If a file has
no name, it checks the first bytes of the data instead.

## How a file is stored

The picture shows what happens when you run `takewhale add`.

```mermaid
flowchart TD
    A["Your file"] --> B{"5 MiB or more?"}
    B -->|"No"| C["Store whole file"]
    B -->|"Yes"| D["Split into chunks"]
    C --> E["Compress by file type"]
    D --> F["Compress each chunk"]
    F --> G["Similar chunk: store a difference"]
```

1. **Size.** A file under 5 MiB is stored whole. A file of 5 MiB or more is
   split into chunks.
2. **Chunks.** A chunk that is already stored is not stored again.
3. **Compression.** Each file or chunk is compressed to suit its type.
4. **Differences.** A chunk that is like an earlier chunk can be stored as the
   difference between them.

If compressing makes the data bigger, Takewhale stores it as it is.

## Compression levels

| Name on this page | What it means |
|-------------------|---------------|
| Store | Kept as it is. The file is already compressed. |
| Zstd fast | Zstandard level 1. Quick, for very large data. |
| Zstd | Zstandard level 3. The normal choice. |
| Zstd best | Zstandard level 19. Slower, smallest result. |
| Brotli | Brotli level 9. Best for text. Text files of 500 MB or more use Zstd instead. |

Inside video and audio files, Takewhale can also look at each chunk. For
example, an uncompressed video chunk gets Zstd even inside a file marked Store.
Turn this off with `TAKEWHALE_CODEC_DETECT=0`.

## Images

| Extensions | Compression |
|------------|-------------|
| `jpg` `jpeg` `png` `gif` `webp` `avif` `heic` `heif` | Store |
| `dds` `ktx` `ktx2` `astc` `pvr` `basis` (GPU textures) | Store |
| `tif` `tiff` `bmp` `dib` | Zstd best |
| `raw` `cr2` `cr3` `nef` `arw` `dng` `orf` `rw2` (camera raw) | Zstd best |
| `braw` `r3d` `ari` `arriraw` `cine` `crm` (cinema raw) | Zstd best |
| `exr` `hdr` `pic` `dpx` | Zstd best |
| `psd` `psb` (Photoshop) | Zstd |

Takewhale also takes a fingerprint of each image. It uses it to find a similar
earlier image to store a difference against. Turn this off with
`TAKEWHALE_PHASH=0`.

## Video

| Extensions | Compression | Chunking for files of 5 MiB or more |
|------------|-------------|-------------------------------------|
| `mp4` `m4v` `mov` `3gp` | Store | Cut on frame borders |
| `qt` `3g2` `3gpp` `3gpp2` | Store | Plain chunks |
| `mkv` `mk3d` `webm` | Store | Cut on the file's own structure |
| `avi` | Store | Cut on the file's own structure |
| `flv` `f4v` `wmv` `asf` `rm` `rmvb` `rv` | Store | Plain chunks |
| `mpg` `mpeg` `m2v` `m2ts` `vob` `m2p` `mxf` | Store | Plain chunks |

Frame-border chunks mean a trim or an insert stores only the changed frames.
A colour grade or a full re-encode still stores a full new copy.

## Audio

| Extensions | Compression |
|------------|-------------|
| `mp3` `aac` `m4a` `m4b` `m4r` `ogg` `oga` `opus` `wma` `amr` `awb` `mka` | Store |
| `wav` `aiff` `aif` `aifc` | Zstd best |
| `flac` `alac` `ape` `wv` `wvp` | Zstd |

`m4a` files of 5 MiB or more are cut on frame borders, like `mp4`. `mka`
files are cut on their own structure, like `mkv`.

## 3D models

| Extensions | Compression | Chunking for files of 5 MiB or more |
|------------|-------------|-------------------------------------|
| `glb` `gltf` | Zstd best | Cut on the file's own structure |
| `obj` | Zstd best | Cut on text structure |
| `stl` `ply` | Zstd best | Cut on the file's own structure |
| `fbx` | Zstd best | Plain chunks. Set `TAKEWHALE_CHUNK_FBX=1` to cut on structure. |
| `dae` `abc` `3ds` `usd` `usda` `usdc` | Zstd best | Plain chunks |
| `usdz` | Store | Plain chunks |
| `blend` `blend1` (Blender) | Zstd | `blend` is cut on the file's own structure |

Files over 100 MiB skip structure cuts and use plain chunks. Change this with
`TAKEWHALE_CONTAINER_CHUNK_CAP_MB`.

## Creative project files

| Tool | Extensions | Compression |
|------|------------|-------------|
| Illustrator | `ai` `ait` | Zstd |
| InDesign | `indd` `idml` `indt` | Store |
| After Effects | `aep` `aet` | Zstd |
| Premiere Pro | `prproj` `psq` | Zstd |
| DaVinci Resolve | `drp` `drp_proxies` | Zstd |
| Final Cut Pro | `fcpbundle` `fcpxml` `fcpxmld` | Zstd |
| Avid Media Composer | `avb` `avp` `avs` | Zstd |
| Maya | `ma` `mb` | Zstd |
| 3ds Max | `max` | Zstd |
| Cinema 4D | `c4d` | Zstd |
| Houdini | `hip` `hipnc` `hiplc` | Zstd |
| Pro Tools | `ptx` `ptf` | Zstd |
| Ableton Live | `als` | Zstd |
| FL Studio | `flp` | Zstd |
| Logic Pro | `logic` `logicx` | Zstd |
| AutoCAD | `dwg` `dxf` | Zstd |
| SketchUp | `skp` | Zstd |
| Revit | `rvt` `rfa` `rte` | Zstd |
| Unity | `unity` `prefab` `asset` `unity3d` | Zstd |
| Unreal | `uasset` `umap` `upk` | Zstd |
| Godot | `tscn` `tres` `godot` | Zstd |

PDF and Illustrator files that start with `%PDF-` are cut at their internal
stream borders. Figma (`fig`), Sketch (`sketch`), XD (`xd`) and IDML files are
cut at their internal file borders. An edit then changes fewer chunks. Turn
this off with `TAKEWHALE_STREAM_CUTS=0`.

## Documents and office files

| Extensions | Compression |
|------------|-------------|
| `pdf` `eps` `svg` `svgz` | Zstd |
| `docx` `doc` `docm` `dot` `dotx` | Store |
| `xlsx` `xls` `xlsm` `xlsb` `xlt` `xltx` | Store |
| `pptx` `ppt` `pptm` `pot` `potx` | Store |
| `odt` `ods` `odp` `odg` `odf` | Store |

## Text, code and data files

| Extensions | Compression |
|------------|-------------|
| `txt` `md` `markdown` `rst` `adoc` | Brotli |
| `rs` `js` `ts` `jsx` `tsx` `py` `go` `c` `cpp` `cc` `cxx` `h` `hpp` `hh` `hxx` | Brotli |
| `java` `kt` `swift` `rb` `php` `sh` `bash` `zsh` `fish` `vim` `lua` `pl` `r` `m` | Brotli |
| `json` `json5` `jsonc` `xml` `html` `xhtml` `htm` `xsl` `xslt` | Brotli |
| `yml` `yaml` `toml` `csv` `tsv` `psv` | Brotli |
| `sqlite` `sqlite3` `db` `db3` `s3db` (databases) | Zstd |

## Machine learning

| Extensions | Compression |
|------------|-------------|
| `parquet` `arrow` `feather` `orc` `avro` | Store |
| `hdf5` `h5` `nc` `netcdf` `npy` `npz` `tfrecords` `petastorm` | Zstd fast |
| `safetensors` `pb` `pkl` `joblib` | Zstd fast |
| `ckpt` `pt` `pth` `bin` (checkpoints) | Zstd fast |
| `onnx` `gguf` `ggml` `tflite` `mlmodel` `coreml` `keras` `pte` `mleap` `pmml` `llamafile` | Zstd |

For `.safetensors` chains you can turn on byte-level differences with
`TAKEWHALE_TENSOR_DELTA=1`. It saves more space but makes checkout slower.

## Archives

| Extensions | Compression |
|------------|-------------|
| `zip` `zipx` `gz` `gzip` `7z` `rar` | Store |
| `bz2` `bzip2` `xz` `lzma` `lz4` `zst` `zstd` `lz` `z` `br` | Store |
| `whl` `egg` `apk` `ipa` `aab` `jar` `war` `ear` `crx` `xpi` | Store |
| `tar` | Zstd |

Any other extension gets Zstd.

## Small files stored as differences

A file under 5 MiB is not split. Some types can still be stored as the
difference from an earlier version:

- Text and code: `txt` `md` `json` `xml` `html` `css` `js` `ts` `py` `rs` `go` `java` `c` `cpp` `h` `hpp`
- Images and audio: `psd` `tif` `tiff` `bmp` `wav` `aiff`
- Video: `avi` `mov`
- 3D and vector: `obj` `gltf` `dae` `ply` `stl` `stp` `step` `eps` `svg`
- 3D binary over 1 MiB: `glb` `fbx` `blend` `abc` `usd` `usda` `usdc`

Turn differences off with `takewhale add --no-delta` or
`TAKEWHALE_DELTA_ENABLED=0`.

## Merging media files

Takewhale cannot join two edited versions of a media file. When two branches
change the same file, `merge` stops with a conflict. Your branch's version
stays in the folder, and you pick which version to keep.

To see what is inside a file before you choose, run:

```bash
takewhale media info art/hero.psd
```

`media info` reads images, video, audio, PSD files and 3D models.

## Savings you can expect

Already-compressed files, such as JPG, PNG, MP3 and ZIP, save little or
nothing. Raw media that changes a little, such as WAV and PSD, saves the
most. See [BENCHMARKS.md](BENCHMARKS.md) for measured numbers.
