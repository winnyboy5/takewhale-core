# Handover to a cloud session: P0/P1 fixes for v0.9

**Newer: read `HANDOVER-2026-12-24.md` first. Everything below is applied and kept as history.**

State: 2026-12-23, 21:05, paused because of the session limit. `INDEX.txt` gives the time and the hashes of the patches in this folder; the last lines of `plan.md` give the newest progress.

Read in this order: this file, the section of `plan.md` for the batch you work on, then the ledger rows of that batch. You do not need the conversation.

## What the user asked for
- Fix all 14 P0 and 35 P1 findings of the review of 2026-12-23, in batches A to G (see `plan.md`). Correct, small, token efficient and memory efficient, no repeated work.
- Commits are local steps on the branch; the user pushes the PC's work. GA, QA-live and issue #232 need the user's go. P2, H1, L3, X11 and the B2/Spaces removal are outside this work. Do not rewrite history up to `8162d9d6`.
- The repository is public.

## Decisions by the user
- T4 (`.github/workflows/ci.yml`) goes last, after all fixes.
- `download` refuses an existing file; `--force` overrides.
- The manual says that `gc` must not run in a server folder (A12).
- `push --repair` reports failure when something could not be repaired.
- The engine refuses a clashing file that still holds clash markers, unless told otherwise (`add --keep-markers`).
- Every review round goes to a new reviewer. After small corrections, the new reviewer checks only those corrections and their tests. Large changes get a full review again.

## Where everything is
Base of all patches: `739fd9c2` on `wip/p0-p1-2026-12-23`.

| Batch | File | State |
|---|---|---|
| A Server | `A/tw-a.patch` (rounds 3 to 6 and `repair-exit`, complete). `A/repair-exit.patch` is only for reading: it is already inside (its one line in `ui/src/lib/errorText.ts` is in `F/ui.patch`) | Rounds 3 to 6: 114 of 114 tests of the affected files pass, 15 of them fail without the fixes, for the right reasons. `repair-exit.patch`: its new test fails without the change and passes with it. The deliberate breaks were not run. Review of the last corrections was started, not finished; no approval. The new tests inside source files were never run alone |
| F Desktop | `F/ui.patch` (everything after `739fd9c2`) | 1288 unit tests pass, vue-tsc clean. Browser: 229 of 231 affected tests passed; the two layout failures at 1024 wide were corrected and `errors_sync_status`, `hubs`, `layout_1024` now pass in both themes (120 of 120). No full browser run since. Review of the last corrections was started, not finished; no approval |
| B Content and paths | `B/src.patch` | written, never built, never reviewed; includes the marker refusal |
| C Branch and files | `C/src.patch` | written, never built, never reviewed |
| D Commands and transfer | `D/src.patch` | written, never built, never reviewed |
| E gc and stash | only in `B-C-D-E.patch` | written, never built, never reviewed; `stash.rs` and `checkout.rs` hold B and E |
| G CI | nothing yet | last |

`B-C-D-E.patch` is a snapshot of B, C, D and E together, based on `0c83e44e`. Use it for E only: take the files that are not in B, C or D, and for shared files the lines that belong to E.

Checked at 20:55 on a clean `739fd9c2`: A, F, B and C apply one after the other. `D/src.patch` then collides with the `repair-exit` part of A in `crates/takewhale-cli/src/commands/push.rs` (both change the repair part): use `git apply --3way` and keep both, that is, `--dry-run` with `--repair` writes nothing, and a real repair with something left over exits 1. The two break patches fit on A.

## Next steps
1. **A:** apply `A/tw-a.patch`, build, run the tests named in `A/run6.sh` (its paths are for the PC; read it, do not run it). Also run `cli_push_rechunk_test` (`repair-exit`), and `--lib` of takewhale-server and takewhale-storage. Review by a new reviewer of `A/round6-delta.patch` and `repair-exit.patch`. After the approval the same reviewer checks off the older ledger rows of A. Then the deliberate breaks (`A/break.md`: apply one patch at a time, every named test must fail, take it out again). Then the full suites, clippy, one commit.
2. **F:** apply `F/ui.patch`, run the unit tests, then a new reviewer on `F/round7-delta.patch`, the ledger check, the full mocked browser run in both themes, pictures at 1024 wide, one commit. Check in the review: a file that a revert brought back and that was then edited is not named as lost.
3. **B, C, D, E, in this order:** apply, build, red without the source part and green with it, full review by a new reviewer who also tries the real tool, one commit each. Full suites once after B and C, once after D and E.
   - Measure `add` of a 1 GB file before B: time and memory, 5 runs, median. Limit: 5 % more.
   - After B the desktop app uses the refusal `conflict_markers` for its question and sends `--keep-markers`; its own check of the markers goes away.
   - C, for the reviewer: cancelling must not touch unrelated edited files; `reset .` and clash markers; a plain `commit` has no check for undecided files of its own.
   - D also needs `cargo update -p serde_json --precise 1.0.157`, a text in the app for the code `file_exists`, and the `unreadable` files shown in Changes.
   - E: the app only logs a failed `gc --auto`; `fsck` ignores unreadable state files; tests are missing for an unparsable tree and for bytes that change during a push.
4. **Final:** all suites, one review of the whole branch, status per finding, `FUTURE_TODOS.md`, then G.

## Rules that must hold
- No storage format change. No fix may hold a whole large file, or file contents that grow with the project.
- One cargo command at a time, test profile, never `--release`. Never bypass the pre-commit hook. A subject starting with "wip:" is refused: use `chore(scope): WIP ...`.
- A test counts only if it fails without its fix, for the right reason.
- New public options, commands or Tauri commands are shown to the user, not decided.

## What a cloud session cannot check
- Windows cases: locked files, capitals in names, short names such as `TAKEWH~1`, trailing dots. These tests are skipped on Linux; they must run on the PC before the release. On Linux, a green run says nothing about them.
- The local S3 store and the cache measurement of S6 part 2, the files in `test-files/`, the `proof_*.py` scripts and the full review report exist only on the PC.
- Write down what was not run. Do not report it as passed.

## Giving the work back
Commit per batch on `wip/p0-p1-2026-12-23`, add one line per step to `handover/plan.md` and new review points to `handover/review-ledger.md`. The PC session starts with `git pull`. The folder `handover/` is removed before the branch is merged.

If the PC session is active again, only one of the two works on a batch at a time.
