#!/usr/bin/env python3
"""Store the same version histories in Git LFS and in plain Git, for comparison with Takewhale.

Usage: gitcmp.py DATA_DIR WORK_DIR RESULTS_JSON dataset [dataset ...]
Git LFS: every file is tracked by LFS; size = whole .git folder (LFS keeps one full object per changed
version, which is also what an LFS server stores). Plain Git: files committed as normal blobs, then
`git gc` (default settings, which delta-compress blobs under core.bigFileThreshold = 512 MiB); size = .git.
Versions identical to the one before are skipped, as in bench.py.
"""
import hashlib, json, os, shutil, subprocess, sys, time

DATA, WORK, OUTJ = sys.argv[1:4]
ENV = dict(os.environ, GIT_AUTHOR_NAME="Bench", GIT_AUTHOR_EMAIL="bench@example.com",
           GIT_COMMITTER_NAME="Bench", GIT_COMMITTER_EMAIL="bench@example.com")


def git(cwd, *a):
    t = time.time()
    p = subprocess.run(["git", *a], cwd=cwd, env=ENV, capture_output=True, text=True)
    if p.returncode:
        raise SystemExit(f"git {' '.join(a)} failed:\n{p.stderr[-1500:]}")
    return time.time() - t


def size(d):
    return sum(os.path.getsize(os.path.join(r, f)) for r, _, fs in os.walk(d) for f in fs)


def files(d):
    return sorted(os.path.relpath(os.path.join(r, f), d) for r, _, fs in os.walk(d) for f in fs)


def sha(p):
    return hashlib.sha256(open(p, "rb").read()).hexdigest()


res = json.load(open(OUTJ)) if os.path.exists(OUTJ) else {}
for ds in sys.argv[4:]:
    src = os.path.join(DATA, ds)
    vs, prev = [], None
    for v in sorted(x for x in os.listdir(src) if x.startswith("v")):
        cur = {f: sha(os.path.join(src, v, f)) for f in files(os.path.join(src, v))}
        if cur != prev:
            vs.append(v)
        prev = cur
    out = {"versions": len(vs), "plain_total": sum(size(os.path.join(src, v)) for v in vs)}
    for mode in ("lfs", "git"):
        repo = os.path.join(WORK, f"{ds}-{mode}")
        shutil.rmtree(repo, ignore_errors=True); os.makedirs(repo)
        git(repo, "init", "-q")
        if mode == "lfs":
            git(repo, "lfs", "install", "--local")
            git(repo, "lfs", "track", "*.*")
            git(repo, "add", ".gitattributes")
        t = 0.0
        for v in vs:
            for e in os.listdir(repo):
                if e not in (".git", ".gitattributes"):
                    p = os.path.join(repo, e); shutil.rmtree(p) if os.path.isdir(p) else os.remove(p)
            shutil.copytree(os.path.join(src, v), repo, dirs_exist_ok=True, copy_function=shutil.copy)  # new mtimes, so git sees every change
            t += git(repo, "add", "-A") + git(repo, "commit", "-q", "-m", v)
        r = {"repo_bytes": size(os.path.join(repo, ".git")), "add_commit_s": round(t, 1)}
        if mode == "git":
            r["gc_s"] = round(git(repo, "gc", "-q"), 1)
            r["repo_bytes_after_gc"] = size(os.path.join(repo, ".git"))
        out[mode] = r
        shutil.rmtree(repo, ignore_errors=True)
    res[ds] = out
    print(ds, json.dumps(out), flush=True)
    json.dump(res, open(OUTJ, "w"), indent=1)
