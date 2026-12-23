# P0 and P1 fixes for v0.9: implementation plan

## Context

The full review of 2026-12-23 (tip `0c83e44e`) found problems that lose work, open protected data or stop the server. This plan fixes all 14 P0 and 35 P1 findings before 0.9.0. The code has not changed since the review, so its line numbers are valid.

**Sources, read by every worker for its own IDs only:** `docs/reports/2026-12-23-full-review.md`; corrected fixes in `docs/reports/2026-12-23-full-review-proof/findings/12-second-check-server.md` and `13-second-check-data.md` (they win over the older files); scripts in `.../tools/proof_*.py`.

**User decisions, 2026-12-23:** T4 goes out after all fixes. `download` refuses an existing file and gets `--force`. The manual gets the A12 note.

**Changes against the handover batches (six code batches instead of eight):**
- S6 and S3 move to the server batch. They edit the same files as X2, S14 and S1.
- G6 moves next to D3 and D13 (`add.rs`). D13 moves next to X4 (`checkout.rs`).
- Command safety and transfer become one batch of small fixes.
- P0 and P1 of one file are fixed together. Both must ship in 0.9.0, so a separate P0 round would only double builds and reviews.

## Batches

| Batch | P0 | P1 | Main files |
|---|---|---|---|
| **A Server** | X3 S1 X7 X2 S6 | S2 S14 S7 S3 | `takewhale-security/src/auth/`, `takewhale-server/src/{security,locks}.rs`, `handlers/{mod,repo,transfer,admin}.rs`, `versioning/refs.rs`, `protocol/client/pull.rs` |
| **B Content and paths** | D3+D4, X4 (D5, D6) | D13 G6 | `versioning/odb/chunks.rs`, `chunking/formats.rs`, `checkout.rs`, `cli/commands/add.rs`; path check only in `stash.rs`, `sparse_checkout.rs` |
| **C Branch and files together** | C9 | C3 C10 D12 (= C8, U2) | `cli/worktree_guard.rs`, `commands/{merge,pull,rebase,cherrypick,revert,reset}.rs` |
| **D Commands and transfer** | G1 G2 T1 | G3 G4 C1 G13 G16 N1 N2 C12 G12 | `commands/{push,commit,download,branch,verify,status,diff}.rs`, `cli/encryption.rs`, `protocol/client/push.rs`, `versioning/{streaming_pack,fsck}.rs`, `media/psd.rs`, `Cargo.lock` |
| **E gc and stash** | D1 | C2 D7 D11 C5 C6 C7, A12 note | `commands/{gc,stash}.rs`, `versioning/atomic_write.rs`, `book/` |
| **F Desktop** | | U1 U3 U4 H2-H7 L1 L2 | `ui/src/`, `takewhale-desktop/src/` |
| **G CI** | T4 | | `.github/workflows/ci.yml` |

```mermaid
graph LR
  A[A Server] --> B[B Content and paths] --> C[C Branch and files] --> D[D Commands, transfer] --> E[E gc and stash] --> R[Final review, all suites] --> G[G CI] --> P[User pushes]
  F[F Desktop, written beside A-E] --> R
  A -. "typed ref read" .-> D
  B -. "path check, hash check" .-> E
```

Neighbouring batches share no source file, so the next one can be written while the current one builds.

## Where the fixes sit

```
artist folder --add--> chunk+hash --> objects --push--> server --clone--> folder
   G6 D13 D3 D4        G16 C12        N1 N2 G1 G3     X3 X7 X2 S1     S6 S3 X4
   commit G4   merge/pull/abort C9 D12 C3 C10   stash C5-C7   gc D1 D7 C2 D11
```

## The main fixes, before and after

```
A  before: read-only key --> gets owner's rights --> can write, delete
   after:  read-only key --> rights of key AND owner --> 403
   before: clone --> load ALL small files in memory --> send
   after:  clone --> at most 16 in work, cache limited --> send

B  before: file changes during add --> saved broken --> "success"
   after:  hash saved bytes --> differs? --> refuse, nothing saved
   before: crafted version --> writes into .takewhale
   after:  one path check --> refused before first write

C  before: move branch --> write files --X file locked --> half old, "up to date"
   after:  write files --X file locked --> branch not moved --> retry finishes
   before: cancel merge --> resets ALL files --> unsaved edits lost
   after:  cancel merge --> resets only files the merge touched

D  before: push --delete --dry-run --> really deletes
   after:  push --delete --dry-run --> prints, stops
   before: download --> writes over your file
   after:  download --> temporary file --> rename (existing file needs --force)

E  before: list unreadable --> "nothing to protect" --> gc deletes
   after:  list unreadable --> gc stops, says how to repair

F  before: restart --> stopped undo cannot be continued or abandoned
   after:  restart --> state read from status --> both work
```

