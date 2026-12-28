#!/usr/bin/env python3
"""Push / clone / pull benchmark against a running takewhale-server.

Usage: transfer.py TAKEWHALE_BIN SERVER_URL SERVER_DATA_DIR DATA_DIR WORK_DIR RESULTS_JSON dataset [dataset ...]
For each dataset (DATA_DIR/<ds>/vNN): commit all versions but the last, push them, clone (full and --partial),
then commit and push the last version and pull it into the full clone. Records time, peak RSS of each
command (os.wait4; this parent process stays small), bytes over loopback (/proc/net/dev "lo" rx delta),
and bytes on the server. The last version pulled into the clone is checked by SHA-256.
Loopback has no bandwidth or latency limit: the times show Takewhale's own work, not a real network.
"""
import hashlib, json, os, shutil, subprocess, sys, time

BIN, URL, SRV, DATA, WORK, OUTJ = sys.argv[1:7]
ENV = dict(os.environ, TAKEWHALE_AUTHOR_NAME="Bench", TAKEWHALE_AUTHOR_EMAIL="bench@example.com", NO_COLOR="1")


def lo_bytes():
    for line in open("/proc/net/dev"):
        if line.strip().startswith("lo:"):
            return int(line.split(":")[1].split()[0])


def tw(cwd, *args):
    t0, b0 = time.time(), lo_bytes()
    with open("/tmp/tw_transfer_out.txt", "w+") as o:
        p = subprocess.Popen([BIN, *args], cwd=cwd, env=ENV, stdout=o, stderr=subprocess.STDOUT)
        _, st, ru = os.wait4(p.pid, 0)
        o.seek(0); text = o.read()
    if os.waitstatus_to_exitcode(st):
        raise SystemExit(f"takewhale {' '.join(args)} failed:\n{text[-2000:]}")
    return {"s": round(time.time() - t0, 2), "wire_mb": round((lo_bytes() - b0) / 1e6, 1), "peak_mb": round(ru.ru_maxrss / 1024)}


def size(d):
    return sum(os.path.getsize(os.path.join(r, f)) for r, _, fs in os.walk(d) for f in fs) if os.path.exists(d) else 0


def sha(p):
    h = hashlib.sha256()
    with open(p, "rb") as f:
        for b in iter(lambda: f.read(1 << 20), b""):
            h.update(b)
    return h.hexdigest()


def files(d):
    return sorted(os.path.relpath(os.path.join(r, f), d) for r, _, fs in os.walk(d) for f in fs if ".takewhale" not in r)


def load(repo, vdir):
    for e in os.listdir(repo):
        if e != ".takewhale":
            p = os.path.join(repo, e); shutil.rmtree(p) if os.path.isdir(p) else os.remove(p)
    shutil.copytree(vdir, repo, dirs_exist_ok=True)


results = json.load(open(OUTJ)) if os.path.exists(OUTJ) else {}
for ds in sys.argv[7:]:
    src = os.path.join(DATA, ds)
    vs = sorted(v for v in os.listdir(src) if v.startswith("v"))
    base = os.path.join(WORK, ds); shutil.rmtree(base, ignore_errors=True)
    a, b, c = (os.path.join(base, x) for x in ("author", "clone_full", "clone_partial"))
    os.makedirs(a); tw(a, "init")
    for v in vs[:-1]:
        load(a, os.path.join(src, v)); tw(a, "add", "--all"); tw(a, "commit", "-q", "-m", v)
    hist_plain = sum(size(os.path.join(src, v)) for v in vs[:-1])
    shutil.rmtree(os.path.join(SRV, ds), ignore_errors=True)
    tw(SRV, "init", os.path.join(SRV, ds))  # SETUP.md step 5: a server repo is a folder made with init
    tw(a, "remote", "add", "origin", f"{URL}/{ds}")
    srv0 = size(os.path.join(SRV, ds))
    r = {"versions_pushed_first": len(vs) - 1, "history_plain_bytes": hist_plain,
         "local_repo_bytes": size(os.path.join(a, ".takewhale"))}
    r["push_history"] = tw(a, "push", "-u", "origin", "main")
    r["server_bytes_after_push"] = size(os.path.join(SRV, ds)) - srv0
    r["clone_full"] = tw(base, "clone", f"{URL}/{ds}", b)
    r["clone_full_repo_bytes"] = size(os.path.join(b, ".takewhale"))
    r["clone_partial"] = tw(base, "clone", "--partial", f"{URL}/{ds}", c)
    r["clone_partial_repo_bytes"] = size(os.path.join(c, ".takewhale"))
    # one more version
    load(a, os.path.join(src, vs[-1])); tw(a, "add", "--all"); tw(a, "commit", "-q", "-m", vs[-1])
    srv1 = size(os.path.join(SRV, ds))
    r["new_version_plain_bytes"] = size(os.path.join(src, vs[-1]))
    r["push_one_version"] = tw(a, "push")
    r["server_growth_one_version"] = size(os.path.join(SRV, ds)) - srv1
    r["pull_one_version"] = tw(b, "pull")
    want = {f: sha(os.path.join(src, vs[-1], f)) for f in files(os.path.join(src, vs[-1]))}
    got = {f: sha(os.path.join(b, f)) for f in files(b)}
    r["pulled_version_exact"] = want == got
    results[ds] = r
    print(ds, json.dumps(r), flush=True)
    json.dump(results, open(OUTJ, "w"), indent=1)
    shutil.rmtree(base, ignore_errors=True)
