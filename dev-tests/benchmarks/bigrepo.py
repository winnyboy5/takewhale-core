#!/usr/bin/env python3
"""Large-repo test: about 20 GB in 5,000 files, one local repository.

Usage: bigrepo.py TAKEWHALE_BIN WORK_DIR RESULTS_JSON [scale=1.0]
Files (seeded, half random bytes and half repeated pattern, so about half compresses):
4,000 small (0.2-2 MB, like textures), 900 medium (8-24 MB, like EXR frames), 100 large (80-160 MB, like
masters and caches), in shot/asset folders. Steps, each timed with its own peak RSS (os.wait4; this process
stays small): first add + commit, status with nothing changed, change 50 files in place (64 KiB each) and
add + commit, status, log, restore of one large file (checked by SHA-256), verify. Repo size is the .takewhale folder.
"""
import hashlib, json, os, random, shutil, subprocess, sys, time

BIN, WORK, OUTJ = sys.argv[1:4]
SCALE = float(sys.argv[4]) if len(sys.argv) > 4 else 1.0
ENV = dict(os.environ, TAKEWHALE_AUTHOR_NAME="Bench", TAKEWHALE_AUTHOR_EMAIL="bench@example.com", NO_COLOR="1")
rnd = random.Random(900)


def tw(*args):
    t = time.time()
    with open(os.path.join(os.path.dirname(WORK), "big_out.txt"), "w+") as o:
        p = subprocess.Popen([BIN, *args], cwd=WORK, env=ENV, stdout=o, stderr=subprocess.STDOUT)
        _, st, ru = os.wait4(p.pid, 0)
        o.seek(0); text = o.read()
    if os.waitstatus_to_exitcode(st):
        raise SystemExit(f"takewhale {' '.join(args)} failed:\n{text[-1500:]}")
    return {"s": round(time.time() - t, 1), "peak_mb": round(ru.ru_maxrss / 1024)}


def size(d):
    return sum(os.path.getsize(os.path.join(r, f)) for r, _, fs in os.walk(d) for f in fs)


def make(path, n):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    pat = (rnd.randbytes(4096)) * 16
    with open(path, "wb") as f:
        left = n
        while left:
            k = min(left, 1 << 20)
            half = k // 2
            f.write(rnd.randbytes(half) + (pat * (k // len(pat) + 1))[:k - half])
            left -= k


shutil.rmtree(WORK, ignore_errors=True); os.makedirs(WORK)
t0 = time.time(); files = []
for i in range(int(4000 * SCALE)):
    files.append((f"assets/tex/set{i // 200:02d}/tex_{i:05d}.png", rnd.randint(200_000, 2_000_000)))
for i in range(int(900 * SCALE)):
    files.append((f"shots/sh{i // 60:03d}/comp/frame.{1001 + i % 60:04d}.exr", rnd.randint(8_000_000, 24_000_000)))
for i in range(int(100 * SCALE)):
    files.append((f"masters/m{i:03d}.mov", rnd.randint(80_000_000, 160_000_000)))
for p, n in files:
    make(os.path.join(WORK, p), n)
total = sum(n for _, n in files)
res = {"files": len(files), "working_bytes": total, "generate_s": round(time.time() - t0)}
print("generated", len(files), "files,", round(total / 1e9, 1), "GB", flush=True)
tw("init")
res["first_add"] = tw("add", "--all"); res["first_commit"] = tw("commit", "-q", "-m", "import")
res["repo_bytes_after_import"] = size(os.path.join(WORK, ".takewhale"))
print(json.dumps(res), flush=True)
res["status_clean"] = tw("status")
changed = rnd.sample(files, 50)
for p, n in changed:
    with open(os.path.join(WORK, p), "r+b") as f:
        f.seek(rnd.randrange(0, n - 65536)); f.write(rnd.randbytes(65536))
res["status_50_changed"] = tw("status")
res["add_50_changed"] = tw("add", "--all"); res["commit_50_changed"] = tw("commit", "-q", "-m", "edit 50")
res["repo_bytes_after_edit"] = size(os.path.join(WORK, ".takewhale"))
res["log"] = tw("log", "--oneline")
big = max(files, key=lambda x: x[1])[0]
want = hashlib.sha256(open(os.path.join(WORK, big), "rb").read()).hexdigest()
os.remove(os.path.join(WORK, big))
res["restore_largest"] = tw("restore", "--yes", "--", big)
res["restore_exact"] = hashlib.sha256(open(os.path.join(WORK, big), "rb").read()).hexdigest() == want
res["restored_file_mb"] = round(os.path.getsize(os.path.join(WORK, big)) / 1e6)
res["verify"] = tw("verify")
json.dump(res, open(OUTJ, "w"), indent=1)
print(json.dumps(res), flush=True)
