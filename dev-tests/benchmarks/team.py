#!/usr/bin/env python3
"""Many people at once against one takewhale-server (no logins).

Usage: team.py TAKEWHALE_BIN SERVER_BIN DATA_DIR WORK_DIR RESULTS_JSON [people=8] [rounds=5] [max_tries=20]
1. Sync: each person owns one 19 MB GLB. All people at the same time, for each round: change a 256 KiB
   region of their file, add, commit, push; if the push is refused because the server moved on,
   `pull --rebase` and push again (up to 20 tries). At the end a fresh clone must hold every person's
   last version byte for byte, and the history must hold every commit.
2. Locks: all people try `lock create` on one shared file at the same moment; exactly one should win.
   Then someone else changes that file and pushes; the server should refuse it. Then the lock is released
   and a second person can take it.
"""
import concurrent.futures as cf, hashlib, json, os, random, shutil, subprocess, sys, threading, time

BIN, SRV_BIN, DATA, WORK, OUTJ = sys.argv[1:6]
P = int(sys.argv[6]) if len(sys.argv) > 6 else 8
R = int(sys.argv[7]) if len(sys.argv) > 7 else 5
CAP = int(sys.argv[8]) if len(sys.argv) > 8 else 20  # most push tries before giving up
PORT = 3100
URL = f"http://127.0.0.1:{PORT}/team"


def env(name):
    return dict(os.environ, TAKEWHALE_AUTHOR_NAME=name, TAKEWHALE_AUTHOR_EMAIL=f"{name}@example.com", NO_COLOR="1")


def tw(cwd, name, *args, ok=True):
    t = time.time()
    p = subprocess.run([BIN, *args], cwd=cwd, env=env(name), capture_output=True, text=True)
    if ok and p.returncode:
        raise RuntimeError(f"{name}: takewhale {' '.join(args)} failed:\n{(p.stdout + p.stderr)[-1500:]}")
    return p.returncode, p.stdout + p.stderr, time.time() - t


def sha(p):
    return hashlib.sha256(open(p, "rb").read()).hexdigest()


shutil.rmtree(WORK, ignore_errors=True)
srvdir = os.path.join(WORK, "server"); os.makedirs(os.path.join(srvdir, "repos"))
srv = subprocess.Popen([SRV_BIN, "--port", str(PORT), "--data-dir", os.path.join(srvdir, "repos")],
                       cwd=srvdir, stdout=open(os.path.join(WORK, "server.log"), "w"), stderr=subprocess.STDOUT)