## A12: why gc must not run in a server folder

```
Artist pushes                 Server                       gc in server folder
     |                          |                1. lists what branches use; old X unused
     |-- "do you have X?" ----->|                                 |
     |<- "yes, skip upload" ----|                                 |
     |                          |                2. deletes X (lock not shared)
     |-- "move branch" -------->| branch needs X, X is gone       |
  "success"            next clone fails
```

`gc` protects itself with `chunks.lock`, which the server never takes. The one-hour grace period does not help, because X is old and reuse does not refresh its age. This comes from reading the code; the sequence was not reproduced. `gc` on an artist's own PC stays supported. v0.9 gets only the manual warning, so server storage keeps growing; a cleanup inside the server is v0.10 work.

## How each batch runs

1. **Write.** Sonnet `precision-implementer` agents: two for A, B, D and E, one for C and F, with separate files. They write tests and fixes and never run cargo. Never more than 3 agents at once.
2. **Overlap.** The next batch is written in one extra git worktree (`D:\own\saas\tw-next`), used for editing only. Its patch is applied to the main tree after the current batch is committed. This keeps half-written code out of a running build, and avoids stale binaries in the shared `target/`.
3. **Red.** Apply the tests alone, run them, save the output. Test through the command line or HTTP where possible, so the tests compile on old code. The `proof_*.txt` files already show the old behaviour for findings marked "run".
4. **Green.** Apply the fixes, run the affected tests, rerun the matching proof script. Save all of it in `docs/reports/2026-12-23-fixes-proof/<batch>/`.
5. **Review while green runs.** One fresh Opus reviewer per batch gets the diff and finding rows only: `security-engineer` for A, `rust-architect` for B, C and E, `code-reviewer` for D and F. It must answer: "Does the test fail if the fix is reverted?" and "Which sibling path has the same flaw?" Loop until APPROVE. `gate-auditor` runs only for tests with no red run.
6. **Gate and commit.** Run the full affected suites once, after approval. Commit locally, then run `graphify update .`.

**Avoiding repeated work:**
- I read the code for these designs while planning: X3 X7 S6 S3 S14, D3 D13 X4, C9 D12, G1 G3 N2, D1 C5 C6 C7. The others rest on the review and its second check; their worker first reads the named lines, once. Workers implement and do not investigate again. If the code contradicts a design, the worker stops and reports; it does not invent another.
- A worker gets this plan's section for its batch and its own finding rows, nothing else. It returns a diff summary and open risks.
- One red run and one green run per batch, not per finding. One full gate, only after the review approves.
- Shared pieces are built once: typed reference read (A, used by D and E), path check (B, used by stash and sparse checkout), hash check (B, covers stash), stopped-step function (C, four commands).
- A follow-up for an author goes to the same agent, which still has the context; a review never does. Long output goes through `ctx_execute`.

## Review loop (user, 2026-12-23: "make sure the review loops are done properly")

No batch is committed until every line is true:
1. Red output exists, and each failure is for the right reason. A test that passes on old code is listed as a guard; a guard or a test without a red run is broken on purpose by `gate-auditor`.
2. The reviewer is not the author, gets the diff and requirements, and answers both standard questions (test fails if the fix is reverted; sibling paths) and the memory question.
3. Every finding gets a line in the ledger: fixed, or refused with evidence. Critical, Important and Minor alike. Nothing is dropped silently.
4. Points the orchestrator told a reviewer to skip are listed in the ledger too, so the final reviewer can disagree.
5. After fixes a NEW reviewer, never one from an earlier round of this change, reads the whole diff and judges first. Only after its verdict it gets the earlier findings and checks each one. Repeat with another new reviewer until APPROVE. "Fixed" from the author does not count.
6. The approved diff is the committed diff. Its hash is written down at APPROVE; any later code change reopens the review.
7. Full suites run after APPROVE, on that diff.
8. At the end a fresh Opus reviewer reads the whole branch and the ledger.

