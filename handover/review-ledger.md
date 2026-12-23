# Review ledger, P0/P1 fixes

| Batch | Round | Reviewer | Verdict | Diff hash |
|---|---|---|---|---|
| A | 1 | a-review (Opus, security-engineer) | CHANGES NEEDED: 2 Critical, 6 Important, 5 Minor | src.patch round 1 |
| A | 2 | a-review | CHANGES NEEDED: 12 of 13 confirmed fixed, A-4 partly; new N1-N3 Important | 5eeb296b21201c00 (then 733bf3c58f1b1e86: two test functions only) |
| F | 1 | f-review (Opus, code-reviewer) | CHANGES NEEDED: 5 Important, 6 Minor | |
| F | 2 | f-review | CHANGES NEEDED: 1 Important, 4 Minor; round 1 all confirmed | 7f482e8ef7b0b763 |
| F | 3 | f-review | **APPROVE** (ui/src), 1 Minor test to add | 1e32eb4b57887dd7 |

## Skipped on the orchestrator's word (final reviewer may disagree)
- F: a selection too long for one command becomes several stashes, and the app says so.
- F: after a restart a clash row shows only "Needs a decision".
- A: a key with user:manage may delete or disable users.
- A: the object cache (S6 part 2) is measured separately.
- A: the S3 wire change has no fallback.

