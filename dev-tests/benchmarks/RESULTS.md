# Takewhale storage savings on creative files (measured 2026-12-28)

Takewhale 0.9.0-rc.1, built from takewhale-core main (5e96ad1), release build, on a 4-core Linux cloud machine.
"Plain copies" is the total size of every version kept as a separate file or folder. "Takewhale" is the size of the
`.takewhale` folder after committing every version. Every version was restored from the repository afterwards and
matched the original byte for byte (SHA-256), for all 9 file types.

## Summary
- **Storage vs plain copies:** 65% less across 9 creative file types (5,757 MB to 2,041 MB); 87% less over 200 saves of
  one PSD (12.27 GB to 1.56 GB). Best on PSD, TIFF, WAV and 3D; little or nothing on H.264 and JPEG exports.
- **Vs Git LFS:** 61% less (5,270 MB to 2,041 MB). **Vs plain Git after `git gc`:** Git is smaller on 7 of 9 types
  (1,514 MB), because Takewhale's `gc --repack` stores no differences yet (#254); Git needed 1.3-4.1 GB of memory for it.
- **Speed:** saves stay about 1.3 s from version 2 to version 200; restores take 0.2-0.4 s; on a 19.5 GB repo,
  status, log and restore stay under half a second.
- **Sync:** pushing one new version sends only what changed (4 MB for a 57 MB PSD), but a first push and a full clone
  send 3-5 times what the repo stores, and the server stores 2-4 times it (#253).
- **Many people:** with 8 and 16 people at once, no data was lost and locks always gave the file to exactly one person;
  pushes to different files still wait on each other under load (#255).
- **Memory:** `add` peaks at about 500 MB for one 60 MB PSD (#252) and 3 GB for a 19.5 GB import (#239); everything
  else stayed under about 650 MB.
- **Integrity:** every version restored or pulled in every test matched the original byte for byte.

## Storage per file type


| File type | Versions | Plain copies | Takewhale | Saved | Each new version costs |
|---|--:|--:|--:|--:|--:|
| Layered PSD | 15 | 844 MB | 169 MB | 80% | 16% of a full copy |
| 16-bit TIFF photo master | 10 | 720 MB | 206 MB | 71% | 21% of a full copy |
| JPEG photo exports | 10 | 24 MB | 21 MB | 15% | 84% of a full copy |
| EXR comp sequence | 8 | 1,592 MB | 800 MB | 50% | 45% of a full copy |
| ProRes 422 HQ edit | 8 | 1,891 MB | 700 MB | 63% | 28% of a full copy |
| H.264 MP4 edit | 8 | 37 MB | 37 MB | 0% | 102% of a full copy |
| WAV mix | 6 | 301 MB | 76 MB | 75% | 16% of a full copy |
| GLB 3D scene | 10 | 193 MB | 26 MB | 86% | 8% of a full copy |
| OBJ 3D scene | 7 | 155 MB | 6 MB | 96% | 2% of a full copy |
| **All types** | | 5,757 MB | 2,041 MB | 65% | |

"Each new version costs" is the average growth of the repository per version after the first, as a share of one full file.

## What the samples are
All samples are synthetic and seeded (`gen_samples.py`), not customer files. Images use multi-scale noise, gradients and
film grain so they compress like photos, not like flat test patterns. Each version's edit is listed in `results/edits/`.
Most edits are local (brush, heal, spot fix, title change, trim, insert, sculpt), and most types also include one global
change (brightness on a whole layer, tone curve, colour grade, exposure, master gain), which costs close to a full copy.

- PSD: 3000x2000 RGB, 4-5 pixel layers plus flattened composite, RLE, written with psd-tools. 15 saves.
- TIFF / JPEG: 4000x3000 photo master, uncompressed 16-bit TIFF, and the same versions exported as JPEG quality 92.
- EXR: 24-30 frame 1080p half-float sequence, ZIP16, written by ffmpeg. Each version is the whole sequence folder.
- ProRes / H.264: 10-12 s 1080p24 edit re-exported each version (ProRes 422 HQ, and H.264 CRF 18), no audio.
- WAV: 3 min stereo 48 kHz 24-bit mix.
- GLB / OBJ: terrain (160k vertices), 4-5 rock meshes, two PNG textures in the GLB. OBJ carries geometry only, so 3
  texture-only versions were identical and skipped.
- Not measured: Blender .blend, Maya, Houdini (no DCC app here), camera RAW (RAW files don't change; edits live in sidecars).

## Findings
- Savings come from chunk dedup plus compression at commit time. The first version is also compressed where the format
  isn't already (PSD stored at 70% of its size, WAV 69%, GLB 62%, OBJ 12%); EXR, ProRes, JPEG and H.264 get nothing on v1.
- `gc --repack` stored 0 objects as differences on every type and saved 0 bytes, so it added nothing on top.
- H.264 saves nothing: a re-encode changes nearly every byte. JPEG saves only 15%.
- A global change (grade, exposure, tone curve) stores close to a full new copy on every type.
- Timing: add+commit for all versions took 0.4-35 s per type; peak memory 77-711 MB (EXR highest).
- Run-to-run variation is about 1 point (WAV measured 73.9% and 74.6% on two runs).

## Rerun
```
pip install psd-tools          # needs ffmpeg with exr, prores_ks, libx264
python3 gen_samples.py DATA                          # or name datasets: psd photo exr video wav 3d
python3 bench.py path/to/takewhale DATA WORK results psd tiff jpg exr prores h264 wav glb obj
python3 summarize.py
```
Raw per-version numbers: `results/<type>.json`.

## Long history: 200 saves of one PSD (`long_psd.py`, results/psd_200.json)
Same 3000x2000 layered PSD, 200 seeded edits: local patches of 80-400 px on a random layer, a layer move every 10th save,
a whole-layer brightness change every 25th. The file grew from 55 MB to 65 MB over the run.

| Saves | Avg added per save | Avg save time (add + commit) | Slowest save |
|---|--:|--:|--:|
| 2-50 | 6.9 MB | 1.31 s | 2.7 s |
| 51-100 | 7.9 MB | 1.34 s | 4.2 s |
| 101-150 | 8.3 MB | 1.30 s | 4.8 s |
| 151-200 | 7.3 MB | 1.31 s | 4.2 s |

- 200 plain copies: 12.27 GB. Takewhale: 1.56 GB. Saved 87.3%. `gc --repack` again stored no differences (8.8 s).
- Restoring version 1, 50, 100, 150 and 200 took 0.2-0.4 s each and every one matched exactly. `log` and `status`: 0.03 s.
- Memory per command (rerun with each command's own peak RSS, results/psd_200_memory.json): add 471-519 MB
  for a 55-65 MB PSD, flat across all 200 saves (highest at save 75); restore 128 MB; gc --repack 39 MB; commit, log,
  status, tag 13-19 MB. The 2.7 GB seen in the first run was the test script's own memory: Linux carries a parent's
  memory high-water mark through fork+exec into the child's ru_maxrss. The script now runs commands through a small
  helper process so only Takewhale is counted. (bench.py's parent is small, so its per-type peaks include only about
  10-20 MB of its own.)
- Follow-up: filed as takewhale-core #252 (P2, milestone v0.9.1). `TAKEWHALE_ODB_CACHE_MB=64` did not lower add's peak
  (first three saves 544, 323, 442 MB vs 487, 306, 240 MB at the default), so it isn't only the object cache from #124.

## Push, clone and pull to a local server (`transfer.py`, results/transfer.json)
takewhale-server 0.9.0-rc.1 on 127.0.0.1 with its own folder storage, no sign-in. All versions but the last were
committed and pushed in one push, then cloned (full and `--partial`); then the last version was committed, pushed and
pulled into the full clone, which matched exactly every time. "Wire" is bytes over loopback (both directions, with TCP
overhead). Loopback has no bandwidth limit, so the seconds show Takewhale's own work, not a real network.

| Type | History (plain) | Local repo | First push: wire / server stores | Full clone: wire / time | Partial clone | One new version: file / push wire |
|---|--:|--:|--:|--:|--:|--:|
| PSD (14 versions) | 787 MB | 171 MB | 528 / 373 MB | 593 MB / 5.22 s | 44 MB / 0.71 s | 57 / 4.0 MB |
| GLB (9 versions) | 174 MB | 21 MB | 97 / 92 MB | 108 MB / 0.88 s | 12 MB / 0.21 s | 20 / 6.0 MB |
| WAV (5 versions) | 251 MB | 43 MB | 170 / 168 MB | 170 MB / 2.01 s | 34 MB / 0.66 s | 50 / 33.5 MB |
| EXR (7 versions) | 1,377 MB | 675 MB | 725 / 721 MB | 893 MB / 6.08 s | 216 MB / 1.79 s | 215 / 108.7 MB |
| ProRes (7 versions) | 1,610 MB | 654 MB | 1,618 / 1,339 MB | 1,617 MB / 5.41 s | 235 MB / 1.13 s | 280 / 47.6 MB |

- Sending one new version moves only what changed: 4 MB for a 57 MB PSD, 6 MB for a 20 MB GLB, and it took under
  0.5 s here. Pulling it into a clone moved the same amount.
- Pushing a history in one go, and a full clone, do not keep the savings: the wire carries 3 to 5 times what the local
  repo stores for PSD, GLB and WAV, and about the full plain size for ProRes. The server then stores 2 to 4 times the
  local repo (PSD 373 MB vs 171 MB, WAV 168 MB vs 43 MB, GLB 92 MB vs 21 MB, ProRes 1,339 MB vs 654 MB). The server
  holds one pack per version of near full size. The clone itself is stored at about the local repo's size.
- A partial clone gets only the latest files: 43 MB for the PSD history instead of 593 MB.
- Peak memory: push of a history 143-628 MB (ProRes highest), clone 88-538 MB, pull 59-157 MB.
- At 100 Mbit/s those wire sizes would mean about 47 s for the full PSD clone, 3.5 s for the partial clone and
  0.3 s for pushing one new PSD version (an estimate from bytes, not measured on a real network).
- Follow-up: filed as takewhale-core #253 (P1, milestone v1.0).

## Compared with Git LFS and plain Git (`gitcmp.py`, results/gitcmp.json)
Same files, same versions, same order. Git LFS: every file tracked by LFS (one full copy per changed file, which is
also what an LFS server stores). Plain Git: normal blobs, then `git gc` with default settings, which delta-compresses
files under 512 MiB.

| Type | Plain copies | Git LFS | Takewhale | Plain Git after gc |
|---|--:|--:|--:|--:|
| Layered PSD | 844 MB | 844 MB | 169 MB | 93 MB |
| 16-bit TIFF | 720 MB | 720 MB | 206 MB | 158 MB |
| JPEG exports | 24 MB | 24 MB | 21 MB | 16 MB |
| EXR sequence | 1,592 MB | 1,105 MB | 800 MB | 582 MB |
| ProRes edit | 1,891 MB | 1,891 MB | 700 MB | 539 MB |
| H.264 edit | 37 MB | 37 MB | 37 MB | 15 MB |
| WAV mix | 301 MB | 301 MB | 76 MB | 82 MB |
| GLB scene | 193 MB | 193 MB | 26 MB | 22 MB |
| OBJ scene | 155 MB | 155 MB | 6 MB | 6 MB |
| **All types** | 5,757 MB | 5,270 MB | 2,041 MB | 1,514 MB |

- Takewhale stores 61% less than Git LFS overall. LFS only saves where whole files repeat (unchanged EXR frames).
- Plain Git after `git gc` stores less than Takewhale on 7 of 9 types (all types: 1,514 MB vs 2,041 MB). Takewhale is
  smaller only for WAV and OBJ. Git's gain comes from delta compression at gc time, which Takewhale's `gc --repack`
  doesn't do yet (0 objects stored as differences in every run here).
- The cost on Git's side: `git gc` peaked at 1.3 GB of memory for the PSD history (57 s) and 4.1 GB for ProRes (95 s),
  against 39 MB for Takewhale's gc. Git deltas only files under 512 MiB by default, so a real 2 GB ProRes master would be
  stored whole, and plain Git has no partial clone of large files, file locks or media-aware handling.
- Pitch-safe: "In our tests Takewhale stored the same creative histories in 61% less space than Git LFS."
  Not pitch-safe yet: any claim of storing less than Git itself.
- Follow-up: filed as takewhale-core #254 (P1, milestone v1.0): gc --repack stores no differences.

## Many people at once (`team.py`, results/team_8.json and team_16.json)
One local takewhale-server, no logins. Each person owns one 19 MB GLB. Everyone works at the same time, with no pause
between rounds: change 256 KiB of their own file, commit, push; when the server has moved on (non-fast-forward),
`pull --rebase` and push again. This is a worst case: real artists push minutes apart, not back to back.

| People | Pushes | Pushed on first try | Most tries for one push | Avg / worst time to get a push in | All data correct |
|---|--:|--:|--:|--:|---|
| 8 | 40 | 7 | 20 | 2.96 s / 11.25 s | yes |
| 16 | 80 | 31 | 64 | 10.5 s / 73.52 s | yes |

- No data was lost or mixed up: a fresh clone held every person's last version byte for byte, and the history held every
  commit. The only refusal was `non-fast-forward`.
- Pushes aren't fair under load: people edit different files, yet each push must first rebase on everyone else's. With
  16 people one push needed 64 tries and 74 s; a first run with a 20-try limit gave up for one person.
- Locks held: when all 8 or 16 people tried to lock one shared file at the same moment, exactly one won. A push from
  someone else that changed the locked file was refused ("is locked by ..."), the holder could unlock it, and then a
  second person could lock it. Owners pushing their own locked file needs a server with logins, which this test didn't use.
- Follow-up: filed as takewhale-core #255 (P2, milestone v1.0): pushes on different files must rebase on each other.

## Large repo: 19.5 GB in 3,250 files (`bigrepo.py`, results/bigrepo.json)
One local repo, seeded files: textures (0.2-2 MB), EXR-sized frames (8-24 MB) and masters (80-160 MB), each half
random bytes and half repeated pattern. Times are on a 4-core cloud machine with a local disk.

| Step | Time | Peak memory |
|---|--:|--:|
| First save of everything (add + commit) | 228 s (about 85 MB/s) | 3,022 MB |
| status, nothing changed | 0.1 s | 19 MB |
| status after 50 files changed | 0.3 s | 154 MB |
| Save the 50 changed files (add + commit) | 1.7 s | 582 MB |
| log | 0.0 s | 19 MB |
| Restore the largest file (159 MB) | 0.2 s | 166 MB |
| verify | 23.5 s | 354 MB |

- Repo after import: 14.5 GB for 19.5 GB of files (these files are half random, so about
  a quarter compresses away; real media will differ).
- Changing 64 KiB in each of 50 files added 46 MB, about 1 MB per file: Takewhale stores the whole changed chunk.
- The restored file matched exactly. status, log and restore stay under half a second at this size; saving 50 changed files takes under 2 s; verify takes 24 s.
- The first import peaked at about 3 GB of memory, the same pattern as #239 (many mid-size files).
- Follow-up: this import measurement was added to takewhale-core #239 as a baseline for its fix/0.9.1 memory fixes.
- Not covered: push and clone of a repo this size (the disk here can't hold a second copy), and 100 GB or more.

## Issues filed from these runs (takewhale-core)
| Issue | What | Priority | Milestone |
|---|---|---|---|
| #252 | `add` uses about 500 MB for one 60 MB PSD | P2 | v0.9.1 |
| #253 | First push and full clone lose the dedup savings; server stores 2-4x the local repo | P1 | v1.0 |
| #254 | `gc --repack` stores no differences, so plain `git gc` stores less | P1 | v1.0 |
| #255 | Pushes to different files wait on each other under load | P2 | v1.0 |
| #239 (existing) | Comment added with the 19.5 GB import measurement (3.0 GB peak) | P2 | v0.9.1 |

## Pitch lines these numbers support
- "15 saves of a layered PSD took 169 MB instead of 844 MB of copies." / "200 saves: 1.56 GB instead of 12.27 GB."
- "In our tests Takewhale stored the same creative histories in 61% less space than Git LFS."
- "Saving stays about as fast at version 200 as at version 2, and any version comes back in under half a second."
- "Sending a new version of a 57 MB PSD uploads about 4 MB."
- "Each new version of a 3D scene cost about 8% of a full file."

Caveats to keep with them: synthetic sample files with mostly small edits; global changes (grade, exposure) store
close to a full copy; H.264 and JPEG exports save little or nothing. Not pitch-safe until #253 and #254 are fixed:
"old versions are kept as small differences", "stores less than Git", and any claim about clone size or cloud storage cost.

## Not measured yet
- Real network and cloud storage (R2, S3): needs a bucket and its keys.
- Real studio files and DCC formats (.blend, Maya, Houdini): needs real histories.
- Windows and Mac: the scripts here run there too.
- Push and clone of a repo of 20 GB or more, repos of 100 GB or more, and Perforce.
- After #252 to #255 and the #239 fixes land: rerun `long_psd.py`, `transfer.py`, `gitcmp.py`, `team.py` and `bigrepo.py`.

## Scripts
`gen_samples.py` (samples), `bench.py` and `summarize.py` (storage), `long_psd.py` (200 saves, per-command memory),
`transfer.py` (push/clone/pull; needs a running takewhale-server), `gitcmp.py` and `gitmem.py` (Git LFS and plain Git),
`team.py` (many people; starts its own server), `bigrepo.py` (large repo). Each script's first lines say how to run it.