Ledger: `docs/reports/2026-12-23-fixes-proof/review-ledger.md`

## Design per batch

### A Server
- **X3:** permissions are plain strings, so the fix is a simple filter. In `middleware.rs:164`, for API keys only, keep the key's rights that the live user also has; sign-in tokens keep today's behaviour. In `mod.rs:139`, a grant counts for an API key only if `has_permission(required)` is also true. In `create_key` (`admin.rs:370`), an API-key caller can pass on only its own rights, also when creating for someone else. `change_password` and key removal refuse a key with fewer rights than its owner.
- **X7:** `path_validation_middleware` (`security.rs:378`) gets server state. Resolve the first path part with `canonicalize` and refuse only if its last component differs from the request in capitals alone. Traps: a linked project folder has another name and must keep working; a missing folder passes through, so `/auth` and `/health` work and an unknown name still gives 404. `validate_repo_name` also refuses a trailing dot.
- **X2:** `update_refs` accepts only `refs/...` names that pass one shared check in `versioning/refs.rs`. `refs/tag-meta/` must still work.
- **S14, and base for G4:** add one typed read in `refs.rs`: found, absent, or error. An empty file is an error. Use it in `validate_ref_update` and `get_refs`. Leave the other `read` callers alone.
- **S1, S2:** compare parsed ids. Removing an object needs `repo:write`, and only bytes read in full with a wrong hash count as damage. Separate the decompression fallback (`odb/chunks.rs:3041`) from real damage.
- **S7:** only "not found" means no locks. The error names file and line.
- **S6, two parts.** (1) Handle each object inside the `while let` loop at `mod.rs:1236` and drop `batch_results`; at most 16 objects are then held. (2) The object cache still fills up to 512 MB **per open project** (`odb/mod.rs:44`). `ObjectDatabase::one_pass` (`chunks.rs:2921`) already exists to read without filling it, but the clone reads each small file twice (walk, then send), so without the cache it reads storage twice. Decide by measurement, with no extra build: clone from the local S3 store with `TAKEWHALE_ODB_CACHE_MB` at default and at 0. At most 10% slower at 0: wrap both the walk and the spawned sender in `one_pass`. Otherwise keep the cache and its 512 MB limit.
- **S3:** replace the `X-Chunked-Objects` header with a body prefix: version byte, count, raw 32-byte ids, then the pack. Change the server and both client readers (`pull.rs:468`, `:729`). No old-format fallback (pre-production).

### B Content and paths
- **D3:** chunks pass one loop in file order (`chunks.rs:1945`). Hash them there, and before the manifest is saved compare hash and total length with `file_oid` and `file_size`. No second read of the file. `add` and `stash` both use this function. On a mismatch: "the file changed while it was being added, try again", and nothing is included.
- **D4, same commit:** in the chunker, if the format-aware pieces do not cover the whole file, use normal chunking. Without it, D3 would refuse such AVI files for ever.
- **X4:** extend `worktree_path` (`checkout.rs:189`) and make it public. On every system refuse any spelling of `.takewhale`, including trailing dots or spaces, `TAKEWH~1`, and `.takewhale:` streams. On Windows also refuse any `:`; on Mac and Linux `a:b.txt` stays valid. Refuse a version in which a link is the parent of another entry, before the first write. Use the same function in `stash.rs` and `sparse_checkout.rs`.
- **D13:** checkout removes clashing old tracked paths first and never untracked files. `exists_exact` (`add.rs:342`) returns false when the last component is a real folder, so the deletion is recorded. A link to a folder still counts as present.
- **G6:** `add --force` reports errors like `add`.

### C Branch and files together
- **C9, one shared function:** give `drop_skipped_step` (`worktree_guard.rs:468`) a `target` argument. It already builds "current version plus what the step staged"; the differential checkout then goes from there to `target`, so only paths the operation changed are written. Trap: a clashing path that does not exist in `target` must stay in the built state, or its file is left on disk.

  | Caller | current version | target |
  |---|---|---|
  | `--skip` (3 places, as today) | head | head |
  | `merge --abort` (`merge.rs:596`) | `ORIG_HEAD` | `ORIG_HEAD` |
  | rebase abort (`rebase.rs:738`) | `state.new_parent` | `state.original_head` |
  | cherry-pick, revert abort (`cherrypick.rs:939`, `revert.rs:734`) | HEAD before the reset | original head |

  Then delete `drop_conflict`. Cherry-pick and revert abort also move the branch only after the files.