## Findings
| ID | Severity | Finding | State |
|---|---|---|---|
| F-1 | Important | late result after refresh still applied | fixed, confirmed by f-review round 2 |
| F-2 | Important | stopped state not updated when a terminal moves on | fixed, confirmed by f-review round 2 |
| F-3 | Important | target branch name never cleared | fixed, confirmed by f-review round 2 |
| F-4 | Important | preflight error shown in another project | fixed, confirmed by f-review round 2 |
| F-5 | Important | no tests for the new sync guards | fixed, confirmed by f-review round 2 |
| F-6 | Minor | same late write in changes, branches, locks | fixed, confirmed by f-review round 2 |
| F-7 | Minor | error lost after a project switch | fixed, confirmed by f-review round 2 |
| F-8 | Minor | toast covers sidebar buttons, long paths overflow | fixed, confirmed by f-review round 2 |
| F-9 | Minor | stash count counts batches | fixed, confirmed by f-review round 2 |
| F-10 | Minor | "everything picked" shortcut untested | fixed, confirmed by f-review round 2 |
| F-11 | Minor | found not skipped while busy | fixed, confirmed by f-review round 2 |
| F-N1 | Important | own refresh ignored while busy, stopped state missed when no result is applied | fixed, confirmed by f-review round 3 |
| F-N2 | Minor | decided marks never go back | fixed, confirmed by f-review round 3 |
| F-N3 | Minor | two error toasts for a late failure | fixed, confirmed by f-review round 3 |
| F-N4 | Minor | refused Send after a project switch ends silently | fixed, confirmed by f-review round 3 |
| F-N5 | Minor | two guards untested | fixed, confirmed by f-review round 3 |
| F-N6 | Question | each Keep blocks the next until the status is read; status call timeout | fixed, confirmed by f-review round 3 |
| F-N8 | Minor | no test for the one-toast guard in branches.ts | fixed, 32 tests pass; f-review probe copied |
| F-N7 | Open, old | the status call has no timeout; a hung status keeps the action buttons off (now also after a normal action) | new with this batch, rated not blocking; follow-up: time limit for read commands in the desktop engine (FUTURE_TODOS.md) |
| A-1 | Critical | key with user:manage passes every repo check (mod.rs:89); confirmed by the orchestrator | author says fixed, round 2 checks |
| A-2 | Critical (evidence) | test fixture writes to the wrong storage folder; the S3 red run failed for the wrong reason; confirmed | author says fixed, round 2 checks |
| A-3 | Important | old test evict_then_write_replaces_corrupt_whole_object has the same fixture fault | author says fixed, round 2 checks |
| A-4 | Important | escrowed key but encryption off: repair deletes good sealed objects | author says fixed, round 2 checks |
| A-5 | Important | grant stored under another spelling leaves the real project open | author says fixed, round 2 checks |
| A-6 | Important | DELETE /admin/repos under another spelling skips the busy check; list_repo_grants too | author says fixed, round 2 checks |
| A-7 | Important | folder named Auth or Admin blocks sign-in; 404 before sign-in reveals names | author says fixed, round 2 checks |
| A-8 | Important | .DS_Store, desktop.ini, Thumbs.db under refs/ give 500 | author says fixed, round 2 checks |
| A-9 | Minor | unreadable refs folder reads as no branches | author says fixed, round 2 checks |
| A-10 | Minor | ref names with ':' or ending .mgtmp/.meta accepted | author says fixed, round 2 checks |
| A-11 | Minor, old | current-branch guard avoided by capitals | author says fixed, round 2 checks |
| A-12 | Minor | no upper limit on the id count | author says fixed, round 2 checks |
| A-13 | Minor | whoami shows the owner's rights for a key | author says fixed, round 2 checks |
| A-14 | Test gap | no test fails if the S2 damage filter is reverted (use a good loose object plus a delta entry naming a missing base) | author says fixed, round 2 checks |
| A-15 | Test gap | decoder split in odb/chunks.rs untested | author says fixed, round 2 checks |
| A-16 | Test gap | lasting S6 memory test missing, the plan requires it | author says fixed, round 2 checks |
| A-17 | Test gap | refuse_narrow_key in reset_password untested | author says fixed, round 2 checks |
| A-18 | Test gap | .mgtmp skip in info/refs untested | author says fixed, round 2 checks |
| A-19 | Minor | grants already stored under another spelling have no effect; name them once at start | author says fixed, round 2 checks |
| A-20 | Not reviewed | access control of the /metrics listener; S3 body timeouts not traced | open, ask in round 2 |
| A-21 | Question | grant route now answers 404 for nested "a/b" names on Windows/macOS; author says such names never worked | ask in round 2 |
| A-22 | Question | whoami still lists the owner's per-project grants for a narrow key | ask in round 2 |
| A-23 | Test | ref_update_stays_below_refs expected config.toml unchanged, but the server rewrites it on open; the push itself was refused | fixed by the author, not run yet |
| A-24 | Test | objects_want_retries_a_dropped_connection: canned answer lacks the S3 version byte | fixed by the author, not run yet |
| A-25 | Question | upload-time pack check calls a sealed entry without a key corrupt | round 2 |
| A-26 | Evidence | old-code run red2.txt: 17 of 25 access tests and the ref, lock, list and branch tests fail for the right reason. FIVE do not: the fixture has no LAYOUT marker, so the server answers 500 on set-up (S3, S6, eviction, sealed objects, other read failure). S3 and S6 still have no valid old-code proof | fixture being fixed, run again |
| D-1 | Sibling of N1 | other DELTA checks look at the entry start, not at file content; author traced all of them, no fix needed; new test cli_delta_prefix_test.rs | D reviewer confirms |
| A-N1 | Important (test) | a_server_without_a_master_never_looks_for_a_key expects the old answer (mod.rs:2504) | written by a3-sealed (tw-a), round 3 checks |
| A-N2 | Important | damaged sealed objects no longer repairable (odb/chunks.rs:3030); orchestrator adds: a wrong key must never count as damage | written by a3-sealed (tw-a), round 3 checks |
| A-N3 | Important | upload-time pack check can drop entries wrongly on encrypted projects (answers A-25) | written by a3-sealed (tw-a), round 3 checks |
| A-N4 | Minor | whoami: document grants as the account's grants, limited by permissions (answers A-22) | written by a3-sealed (tw-a), round 3 checks |
| A-N5 | Minor | /metrics has no sign-in; docs must say not to bind it publicly (answers A-20) | written by a3-sealed (tw-a), round 3 checks |
| D-2 | Minor | `branch create feature/z` beside Feature/ reports a spelling it did not write | for the D reviewer |
| D-3 | Question | content_check.rs is its own file only so the memory test can reach it | for the D reviewer |
| E-1 | Found by the author | gc protected no version of a running rebase (ids stored as byte arrays, hex scan found none) | fixed, E reviewer confirms |
| E-2 | Open | a tree that does not parse is skipped, so its contents could be deleted | sent to author |
| E-3 | Question | fsck.rs about line 1640 may have the same scan fault | sent to author |
| E-4 | Question | gc --auto started by the app now fails on damage: what does the artist see? | sent to author |
| E-5 | Data loss, old | stash of a file staged and then edited again keeps only the staged bytes and drops the later edit | sent to author |
| E-6 | Risk | stash apply deletes before it writes; a failed write leaves the deletions | sent to author |
| E-7 | Old | capitals-only rename is lost by stash apply on Windows | sent to author |
| A-C1 | From the cloud, 739fd9c2 | round 2 broke fsck --repair in encrypted projects (fsck_repair_on_keyed_repo_never_writes_plaintext); fixed with CompressionError::SealBroken; two review rounds there, code approved; full suites NOT run, pushed with --no-verify | in the branch; full suites here must confirm |
| A-C2 | Open, from the cloud | sealed delta files (odb/delta.rs:626, apply_stored_delta, process_key open_at_rest) and packed delta bases (chunks.rs about 2349) are not repairable | written by a3-sealed (tw-a), round 3 checks |
| A-C3 | Open, from the cloud | tag verify (tag.rs:719) misses a damaged sealed tag; in a keyed project the tag sidecar is not under .takewhale/refs/tag-meta | written by a3-sealed (tw-a), round 3 checks |
| A-K1 | Data loss risk | with key.json lost the server accepts any key; objects sealed later then "prove" it and repair could evict the older ones. PUT must refuse a key that opens no existing sealed object | sent to a3-sealed |
| A-K2 | Important | tag verify without a key passes a sealed tag as lightweight | sent to a3-sealed |
| A-K3 | Accepted | a lone damaged sealed object has no witness for the key: reported, not evicted | round 3 may disagree |
| A-K4 | Question, old | does verify-integrity read through the object cache and miss damage on disk? | sent to a3-sealed |
| A-R1 | Important | verify_pack_with_budget: kept entries still clear the markers, pack never checked again (repo.rs:2331) | sent to a3-sealed, 20:00 |
| A-R2 | Important | key check at PUT times out on large plain projects; read branch and tag tips instead (escrow.rs:384) | sent to a3-sealed, 20:00 |
| A-R3 | Important | local listing skips unreadable folders (storage local.rs:895); also matters for G12, gc, fsck | sent to a3-sealed, 20:00 |
| A-R4 | Important | damage in a delta base can delete a good loose copy (transfer.rs:1411) | sent to a3-sealed, 20:00 |
| A-R5 | Important, old | a base that does not open is cached as raw bytes without a hash check (delta.rs:789) | sent to a3-sealed, 20:00 |
| A-R6-R11 | Minor | two first PUTs race; 16 MiB limit counts as failure; packed sealed object without key reads corrupt; keyless cache until restart; text "verified" with unrepairable objects; saturating_sub | sent to a3-sealed, 20:00 |
| A-U1 | User decision | push --repair exits 0 and --machine says up_to_date with unrepairable objects | DECIDED by the user 20:47: yes, report failure. a3-sealed, A/repair-exit.patch |
| A-K1..K4, A-N1, N4, N5, C1, C3 | Round 3 review | confirmed fixed by a-review3 (by reading), except K1 (R2, R3, R7), N2 (R4), N3 (R1), C2 (R5) | needs round 4 |
| A-R1..R11 | Round 4 | fixed, except: R2 dead end with a damaged tip (R4-1), R3 foreign folders fail every listing (R4-2), test for R4 cannot fail (R4-3); minor R4-4 tips 16 at a time, R4-5 test for the base hash; R4-6 accepted | R4-1..5 sent to a3-sealed, 20:06 |
| F-B1 | Browser run | pill children wider than the pill at 1280 (batch F) | fixed by f2-desktop, needs a browser run |
| F-B2 | Browser run | rebase decisions reset: only the test mock was wrong, repo.ts drops older statuses | mock corrected, needs a browser run |
| F-B3 | Browser run | version list taller than the window, entries out of reach | fixed in Select.vue; test asked for, must fail without the fix |
| F-R1 | Important, old | excluding a folder or an included deletion does nothing, app says "Excluded N files" (changes.ts:381; cli reset.rs:453) | app: f2-desktop; engine: c-reset in tw-next, joins batch C |
| F-R2 | Important | new unresolved files never added for the same commit: "0 of 0 files" with Finish enabled (merge.ts:110, advanced.ts:188) | f2-desktop |
| F-R3 | Important | merge cancelled in a terminal reads "Merge finished." (merge.ts:114, advanced.ts:191) | f2-desktop |
| F-R4 | Important | "Decide the files" of a stopped copy opens the rebase page (AdvancedView.vue:23) | f2-desktop |
| F-R5 | Important | thousands of failed paths in one alert (UndoDialogs.vue:116) | f2-desktop |
| F-R6..R12, siblings, test gaps | Minor | see message to f2-desktop 20:14: late errors in advanced.ts:69 and tagsStash.ts:179, tag name only at :114 and :127, layout never tested in a normal run | f2-desktop |
| F round 4 | Fresh reviewer f-review-fresh, whole batch, no earlier verdicts | CHANGES NEEDED; the "approved" of f-review rounds 1-3 no longer counts. The next F round needs another new reviewer | open |
| A round 5 | Fresh reviewer a-review-fresh, whole batch, no earlier verdicts | CHANGES NEEDED: 8 Important, 5 Minor | sent to a3-sealed; next round needs another new reviewer |
| A-S1 | DESIGN CHANGE (replaces A-N2, A-N3, A-K1, A-K3, A-R1, A-R2, A-R4, A-R7, R4-1, R4-4) | the server never deletes a sealed object or manifest line because a seal did not open; the repair upload replaces it after checking the content against its id; the key check at the first PUT looks only at tips | a3-sealed |
| A-S2 | Important, REGRESSION of batch A | account with role read plus a write grant cannot push with any API key (admin.rs:425, mod.rs:148, middleware.rs:170) | a3-sealed |
| A-S3 | Important | one broken ref blocks clone and push for good (repo.rs:100, 745) | a3-sealed: delete and explicit force may replace it |
| A-S4 | Important | key with only user:manage can delete a project (repos_admin.rs:282) | a3-sealed |
| A-S5 | Minor | unreadable HEAD, exists() hiding errors, read error as "no manifest", spelling check on Linux mounts, ref list twice | a3-sealed |
| A-S6 | Open | S6 part 2: cache measurement (default against 0) not done; clone_memory.rs sets the cache to 0 and so does not cover the default 512 MB | orchestrator, after green |
| A-S7 | Rejected | limit of 10 million ids: memory grows only with bytes received. Key minting by API keys: rights cannot grow | reasons given |
| A-S8 | Changelog | keys made before their owner was promoted keep the old rights; a project with a key file answers 500 when encryption is switched off on the server; listing fails on unreadable folders | write at commit |
| F round 5 | Fresh reviewer f-review-new2, whole batch, engine tried by hand | CHANGES NEEDED, 2 Important | next round needs another new reviewer |
| F-T1 | Important | stopped undo: a clashing file kept as it is has no row on Changes, Continue refuses, artist stuck (UndoDialogs.vue:104, changes.ts:54) | f2-desktop |
| F-T2 | Important | Skip and Abandon of an undo throw away edits on one click (UndoDialogs.vue:107) | f2-desktop |
| F-T3 | Minor | compare.ts:85, errorText partly, deleted side after restart, toasts, four tests, one helper | f2-desktop |
| F-T4 | Later | bisect state is lost on restart (advanced.ts:224), outside U1 | FUTURE_TODOS |
| C note | For batch C | revert --abort and merge --abort reset unrelated edited files; C9 must cover it, test it with an edit made after the stop | check at batch C |
| A round 6 | Fresh reviewer a-review-new2, whole batch with the new repair design | CHANGES NEEDED: 1 Important, 8 Minor; D1, D2, D5 hold; no path found that loses the last good copy; nothing wider than key and grant allow | corrections are small: the next new reviewer reads A/round6-delta.patch, then checks off this ledger |
| A-V1 | Important, REGRESSION of batch A | an admin's API key with fewer rights gets 403 on projects with grants (mod.rs:90, :140, middleware.rs:182) | a3-sealed |
| A-V2 | Minor | reported_bad limit, broken HEAD, stray files in refs, delta result cached without check, narrow key against grants, sealed delta on a keyless server, simplifications, two tests | a3-sealed |
| A-V3 | Later | failed LIST of chunk-deltas counts as "no deltas" (chunks.rs:1111); a damaged chunk-delta shadows a re-uploaded full chunk; pack with a damaged sealed entry is re-read at each scrub until push --repair | FUTURE_TODOS |
| F round 6 | New reviewer f-review-new3, last corrections, commands tried with the real tool | CHANGES NEEDED: 2 Critical, 4 Important, 1 Minor; H, U4, tabs, late answers hold | next: new reviewer reads F/round7-delta.patch, then checks off this ledger |
| F-W1 | Critical | "Exclude all" sends reset HEAD -- . and the engine forgets all undecided files; broken text files get saved (changes.ts:434) | f2-desktop; engine half already in batch C (c-reset keeps the markers) |
| F-W2 | Critical | Abandon and Skip name only the undecided files, but more is lost (UndoDialogs.vue:69) | f2-desktop |
| F-W3..W6 | Important | wrong exclude numbers; Include all decides edited clashing files; a ticked text file with clash markers is saved broken; mocks unlike the engine | f2-desktop |
| F-U1 | User decision | should `add` in the engine refuse a file that still holds clash markers, unless told otherwise? Recommended: yes | DECIDED by the user 20:47: yes. c-reset in tw-next, joins batch B (add.rs); the app then uses the refusal instead of its own check |

