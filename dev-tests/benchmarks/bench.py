#!/usr/bin/env python3
"""Measure Takewhale repository size against plain copies of every version.

Usage: bench.py TAKEWHALE_BIN DATA_DIR WORK_DIR RESULTS_DIR dataset [dataset ...]
Run one dataset per process if you want per-dataset peak memory (ru_maxrss is the
largest single child process so far).
For each dataset: init a repo, then for vNN in order copy that version's files into
the working folder, `add --all`, `commit`, `tag vNN`; then `gc --repack --yes`; then
restore every version from the repo and check each file's SHA-256 against the original.
"""
import hashlib, json, os, resource, shutil, subprocess, sys, time

BIN, DATA, WORK, RES = sys.argv[1:5]
ENV = dict(os.environ, TAKEWHALE_AUTHOR_NAME="Bench", TAKEWHALE_AUTHOR_EMAIL="bench@example.com", NO_COLOR="1")


def tw(repo, *args):
    t = time.time()
    p = subprocess.run([BIN, *args], cwd=repo, env=ENV, capture_output=True, text=True)
    if p.returncode:
        raise SystemExit(f"takewhale {' '.join(args)} failed ({p.returncode}):\n{p.stdout[-2000:]}\n{p.stderr[-2000:]}")
    return time.time() - t, p.stdout


def tree_size(d):
    return sum(os.path.getsize(os.path.join(r, f)) for r, _, fs in os.walk(d) for f in fs)


def files_of(d):
    return sorted(os.path.relpath(os.path.join(r, f), d) for r, _, fs in os.walk(d) for f in fs)


def sha(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def clear_worktree(repo):
    for e in os.listdir(repo):
        if e != ".takewhale":
            p = os.path.join(repo, e)
            shutil.rmtree(p) if os.path.isdir(p) else os.remove(p)


def run(ds):
    src = os.path.join(DATA, ds)
    versions = sorted(v for v in os.listdir(src) if v.startswith("v"))
    repo = os.path.join(WORK, ds)
    shutil.rmtree(repo, ignore_errors=True); os.makedirs(repo)
    tw(repo, "init")
    rows, plain_total, commit_time = [], 0, 0.0
    prev, skipped, kept = None, [], []
    for v in versions:
        cur = {f: sha(os.path.join(src, v, f)) for f in files_of(os.path.join(src, v))}
        if cur == prev:
            skipped.append(v); continue  # identical to the last saved version: nobody saves it twice
        prev = cur; kept.append(v)
        clear_worktree(repo)
        shutil.copytree(os.path.join(src, v), repo, dirs_exist_ok=True)
        vsize = tree_size(os.path.join(src, v)); plain_total += vsize
        t1, _ = tw(repo, "add", "--all")
        t2, _ = tw(repo, "commit", "-q", "-m", v)
        tw(repo, "tag", "create", v)
        commit_time += t1 + t2
        rows.append({"version": v, "version_bytes": vsize, "plain_total": plain_total,
                     "repo_bytes": tree_size(os.path.join(repo, ".takewhale")), "add_commit_s": round(t1 + t2, 2)})
    before_gc = rows[-1]["repo_bytes"]
    tg, gc_out = tw(repo, "gc", "--repack", "--yes")
    after_gc = tree_size(os.path.join(repo, ".takewhale"))
    # integrity: every version restores byte-for-byte
    bad = []
    for v in kept:
        clear_worktree(repo)
        names = files_of(os.path.join(src, v))
        tw(repo, "restore", "--source", v, "--yes", "--", *names)
        want = {f: sha(os.path.join(src, v, f)) for f in names}
        got = {f: sha(os.path.join(repo, f)) for f in files_of(repo) if not f.startswith(".takewhale")}
        if want != got:
            bad.append(v)
    peak_mb = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss / 1024
    first_v = rows[0]["repo_bytes"]
    out = {"dataset": ds, "versions": len(kept), "skipped_identical": skipped, "gc_output_tail": gc_out[-600:], "version1_bytes": rows[0]["version_bytes"],
           "last_version_bytes": rows[-1]["version_bytes"], "plain_total": plain_total,
           "repo_after_v1": first_v, "repo_before_gc": before_gc, "repo_after_gc": after_gc,
           "saved_pct_before_gc": round(100 * (1 - before_gc / plain_total), 1),
           "saved_pct_after_gc": round(100 * (1 - after_gc / plain_total), 1),
           "avg_new_version_pct_of_file_after_gc": None,
           "add_commit_total_s": round(commit_time, 1), "gc_s": round(tg, 1), "peak_rss_mb": round(peak_mb),
           "all_versions_restore_exact": not bad, "failed_restores": bad, "per_version": rows}
    # cost of each extra version after the first, measured before gc (gc changes the whole layout)
    extra = (before_gc - first_v) / max(1, len(kept) - 1)
    avg_file = plain_total / len(kept)
    out["avg_extra_version_pct_of_file_before_gc"] = round(100 * extra / avg_file, 1)
    out["first_version_stored_pct"] = round(100 * first_v / rows[0]["version_bytes"], 1)
    del out["avg_new_version_pct_of_file_after_gc"]
    os.makedirs(RES, exist_ok=True)
    with open(os.path.join(RES, f"{ds}.json"), "w") as f:
        json.dump(out, f, indent=1)
    print(json.dumps({k: v for k, v in out.items() if k != "per_version"}), flush=True)
    shutil.rmtree(repo, ignore_errors=True)


for ds in sys.argv[5:]:
    run(ds)
