Apply ONE patch at a time on top of round6.patch (never both): `git apply break-1.patch`, run, `git apply -R break-1.patch`, then the same with break-2.patch. Line numbers are in the round6 tree. Paths are under crates/.

## break-1.patch
- Grant branch ignores the key's own list. server/src/handlers/mod.rs:142. `an_api_key_needs_the_right_itself_in_strict_and_0_modes`: left `[true, true, false]`, right `[true, false, false]`.
- Admin shortcut needs user:manage on the key again. server/src/handlers/mod.rs:90. `a_read_key_of_an_admin_reads_but_does_not_write_in_strict_mode`: left `[false, false]`, right `[true, false]`.
- A shut pack entry is not kept. server/src/handlers/repo.rs:3279. `a_sealed_entry_that_does_not_open_stays_listed`: left `(Quarantined, _)`, right `(Incomplete, 2)`.
- An unreadable manifest counts as no manifest. server/src/handlers/repo.rs:3174 and 3235. `a_manifest_that_cannot_be_read_removes_nothing`: assertion failed, prints `Ok([..])`.
- Every invalid object is deleted, proven damaged or not. server/src/handlers/transfer.rs:1448. `a_damaged_delta_base_deletes_nothing`: `evicted` not `[]`. Also `good_objects_under_another_key_are_never_evicted`: same. (A mutant: with the current rule no narrower revert deletes these.)
- Lock around the first key removed. server/src/handlers/escrow.rs:120. `of_two_first_keys_only_one_is_stored`: left `[204, 204]`, right `[204, 409]`. PROBABILISTIC (20 tries); a pass here is not proof.
- A tip that does not open refuses, even beside one that does. server/src/handlers/escrow.rs:202. `a_damaged_tip_beside_a_good_one_accepts_only_the_right_key`: right key gets 409, not 204.
- A plain tip counts as shut. server/src/handlers/escrow.rs:199. `a_tip_that_says_nothing_does_not_refuse_a_key` and `a_project_with_plain_tips_is_not_scanned`: 409, not 204.
- A folder that cannot be read is skipped. storage/src/local.rs:917. `a_folder_that_cannot_be_read_fails_the_listing`: `assertion failed: unreadable.is_err()`.
- Pruning drops folders above a mid-name prefix. storage/src/local.rs:883. `a_prefix_that_ends_inside_a_name_lists_the_same_keys`: left is missing keys, message names the prefix.
- Delta base hash check removed. versioning/src/odb/delta.rs:812. `a_delta_base_with_wrong_content_is_refused`: error lacks "integrity check".
- Intermediate delta hash check removed. versioning/src/odb/delta.rs:781. `a_wrong_intermediate_delta_result_is_not_cached`: `assertion failed: odb.read(&mid_id).await.is_err()`.
- Current-branch check compares exact case (Windows, macOS). server/src/handlers/repo.rs:764. `the_current_branch_cannot_be_deleted_under_another_case`: `success` true, not false.

Ignore in this run: `an_unreadable_folder_outside_the_prefix_does_not_fail_a_listing` also fails here, for the skipped-folder break; its own proof is break-2. Other tests of the broken fixes may fail too.

## break-2.patch (separate: each would hide a break-1 failure)
- A verified loose copy no longer releases the line. server/src/handlers/repo.rs:3273. `a_damaged_sealed_entry_with_a_good_loose_copy_is_dropped`: left `(Incomplete, 2)`, right `(Quarantined, 1)`. Also `uploading_a_chunk_again_replaces_its_damaged_pack_entry`: manifest not empty.
- No pruning: every folder is entered. storage/src/local.rs:934. `an_unreadable_folder_outside_the_prefix_does_not_fail_a_listing`: panic on `under.unwrap()`, "cannot list .. lost+found".

## No honest break
- `a_project_without_sealed_data_accepts_any_key`: a pure guard. It has no refs, and no version of this fix ever refused such a project except by scanning objects, which is deleted code.