time.sleep(2)
try:
    tw(srvdir, "admin", "init", os.path.join(srvdir, "repos", "team"))
    seed = os.path.join(WORK, "seed"); os.makedirs(os.path.join(seed, "shared")); tw(seed, "lead", "init")
    base = os.path.join(DATA, "glb", "v01", "scene.glb")
    for i in range(P):
        shutil.copy(base, os.path.join(seed, f"artist{i}.glb"))
    shutil.copy(base, os.path.join(seed, "shared", "hero.glb"))
    tw(seed, "lead", "add", "--all"); tw(seed, "lead", "commit", "-q", "-m", "start")
    tw(seed, "lead", "remote", "add", "origin", URL); tw(seed, "lead", "push", "-u", "origin", "main")
    people = [f"artist{i}" for i in range(P)]
    dirs = {n: os.path.join(WORK, n) for n in people}
    for n in people:
        tw(WORK, n, "clone", URL, dirs[n])

    # ---- 1. sync
    stats, last = {n: [] for n in people}, {}
    start = threading.Barrier(P)

    def work(n):
        rnd = random.Random(n); f = os.path.join(dirs[n], f"{n}.glb")
        start.wait()
        for r in range(R):
            data = bytearray(open(f, "rb").read())
            off = rnd.randrange(0, len(data) - 262144)
            data[off:off + 262144] = rnd.randbytes(262144)
            open(f, "wb").write(data)
            tw(dirs[n], n, "add", "--all"); tw(dirs[n], n, "commit", "-q", "-m", f"{n} round {r}")
            t0, tries, errors = time.time(), 0, []
            while True:
                tries += 1
                code, out, _ = tw(dirs[n], n, "push", ok=False)
                if code == 0:
                    break
                errors.append(out.strip().splitlines()[-1][:160] if out.strip() else f"exit {code}")
                if tries >= CAP:
                    raise RuntimeError(f"{n}: push still refused after {CAP} tries: {errors[-3:]}")
                tw(dirs[n], n, "pull", "--rebase")
            stats[n].append({"round": r, "tries": tries, "s_until_pushed": round(time.time() - t0, 2), "refusals": errors})
        last[n] = sha(f)

    t_all = time.time()
    with cf.ThreadPoolExecutor(P) as ex:
        list(ex.map(work, people))
    sync_s = round(time.time() - t_all, 1)
    check = os.path.join(WORK, "check"); tw(WORK, "lead", "clone", URL, check)
    exact = all(sha(os.path.join(check, f"{n}.glb")) == last[n] for n in people)
    _, log, _ = tw(check, "lead", "log", "--oneline")
    commits = sum(1 for l in log.splitlines() if " round " in l)
    rounds = [x for n in people for x in stats[n]]
    refusal_kinds = sorted({e for x in rounds for e in x["refusals"]})

    # ---- 2. locks
    barrier = threading.Barrier(P)

    def try_lock(n):
        tw(dirs[n], n, "pull", "--rebase")
        barrier.wait()
        code, out, _ = tw(dirs[n], n, "lock", "create", "shared/hero.glb", ok=False)
        return n, code, out.strip().splitlines()[-1][:160] if out.strip() else ""

    with cf.ThreadPoolExecutor(P) as ex:
        lock_results = list(ex.map(try_lock, people))
    winners = [n for n, c, _ in lock_results if c == 0]
    other = next(n for n in people if n not in winners)
    hf = os.path.join(dirs[other], "shared", "hero.glb")
    d = bytearray(open(hf, "rb").read()); d[1000:2000] = b"\x01" * 1000; open(hf, "wb").write(d)
    tw(dirs[other], other, "add", "--all"); tw(dirs[other], other, "commit", "-q", "-m", "edit hero while locked")
    code, out, _ = tw(dirs[other], other, "push", ok=False)
    push_refused = code != 0
    holder = winners[0] if winners else None
    unlock_code = tw(dirs[holder], holder, "lock", "unlock", "shared/hero.glb", ok=False)[0] if holder else None
    relock_code = tw(dirs[other], other, "lock", "create", "shared/hero.glb", ok=False)[0]
    res = {"people": P, "rounds_each": R, "file_mb": round(os.path.getsize(base) / 1e6, 1),
           "sync": {"total_s": sync_s, "pushes": len(rounds), "first_try_pushes": sum(1 for x in rounds if x["tries"] == 1),
                    "max_tries": max(x["tries"] for x in rounds),
                    "avg_s_until_pushed": round(sum(x["s_until_pushed"] for x in rounds) / len(rounds), 2),
                    "max_s_until_pushed": max(x["s_until_pushed"] for x in rounds),
                    "commits_in_history": commits, "fresh_clone_exact": exact, "refusal_messages": refusal_kinds},
           "locks": {"winners": winners, "results": lock_results, "others_push_refused": push_refused,
                     "push_refusal_message": out.strip().splitlines()[-1][:200] if out.strip() else "",
                     "holder_unlock_ok": unlock_code == 0, "second_person_lock_ok": relock_code == 0},
           "per_person": stats}
    json.dump(res, open(OUTJ, "w"), indent=1)
    print(json.dumps({k: v for k, v in res.items() if k != "per_person"}, indent=1))
finally:
    srv.terminate(); srv.wait()
