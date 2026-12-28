#!/usr/bin/env python3
"""Peak memory of plain Git (add/commit and git gc) on one version history.

Usage: gitmem.py DATA_DIR WORK_DIR dataset
Commits DATA_DIR/<dataset>/vNN in order into a new repo under WORK_DIR, then runs `git gc`; prints the
peak RSS of the largest add/commit and of git gc (os.wait4; this process stays small).
"""
import os, shutil, subprocess, sys, time

DATA, WORK, ds = sys.argv[1:4]
src = os.path.join(DATA, ds); repo = os.path.join(WORK, f"{ds}-mem")
E = dict(os.environ, GIT_AUTHOR_NAME="B", GIT_AUTHOR_EMAIL="b@example.com", GIT_COMMITTER_NAME="B", GIT_COMMITTER_EMAIL="b@example.com")


def run(*a):
    p = subprocess.Popen(["git", *a], cwd=repo, env=E, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    _, s, ru = os.wait4(p.pid, 0)
    return ru.ru_maxrss // 1024


shutil.rmtree(repo, ignore_errors=True); os.makedirs(repo); run("init", "-q"); pk = 0
for v in sorted(x for x in os.listdir(src) if x.startswith("v")):
    for e in os.listdir(repo):
        if e != ".git":
            p = os.path.join(repo, e); shutil.rmtree(p) if os.path.isdir(p) else os.remove(p)
    shutil.copytree(os.path.join(src, v), repo, dirs_exist_ok=True, copy_function=shutil.copy)
    pk = max(pk, run("add", "-A"), run("commit", "-q", "-m", v))
t = time.time(); g = run("gc", "-q")
print(ds, "git add/commit peak", pk, "MB; git gc peak", g, "MB in", round(time.time() - t), "s")
shutil.rmtree(repo)
