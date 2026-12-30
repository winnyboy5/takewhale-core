# Benchmarks

This page shows how much space and time Takewhale saves, measured on real and
test files. Read it when you want to know what savings to expect for your
file types.

Every number here has a source in this repository. A number with no source was
removed.

## Where the numbers come from

| Source | What it holds |
|--------|---------------|
| `CHANGELOG.md` | Results measured for a release, written in that release's notes. |
| `dev-tests/dedup-baseline.json` | Per-format savings from the `dedup_report` example, made on 2026-07-29. |
| `dev-tests/qa-suite/scripts/04_economics.ps1` | The lowest savings each format may show before the test fails. |
| `dev-tests/qa-suite/baselines/perf.tsv` | Timing baselines for the performance test phase. |
| `dev-tests/benchmarks/` | The creative-file benchmark of 2026-12-28: scripts, raw results and `RESULTS.md`. |

The raw logs of each test campaign are written to a local `logs` folder. They
are not tracked in git, so they are not in a fresh clone.

The picture shows how a savings measurement runs.

```mermaid
flowchart LR
    A["Make test files"] --> B["Save each version"]
    B --> C["Measure stored size"]
    C --> D["Compare to floor"]
    D --> E["Pass or fail"]
```

## Savings floors per format

The test suite fails if the newest version of a format saves less than its
floor. The floor is the measured value minus a safety margin.

| Format | Floor | Measured value noted in the script |
|--------|------:|------------------------------------|
| WAV | 94.0% | 95.3% |
| GLB | 95.0% | not stated |
| Safetensors | 44.0% | 45.5% |
| PSD | 62.0% | 67.1% to 67.2% |
| NPZ | 71.0% | 76.7% |
| Illustrator (AI) | 21.0% | 26.3% |

FLAC, JPG, PNG, SVG, video, Parquet and ONNX have no floor.

## Savings by file type

These results come from `dev-tests/dedup-baseline.json`. The input is a local
corpus of version pairs (`test-files`). "Stored" is the size after Takewhale
removes repeated chunks and compresses the rest.

| Format | Files | Input | Stored | Saved |
|--------|------:|------:|-------:|------:|
| WAV | 3 | 171.1 MB | 27.7 MB | 83.8% |
| PLY | 3 | 7.2 MB | 1.3 MB | 81.7% |
| MP4 | 8 | 26.9 MB | 5.8 MB | 78.5% |
| PSD | 3 | 223.7 MB | 49.4 MB | 77.9% |
| STL | 4 | 6.3 MB | 2.1 MB | 66.0% |
| EPS | 1 | 1.5 MB | 0.5 MB | 65.6% |
| FLAC | 3 | 117.8 MB | 42.8 MB | 63.7% |
| FBX | 6 | 27.2 MB | 10.2 MB | 62.3% |
| Blender | 4 | 36.1 MB | 16.4 MB | 54.6% |
| GLB | 1 | 13.8 MB | 6.8 MB | 50.7% |
| Safetensors | 2 | 314.6 MB | 190.2 MB | 39.5% |
| Illustrator (AI) | 3 | 1.8 MB | 1.2 MB | 33.0% |
| MKV | 4 | 14.0 MB | 10.3 MB | 26.2% |
| MOV | 5 | 48.4 MB | 42.5 MB | 12.2% |
| Parquet | 2 | 40.7 MB | 40.0 MB | 1.6% |
| JPG, PNG, OGG, ZIP | 10 | 41.7 MB | 41.7 MB | 0% |
| **All 62 files** | 62 | 1,092.5 MB | 488.8 MB | 55.3% |

> **Note:** Your savings depend on how much your files change between
> versions. A small edit saves much more than a full re-export.

## Results from release notes

Each row below is stated in `CHANGELOG.md` for the release shown.

### Video edits (0.5.0-rc.1)

MOV, MP4, M4V, M4A and 3GP files are cut into chunks on frame borders. The test
used ProRes 422 HQ exports from DaVinci Resolve.

| Edit | New bytes stored before | New bytes stored after |
|------|------------------------:|-----------------------:|
| Insert frames | 53.9 MB | 1.4 MB |
| Trim | 4.4 MB | 0 MB |

Colour grades and full re-encodes still store a full new copy.

In the same release, hashing a 19 GB file during `add` dropped from 7.8 GB to
361 MB of memory.

### Design files (0.6.0-rc.1)

Chunks are cut at the internal borders of PDF, Illustrator, Figma, Sketch, XD
and IDML files.

| Test | Before | After |
|------|-------:|------:|
| Figma, 6 versions | 127.6 MB | 102.9 MB (−19%) |
| Adobe PDF pair, 30 MB | — | −4% |

`add` was about 10% faster. Photoshop files, large Illustrator files and PDFs
under 5 MiB did not change.

### Model weights (0.6.0-rc.1)

This uses `TAKEWHALE_TENSOR_DELTA=1`, which is off by default.