- **D12, files first, branch last.** Checkout replaces each file atomically, so after a locked file, Cancel or a crash every file is either old or new.
  - **Fast-forward** (`merge.rs:311-373`, `pull.rs:823-838`): swap the order. `check_exact` already accepts changed files that hold the new bytes; extend it to new untracked files with identical bytes.
  - **True merge** (`merge.rs:461`, `pull.rs:718`): `check_exact` against *their* version would be wrong, because the result is a different tree. `engine.merge` does not touch the folder, so compute first. Without clashes, write the merge version, run `check_exact` against **that**, then files, then branch. With clashes, keep today's `check` before `stop_for_conflicts`.
  - **Rebase** (`rebase.rs:401`, `:929`, `:967`): before the last checkout, save the rebase state as finished (`new_parent` = new head, nothing remaining). After a failure `rebase --continue` lands in the existing finish branch at `:928`, which then writes files before the branch. `--continue` must accept files that already hold the final bytes.
  - The app's "a retry is safe" text becomes true for merge and fast-forward. For a stopped rebase the app shows Continue and Abandon.
- **C3:** compare the file on disk for every newly staged path, not only the staged id.
- **C10:** `reset --hard` calls the existing `clear_merge_state`.

### D Commands and transfer
- **G1:** four places: the delete branch, the key upload (`push.rs:337`), repair (`:752`), and `commit -a --dry-run`. Each prints what would happen and writes nothing. **G3:** touch the tracking entry only for `refs/heads/`.
- **G2:** write to a temporary file beside the target, flush, then rename. Refuse an existing file without `--force`, for both local and remote sources. Update `book/`.
- **G4:** use the typed read from A. Only "absent" may start a first version.
- **C1:** find the stored spelling first. A change of capitals only is a rename.
- **G13:** `verify <commit>` checks the content, except with `--quick`. Stream it with `stream_object_to` into a sink inside `one_pass`; never `read`, which loads a whole large file. **G16:** list the file as "could not be read"; `status` itself still succeeds.
- **N1:** delete `streaming_pack.rs:138-161`. **N2:** move the limit formula of `data_plane_upload_client_builder` (`client/mod.rs:482`) into one function, and use it for a **signed-in** client. Set both the read limit and the total limit; the read limit of 300 seconds is what fires today.
- **C12:** `catch_unwind` around the PSD library. **G12:** ask the configured storage, ignore `LAYOUT`, treat an error as "not empty".
- **T1:** `cargo update -p serde_json --precise 1.0.157` (now 1.0.151).

### E gc and stash
- **D1:** `gc.rs:602` marks the tag id first, so the walk at `:624` sees it as done and skips the history. Move the insert into the `Some(tag)` branch, and stop gc if the object cannot be read.
- **D7, C2:** the same block skips unreadable references (`if let Ok(...)` at `:571`, `:576`, `:593`), and `stash_roots` (`:762`) does too. Use the typed read from A: only "absent" means nothing to protect; otherwise stop, name the file and say how to repair it. Write the stash list atomically.
- **D11:** never remove the target; retry the rename with a pause.
- **C5:** no format change needed. The stash tree starts as a copy of HEAD, so remove deleted paths from it (missing on disk, or staged as deleted). Apply then deletes what the base version has and the stash lacks. A stash with only deletions is not "no changes". Trap: files hidden by sparse checkout are not deletions.
- **C6:** skip ignored files when collecting (`:361`). Give the clean-up at `:514` `with_tracked_paths(HEAD paths + stashed paths)`; today it has no limit and sweeps the folder.
- **C7:** in `paths_at_risk` (`:691`), compare with the version the stash was taken on, not with HEAD. A newer committed file then counts as at risk, and the existing `--force` overrides.
- **A12:** a short note in `book/`: server storage is not freed, and `gc` must not run in a server folder.