## Guards that need a break test (gate-auditor)
- A: read_key_of_admin_can_read, full_key_keeps_working, sign_in_token_keeps_working, full_admin_key_can_hand_out_admin, unknown_name_auth_and_health_are_unaffected, linked_repo_with_another_name_still_works
- F: shelve: one stash while the paths fit one command line
- F round 2: 3 sync guards and 2 shortcut cases passed on the round 1 code; DONE, all go red when broken (f-review)
- A round 2: only_a_full_key_resets_a_password (remove refuse_narrow_key from reset_password), misspelled_grant_is_reported
- F round 3: pull clash, refresh while busy, one toast for branches; DONE by f-review: two go red, the branches one has no test yet (F-N8)
- A round 2: an_object_that_fails_to_read_for_another_reason_is_kept (filter = !c.ok), .mgtmp skip in info/refs, the_current_branch_cannot_be_deleted_under_another_case (Linux passes for another reason), decoder task failure cannot be provoked
- E: a_damaged_tag_does_not_fail_other_commands, a_held_target_keeps_the_old_file_and_no_temp
- E: guard_sparse_hidden_files_are_not_deletions, guard_untracked_file_outside_the_given_paths_stays, guard_failed_pop_keeps_the_stash_entry
- A round 3: good_objects_under_another_key_are_never_evicted, a_server_without_a_master_refuses_a_repository_with_a_key, files_that_are_not_refs_are_left_out_of_the_list
- For the C reviewer: `reset .` no longer clears clash markers (before: index.clear() did, so --continue went through); `reset HEAD -- ART` finds nothing on Windows although `add ART` works.

