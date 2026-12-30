#!/usr/bin/env python3
"""Long-history test: 200 saves of one layered PSD, committed one by one.

Usage: long_psd.py TAKEWHALE_BIN WORK_DIR RESULTS_JSON [versions=200]
Each save is one seeded edit: mostly local brush/heal patches on a random layer, a layer move
every 10th save, and a whole-layer brightness change every 25th. Only the current PSD is on disk,
so plain-copy totals are summed from sizes. At the end: gc --repack, then timed restores of
versions spread across the history, each checked by SHA-256.
"""
import hashlib, json, os, resource, shutil, subprocess, sys, time
sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import numpy as np
from PIL import Image
from gen_samples import photo_like, paint, rng
from psd_tools import PSDImage
from psd_tools.api.layers import PixelLayer

BIN, WORK, OUTJ = sys.argv[1:4]
N = int(sys.argv[4]) if len(sys.argv) > 4 else 200
ENV = dict(os.environ, TAKEWHALE_AUTHOR_NAME="Bench", TAKEWHALE_AUTHOR_EMAIL="bench@example.com", NO_COLOR="1")
W, H = 3000, 2000


PEAK = {}  # command name -> (peak RSS MB, version when it happened)
CUR_V = [0]
# Linux carries the parent's memory high-water mark through fork+exec into ru_maxrss, so this big
# Python process must not fork takewhale itself. A small helper, started before any image is made,
# runs each command and reports that child's own peak RSS from os.wait4.
HELPER = subprocess.Popen([sys.executable, "-I", "-c", """
import json, os, subprocess, sys
for line in sys.stdin:
    a = json.loads(line)
    with open(a["out"], "w") as o:
        p = subprocess.Popen(a["argv"], cwd=a["cwd"], env=a["env"], stdout=o, stderr=subprocess.STDOUT)
        _, st, ru = os.wait4(p.pid, 0)
    print(json.dumps([os.waitstatus_to_exitcode(st), ru.ru_maxrss]), flush=True)
"""], stdin=subprocess.PIPE, stdout=subprocess.PIPE, text=True)
OUTF = os.path.join(os.path.dirname(os.path.abspath(WORK)), "tw_out.txt")


def tw(*args):
    t = time.time()
    HELPER.stdin.write(json.dumps({"argv": [BIN, *args], "cwd": WORK, "env": ENV, "out": OUTF}) + "\n"); HELPER.stdin.flush()
    code, maxrss = json.loads(HELPER.stdout.readline())
    text = open(OUTF).read()
    mb = maxrss / 1024
    if mb > PEAK.get(args[0], (0, 0))[0]:
        PEAK[args[0]] = (round(mb), CUR_V[0])
    if code:
        raise SystemExit(f"takewhale {' '.join(args)} failed:\n{text[-1500:]}")
    return time.time() - t, text


def size(d):
    return sum(os.path.getsize(os.path.join(r, f)) for r, _, fs in os.walk(d) for f in fs)


def sha(p):
    return hashlib.sha256(open(p, "rb").read()).hexdigest()


layers = {"Background": np.dstack([photo_like(H, W, 1), np.full((H, W), 255, np.uint8)]),
          "Texture overlay": np.dstack([photo_like(H, W, 2, grain=8), np.full((H, W), 128, np.uint8)]),
          "Retouch": np.zeros((H, W, 4), np.uint8),
          "Title graphics": np.zeros((H, W, 4), np.uint8)}
layers["Title graphics"][1500:1800, 200:1400] = (240, 200, 40, 255)
offsets = {k: (0, 0) for k in layers}
names = list(layers)
r = rng(500)
path = os.path.join(WORK, "poster.psd")


def save():
    psd = PSDImage.new("RGB", (W, H), depth=8)
    comp = np.zeros((H, W, 3), np.float32)
    for name in names:
        a = layers[name]; top, left = offsets[name]
        psd.append(PixelLayer.frompil(Image.fromarray(a if name != "Background" else a[..., :3],
                                                      "RGBA" if name != "Background" else "RGB"), psd, name, top, left))
        sh = np.roll(np.roll(a, top, 0), left, 1).astype(np.float32)
        al = sh[..., 3:] / 255
        comp = comp * (1 - al) + sh[..., :3] * al
    c8 = np.clip(comp, 0, 255).astype(np.uint8)
    psd.low_level.image_data.set_data([c8[..., i].tobytes() for i in range(3)], psd.low_level.header)
    psd.save(path)


shutil.rmtree(WORK, ignore_errors=True); os.makedirs(WORK)
tw("init")
rows, plain, hashes, edits = [], 0, {}, []
for v in range(1, N + 1):
    CUR_V[0] = v
    if v == 1:
        note = "first save"
    elif v % 25 == 0:
        k = names[1 + v // 25 % 3]
        layers[k][..., :3] = np.clip(layers[k][..., :3].astype(np.int16) + 6, 0, 255).astype(np.uint8)
        note = f"whole-layer brightness on {k}"
    elif v % 10 == 0:
        offsets["Title graphics"] = (int(r.integers(-80, 80)), int(r.integers(-80, 80)))
        note = "Title graphics moved"
    else:
        k = names[int(r.integers(0, 3))] if v % 3 else "Retouch"
        s = int(r.integers(80, 400)); x = int(r.integers(0, W - s)); y = int(r.integers(0, H - s))
        paint(layers[k], 1000 + v, x, y, s, s, 100 if k == "Retouch" else 60)
        if k == "Retouch":
            layers[k][y:y + s, x:x + s, 3] = np.maximum(layers[k][y:y + s, x:x + s, 3], 200)
        note = f"{s}x{s} px patch on {k}"
    save()
    fsz = os.path.getsize(path); plain += fsz; hashes[v] = sha(path); edits.append(note)
    t1, _ = tw("add", "--all"); t2, _ = tw("commit", "-q", "-m", f"v{v:03d}"); tw("tag", "create", f"v{v:03d}")
    rows.append({"v": v, "edit": note, "file_bytes": fsz, "plain_total": plain,
                 "repo_bytes": size(os.path.join(WORK, ".takewhale")), "add_commit_s": round(t1 + t2, 2)})
    if v % 20 == 0:
        print(json.dumps(rows[-1]), flush=True)

t_log, _ = tw("log", "--oneline")
t_status, _ = tw("status")
before = rows[-1]["repo_bytes"]
t_gc, gc_out = tw("gc", "--repack", "--yes")
after = size(os.path.join(WORK, ".takewhale"))
restores = []
for v in sorted({x for x in (1, 50, 100, 150, N) if x <= N}):
    os.remove(path)
    t, _ = tw("restore", "--source", f"v{v:03d}", "--yes", "--", "poster.psd")
    restores.append({"v": v, "restore_s": round(t, 2), "exact": sha(path) == hashes[v]})
out = {"versions": N, "plain_total": plain, "repo_before_gc": before, "repo_after_gc": after,
       "saved_pct": round(100 * (1 - before / plain), 1), "log_s": round(t_log, 2), "status_s": round(t_status, 2),
       "gc_s": round(t_gc, 1), "gc_output_tail": gc_out[-400:], "restores": restores,
       "peak_rss_mb_by_command": {k: {"mb": a, "at_version": b} for k, (a, b) in PEAK.items()},
       "per_version": rows}
json.dump(out, open(OUTJ, "w"), indent=1)
print(json.dumps({k: v for k, v in out.items() if k != "per_version"}))