### F Desktop
- **U1:** build the stopped state from the status report. **U4:** drop a result when the open project has changed, with one shared helper for `undo`, `merge`, `advanced` and `sync`. **U3:** send paths in batches as Include does, and report what earlier batches did.
- **H2-H7, L1, L2:** as in report section 7. All are small style or text changes. Check with pictures at 1024 wide, in both themes.

### G CI
- **T4:** add the release branch to the `ci.yml` triggers. Commit it last. **Risk accepted by this order:** Mac and Linux failures appear only after the final push, so keep time for one repair round before the release.

## Current and expected

| Measure | Now (source) | Expected / limit |
|---|---|---|
| Server memory, clone of 200 / 400 MB small files | 430 / 831 MB, grows with the project (`proof_S6`) | no growth with project size. Without cache about 100 MB (*est*); with cache at most about 600 MB per project (*est*). Test at 400 MB and 1.2 GB |
| Clone over HTTPS, many large files | fails at a few hundred (read) | no limit from headers; test with 10,000 ids |
| File changed during `add` | saved unreadable, 3 of 3 (`proof_D3`) | refused, 0 of 3 saved |
| Time of `add`, 1 GB file | measure before B | at most 5% slower, otherwise stop and rework |
| Read-only key can write | yes (`proof_server`) | 403 |
| Storage format | | unchanged |
| Wire format | file list in a header | list in the body, with a version byte |

## Memory budget

Rule for every worker: no fix may hold a whole large file, or a list of file contents. Paths and ids are fine.

| Fix | What it holds | Limit |
|---|---|---|
| S6 | files under 5 MB, 16 at a time, plus cache | see batch A |
| S3 | 32 bytes per large file; 10,000 files = 320 KB | read piece by piece; never reserve memory from the count the server sends |
| D3 | one running hash over chunks already in memory | no extra buffer, no second read |
| S1, S2 | large files stream into a sink (already so) | keep it that way |
| G13 | one file at a time, streamed | one chunk window |
| G2, N2 | stream to or from disk | small buffers |
| D12, C9 | file lists and trees, no contents | same as today |
| C5-C7, D13 | paths and ids; large files hashed by streaming (already so) | same as today |
| G12 | needs only "is there one object?" | stop at the first real object where the storage interface allows it |
| D1, D7 | the set gc already builds | same as today |
| U3 | paths, in batches | one batch |

Proof: peak memory for S6 (server clone), D3 (`add` of a 1 GB file, before and after) and G13 (`verify` of a 1 GB file). Limit for `add`: at most 5% above today. The S6 and G13 checks stay as tests, like the existing `read_old_version_memory.rs`. The reviewer also gets the question: "Does any new code hold file contents that grow with the project?"

## Fit with the project

- **No storage format change**, so existing projects stay readable. One wire change (S3); server and client must be updated together, which is accepted before production.
- **Artist's files come first:** where a fix cannot be sure, it refuses and says what to do.
- **App and command line stay aligned:** the app runs the same commands, so C, D and E fix both. New refusals must show a clear message in the app.
- **New public surface:** only `download --force`, as you decided. No new settings, dependencies or crates.

## Integrity and regression rules

- Every stored object is hash-checked before its reference is written. No fix may delete the only good copy.
- `add` speed: time it with the batch A build before B is applied (A does not touch that code), then after B; 5 runs each, median. Memory "before" figures exist in `proof_S6.txt`. No separate baseline build.
- After B, run every file in `test-files/` (PSD, EXR, AVI, MOV, AI, Blender and the rest) through add, commit, clone and a byte compare.
- Test server access with sign-in on and off, and grants in default, `strict` and `0` modes.
- Tests most likely to break: `e2e_push_pull*`, `e2e_non_ff_push`, `e2e_lease_cas`, `e2e_partial_pack_filter`, `admin_routes_test` (A); `cli_unsafe_paths_test`, `cli_case_rename_test` (B); `cli_worktree_guard_test`, `cli_pull_interrupted_test`, `cli_conflict_state_test` (C); `cli_download_test`, `cli_machine_*`, `cli_status_golden_test` (D); `cli_gc_*`, `cli_stash_test` (E).
- One commit per batch, so a batch can be reverted alone.

## Verification

Full affected suites before each commit, one cargo command at a time, `CARGO_BUILD_JOBS=3`, never `--release`, never beside Playwright:

| Batch | Suites |
|---|---|
| A | security with `--features auth,middleware`, server, protocol, versioning, cli |
| B, C, E | versioning, cli (B also server) |
| D | cli, protocol, versioning, media, server |
| F | `pnpm --dir ui test`, vue-tsc, Playwright, desktop |
| all | `cargo clippy -- -D warnings` |

At the end: all workspace suites, all `proof_*.py` scripts again, one Opus review of the whole branch, then G. Update the report with a status per finding, and update memory and `FUTURE_TODOS.md`.

## Time

**About 7-8 hours of running time (*est*) from approval to "ready to push".** This replaces the rough 9-13 hours in the handover.

| Part | Time | Basis |
|---|---|---|
| Writing and reviews | about 1 h, half hidden behind builds | *est*, about 450,000 tokens |
| A-E, 5 x 60-75 min | 5-6 h | red and green about 20 min; gate 35-50 min (builds took 14, 18 and 32 min in the logs of 2026-12-21; about 17 min of tests; clippy) |
| F | about 40 min | guess, not measured |
| Final run and review | about 45 min | as one gate |

Each extra review round adds 10-20 minutes. Not included: Mac and Linux results after the push and their repairs, GA, QA-live. The ETA is corrected after the batch A gate.

## Limits

- Start with `git fetch` and compare with origin. Commit locally; only the user pushes. No cloud runs, no history rewrite.
- GA, QA-live and issue #232 need a separate go. P2, H1, L3, X11 and the B2/Spaces removal are outside this plan.
- First step after approval: copy this plan to `docs/superpowers/plans/2026-12-23-p0-p1-fixes.md` and keep a progress log there, so another session can continue.

## Progress log