## Cloud session, 2026-12-23 (A round 7, reviewer a-review-cloud1, new)
- A-CL1 (blocking): `push --repair --dry-run` deletes on the server and uploads (cli push.rs:786 calls repair_remote without dry_run; protocol push.rs:2655, :2687 pass delete=true). Owned by D (G1, "repair (:752)"); D gets a test that the damaged server copy survives a dry run.
- A-CL2 (minor): one unreadable local item still aborts the whole repair at protocol client push.rs:2629, :2637, :2675; should count as unrepairable. Listed.
- A-CL3 (minor): codec fallback compressor.rs:563-579 turns a decode failure into raw bytes; safe today (window 27 = decoder default). Listed for S1/S2 follow-up.
- A-CL4 (minor, old): a passing storage error counts as "not sealed" (repo.rs:203, chunks.rs:192). Listed.
- A-CL5 (minor): an ordinary upload of an object held only as a sealed delta on a keyless server writes a loose unsealed copy (repo.rs:338). Listed.
- A-CL6 (minor): reported_bad entries for objects kept sealed are never removed (repo.rs:340); bounded. Listed.
- A-CL7 (test gaps): exists guard transfer.rs:1455, cleanup on project delete repos_admin.rs:341, removal after write repo.rs:354. Listed.
- Ledger tick-off by the same reviewer: A-V1, A-V2, A-S2, A-S4 fixed; A-U1 partly (A-CL1); A-S6 open (needs the PC's S3 store).

## Cloud session, F round 8 (reviewer f-review-cloud1, new; correction check f-review-cloud2, new)
- F-CL1 (blocking, fixed): UndoDialogs.vue endText promised "New files are kept" before Skip and Abandon, but both delete staged new files (worktree_guard.rs:478-507, revert.rs:746-755). Now names staged added files and says "Files you never included are kept"; fixture in late_and_stale.test.ts has a staged added file. Red 2/75 before, green 1288/1288 after. Approved by f-review-cloud2.
- F-CL2 (open, follow-up): SequencerPanel.vue:114 Skip of a stopped rebase or cherry-pick runs drop_skipped_step with no confirmation and no list of what is lost.
- F-CL3 (minor, listed): Abandon of a multi-version revert also deletes files added by finished steps; the dialog can't list them; text now says "new files from the undo included".
- F-CL4 (minor, listed): changes.ts ~273 a part-way failed Include doesn't say earlier batches were included; changes.ts:236 Include by name during a conflict drops ignored files with Force; changes.ts:242 mayBeMarked shows no progress; errors_sync_status.spec.ts:161-172 pill check only at 1024 (F-B1 was at 1280).
- Ledger tick-off by f-review-cloud1: F-B1 fixed in CSS (browser run open), F-B2 needs browser run, F-R1 app side fixed (engine side in C), F-R2..R5, F-T1, F-W1, F-W3, F-W4 fixed; F-W2 = F-CL1 fixed; F-U1 engine part in B.
- Not run here: Playwright mocked run, pictures at 1024. They stay for the PC.