| Test | Stored | `add` speed |
|------|-------:|------------:|
| Pythia-70M checkpoints | −15% | about 6.5 times faster |
| SmolLM2 base to instruct | −12% | about 4 times faster |
| 12-version training chain | −49% | 5 to 10 times faster |

Peak `add` memory dropped about 35% (551 MB to about 365 MB). Checkout of the
newest version can take up to about 1 second longer.

### Clone and push of many files (0.3.0-rc.5)

| Test | Before | After |
|------|-------:|------:|
| Push 8,000 files of 8 KB: client memory | 315.2 MB | 77.0 MB |
| Push 8,000 files of 8 KB: time | 34.2 s | 8.4 s |
| Clone 240 MB media and 400 small files: checkout time | 0.37 s | 0.22 s |
| The same clone: total time | 4.04 s | 3.87 s |

The total clone time change (−4.2%) is inside normal run-to-run noise. Read it
as no change.

## Creative file benchmark (2026-12-28)

Measured on 0.9.0-rc.1 (main, 5e96ad1), release build, a 4-core Linux machine. The files are generated and seeded
by `dev-tests/benchmarks/gen_samples.py`, with mostly small local edits per version. The full method, every table
and the caveats are in [dev-tests/benchmarks/RESULTS.md](dev-tests/benchmarks/RESULTS.md).

| Format | Versions | Plain copies | Git LFS | Takewhale | Plain Git after `git gc` |
|--------|---------:|-------------:|--------:|----------:|-------------------------:|
| Layered PSD | 15 | 844 MB | 844 MB | 169 MB | 93 MB |
| 16-bit TIFF | 10 | 720 MB | 720 MB | 206 MB | 158 MB |
| JPEG exports | 10 | 24 MB | 24 MB | 21 MB | 16 MB |
| EXR sequence | 8 | 1,592 MB | 1,105 MB | 800 MB | 582 MB |
| ProRes 422 HQ | 8 | 1,891 MB | 1,891 MB | 700 MB | 539 MB |
| H.264 | 8 | 37 MB | 37 MB | 37 MB | 15 MB |
| WAV | 6 | 301 MB | 301 MB | 76 MB | 82 MB |
| GLB | 10 | 193 MB | 193 MB | 26 MB | 22 MB |
| OBJ | 7 | 155 MB | 155 MB | 6 MB | 6 MB |
| **All** | | 5,757 MB | 5,270 MB | 2,041 MB | 1,514 MB |

- Takewhale stored 65% less than plain copies and 61% less than Git LFS. Every version restored byte for byte.
- Plain Git after `git gc` stored less on 7 of 9 formats, because `gc --repack` stored no versions as differences
  ([#254](https://github.com/winnyboy5/takewhale-core/issues/254)). `git gc` peaked at 1.3 GB of memory on the PSD
  history and 4.1 GB on ProRes; Takewhale's `gc` peaked at 39 MB.
- 200 saves of one PSD: 12.27 GB as copies, 1.56 GB in Takewhale. A save took about 1.3 s from version 2 to 200.
- Push of one new PSD version sent 4 MB. A first push of a history and a full clone sent 3 to 5 times what the local
  repository stores, and the server stored 2 to 4 times it
  ([#253](https://github.com/winnyboy5/takewhale-core/issues/253)).
- 8 and 16 people pushing at once lost no data, and locks went to exactly one person. Pushes to different files still
  waited on each other ([#255](https://github.com/winnyboy5/takewhale-core/issues/255)).
- A 19.5 GB repository of 3,250 files: first import 228 s at 3.0 GB peak memory
  ([#239](https://github.com/winnyboy5/takewhale-core/issues/239)); `status`, `log` and `restore` under 0.5 s.

## Limits

- **Already-compressed files save little.** JPG, PNG, OGG and ZIP saved 0% in
  the table above. Their bytes change completely when the file is saved again.
- **Full video re-encodes save nothing.** Trims and inserts save a lot. A colour
  grade or a new encode stores a full copy.
- **Results depend on your files.** The corpus above is small. Measure your own
  files before you plan storage.

## Run the measurements yourself

The savings phase needs Windows PowerShell and the test media files, which are
not in the repository.

1. Build the example that measures per-format savings:

   ```bash
   cargo build --release -p takewhale-versioning --example dedup_report
   ```

2. Run it on your own corpus:

   ```bash
   cargo run --release -p takewhale-versioning --example dedup_report
   ```

3. Run the full savings phase of the test suite (PowerShell):

   ```powershell
   .\dev-tests\qa-suite\scripts\run_all.ps1 -Phases "01","04"
   ```

Phase 01 makes the test files. Phase 04 measures savings and checks the floors.
Results go to `dev-tests/qa-suite/logs/<run id>/economics.tsv`.

> **Tip:** Set `TAKEWHALE_CDC_SEED` to a fixed number so chunk borders are the
> same in every run. The variables for the example are listed in
> [env-knobs.md](env-knobs.md).