- 2026-12-23: plan approved. Base 0c83e44e. Batches A (main tree) and F (worktree tw-next) started.
- 15:54 A: red run right (11/17 + 5/5 fail, 6 guards). Fixes applied in main tree (patch: proof/A/src.patch). Security review running (a-review).
- 15:54 F: applied in main tree, 1213 unit tests pass, vue-tsc clean. Review running (f-review). Open: mocked Playwright, pictures at 1024.
- B: written in tw-next, not built. C: being written in tw-next (c-worktree).
- Extra work for E: (1) deletes in `restore --delete-new` and partial `stash push` must refuse to go through a link, with the check in checkout.rs from B; (2) test: file replaced by a folder of the same name, stash, apply; (3) after C6 the app can always shelve "everything" without a path list (ui/src/stores/tagsStash.ts).
- 16:05 A: review round 1 CHANGES NEEDED (A-1..A-20 in the ledger). a1-access and a2-server-data fix in the main tree. S3 red run must be repeated (fixture wrote to the wrong folder).
- 16:05 F: 11 findings fixed by the author, 1233 tests pass, review round 2 running.
- 16:05 B and C: written in tw-next, not built. C also fixes cherry-pick --abort on a detached HEAD and leftovers of half-written steps.
- For the C reviewer: a killed process in the middle of a cherry-pick or revert records no state. Does running the same command again finish cleanly, or should the state be saved before the first write?
- 16:07 User: builds must never overlap. rust-analyzer.toml has a TEMPORARY `checkOnSave = false`, because its background check queued behind test builds and would run beside the tests. Never commit it; `git restore rust-analyzer.toml` at the end. No Playwright, full vitest run or timing measurement beside a build either.
- 16:12 F: review APPROVE in round 3 (patch hash 1e32eb4b57887dd7). Open before commit: one test, full UI run, Playwright mocked specs, pictures.
- For FUTURE_TODOS.md at the end: time limit for read commands in the desktop engine (a hung status keeps the action buttons off until restart).
- 16:15 A: round 2 code frozen in proof/A/src.patch (733bf3c58f1b1e86). The source is REVERSED out of the main tree for the old-code run (red2.txt); put back with `git apply docs/reports/2026-12-23-fixes-proof/A/src.no-testutils.patch`. Review round 2 reads a frozen copy.
- 16:15 D: d1-commands (G1 G2 G3 G4 C1 G13 G16) and d2-transfer (N1 N2 C12 G12) write in tw-next. T1 is mine.
- F pictures: from ui/, `SHOTS=1 pnpm e2e w5shots -g "batch F|1024 access"`, only when no cargo runs.
- 16:17 D: d1 part written. UI part of D, after F is committed (f-desktop): (1) the app downloads into a chosen folder and now gets a refusal for an existing file: show "A file with this name is already in that folder. Choose another folder." without `--force`; fix the stale comment at remoteBrowser.ts:108; (2) show files listed as `unreadable` in Changes, so the project does not look clean. A Replace button would be new public surface: user decides.
- D green run needs A's read_if_exists (A is committed first).
- 16:21 CORRECTION to 16:07: checkOnSave in rust-analyzer.toml had no effect (rust-analyzer ignores that file) and is restored. rust-analyzer is STOPPED instead (user's earlier rule for long runs); an LSP call starts it again, so check for a foreign cargo.exe before every cargo command.
- 16:21 A source is back in the main tree (733bf3c58f1b1e86). green2 running for the three server test files.
- 16:24 B, C, D frozen as separate patches in proof/{B,C,D}/src.patch (no shared files). E being written in tw-next on top (e1-gc, e2-stash): stash.rs then holds B + E, so take B from its patch.
- For the D reviewer: LocalBackend skips folders it cannot list (storage/src/local.rs:895), so key init could take such a storage for empty.
- 16:25 Watcher running: C:/Users/Admin/AppData/Local/Temp/claude/s/924690707434/scratchpad/no_ra_builds.ps1 stops only the rust-analyzer of Claude pid 5664 (file edits wake it again). End it with: touch C:/Users/Admin/AppData/Local/Temp/claude/s/924690707434/scratchpad/ra.stop. After a session restart the pid changes.
- 16:36 PAUSED, usage limit. Continue from docs/reports/2026-12-23-fixes-proof/HANDOVER.md, section PAUSED.
- 19:36 Resumed. The branch wip/p0-p1-2026-12-23 is on GitHub (public) at 739fd9c2, which adds a cloud fix for fsck --repair in encrypted projects. Local = remote. green3 running: the three server safety tests with all fixes.
- 19:40 a3-sealed writes N1-N5 and the cloud's open points in the editing-only worktree D:/own/saas/tw-a (detached at 739fd9c2). B-E stay in tw-next.
- 20:05 A round 3 reviewed by a-review3: CHANGES NEEDED (11, ledger A-R1..R11). All fixed by a3-sealed in tw-a, patch A/round3.patch, uncompiled. Round 4 review running. Full suites on 739fd9c2 running into A/suites-739.txt.
- F: 1245 unit tests pass; browser run 1144 passed, 2 tests fail in both themes because of batch F (they pass with ui/src of 0c83e44e): pill overflow at 1280, rebase decisions reset by the status. f2-desktop fixes them in the MAIN tree ui/, uncommitted.
- 20:07 RULE from the user: every review round goes to a NEW reviewer, never to the one from an earlier round of the same change. It gets the diff and requirements without earlier verdicts, judges first, and gets the earlier findings only afterwards to tick off. a-review3 did A rounds 3 and 4; round 5 needs a fresh one. The same for F: f-review did rounds 1-3, the new UI fixes need a fresh one.
- 20:20 F: f2-desktop fixed all points of the fresh review (1267 unit tests pass, 19 fail on the old source); saved as F/ui.round5.patch. New reviewer f-review-new2 on the whole batch. Browser run waits for the cargo suites.
- 20:30 F round 6: f2-desktop fixed the stopped undo and the minors (1282 unit tests pass, 14 new ones red without the fix), saved as F/ui.round6.patch. New reviewer f-review-new3.
- A round 6: new repair design in tw-a (A/round5.patch), reviewed by a-review-new2 (new).
- REVIEW RULE, second half: the reviewer who approves a batch then gets the ledger's older findings to check off, BEFORE the commit. Not done for the last three reviewers. After a round of small corrections a new reviewer checks only these and their tests.
- 20:33 REVIEW METHOD, final (user: "best token efficient one"): (1) review only code that builds and passes its own tests; (2) one full review per batch by a new reviewer, with situations to walk through; (3) later rounds by a new reviewer on the corrections, their tests and the code they touch, large changes, such as a new design, still get a full review (confirmed by the user); (4) only lost work, too wide access, a stop, or a stuck or misled artist start a new round, minor points are fixed or listed; (5) the approving reviewer checks off the older ledger findings before the commit.
- 20:35 Suites on 739fd9c2: 1782 passed so far, 2 failed, both cli_machine_w4_test with a key that has no rights (vec![]); the tests relied on X3, a3-sealed gives them real rights. Build took 26m44s.
- 20:40 Suites on 739fd9c2 done: 3561 passed, 3 failed (2 cli_machine_w4 with an empty key, 1 renamed server test), security green. 37 min in all: build 26m44s, tests about 10 min. A/run6.sh does red and green for round 6. F round 7 saved (F/ui.round7.patch), targeted browser specs running, then review by a new reviewer on F/round7-delta.patch.
- 20:47 USER DECISIONS: (1) push --repair reports failure when objects could not be repaired; (2) the engine refuses to include a clashing file that still holds clash markers, unless told otherwise (new flag on add, own error code). Changelog entry for both.
- 20:51 A/repair-exit.patch written (exit 1, code unrepairable; one unreadable local object no longer aborts the whole repair), not built. Marker refusal written in tw-next (--keep-markers, code conflict_markers); c-reset narrows it so add . still succeeds with untouched clashes. F: both 1024 layout failures corrected, :182 fix is an inference, browser rerun pending.
- 20:52 B/src.patch refreshed: 14 files incl. marker refusal (--keep-markers, conflict_markers); untouched clashes via folder or . stay undecided, exit 0. Not built. The UI must use the refusal once B is in.
- 20:52 A red run done: 15 new tests fail without the fixes, all for the right reasons (13 server, 2 tag verify; chunk_delta_write_verify.rs did not compile then, one & missing, corrected). Green run of rounds 3-6 is building.
- 20:55 Handover for a cloud session prepared: CLOUD.md, handover.sh, package handover/ (uncommitted). Refresh with handover.sh --pack at every milestone. D/src.patch collides with A/repair-exit.patch in commands/push.rs: keep both when D is rebased.
- 21:00 A GREEN: 114 of 114 tests of the affected files pass with rounds 3-6 (A/green6.txt). repair-exit.patch now also applied in tw-a. Running: A/run7.sh (repair-exit red and green, then break-1 and break-2, one at a time). F: errors_sync_status, hubs, layout_1024 rerun in both themes (F/e2e7b.txt).
- 21:02 F: errors_sync_status, hubs, layout_1024 pass in both themes, 120 of 120 (F/e2e7b.txt). Reviewers at work: a-review-new3 (round6-delta + repair-exit), f-review-new4 (round7-delta).
- 21:05 PAUSED at the user's word (session limit). repair-exit: new test red without the change (A/red7.txt), green run building (A/green7.txt). The deliberate breaks did NOT run; the patches are parked as A/break-*.patch.hold on the PC, and as handover/A/break-*.patch in the package. Reviews a-review-new3 (A) and f-review-new4 (F) stopped unfinished. Next session: start with handover/README.md (same text as CLOUD.md), section "Next steps".
- 2026-12-24 00:45 IST, cloud session: A checked (114 tests, both breaks fail every named test; 2 storage tests made to compile; clippy fix in compression). F: Skip/Abandon dialog now names ticked new files (b5e39841). B, C, D, E applied, red on old code (B 13, C 17, D 13, E 23), green, reviewed by new reviewers (B, D approved; C, E fixed in a second round), full workspace suite and clippy pass (desktop excluded, no GTK), app 1289 tests pass. Commits 63269a92 (B, with E's stash), 054aeb5b (C), 97144885 (D), 9443d469 (E), ledger 04fb62a4.
- Not run in the cloud, for the PC: Windows-only tests, the six locked-file tests and status_lists_a_file_it_cannot_read (skip as root), Playwright mocked run and pictures at 1024, S6 cache measurement, `add` timing for a 1 GB file, proof_*.py scripts, test-files/ round trip.
- Open: D-UI2 (show `unreadable` files in Changes), B-UI1 (app uses the engine's conflict_markers refusal and --keep-markers; parity.toml has it as TODO), F-CL2 (Skip of a stopped rebase/cherry-pick in SequencerPanel has no confirmation), E-4 (app hides a gc stop), the minor rows in the ledger, final whole-branch review, G (T4 CI trigger).
