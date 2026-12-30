# Defect resolution register

Every finding of the independent final verification of Platter 0.1.0, with what became of it. The causes are explained in [ROOT_CAUSE_ANALYSIS.md](ROOT_CAUSE_ANALYSIS.md), the changes in [CHANGES_SUMMARY.md](CHANGES_SUMMARY.md). Nothing here has been approved for a release: that is for the independent re-verification to decide.

**Before** is what the new test did on the audited code, **after** what it does now. A test counts as "failed before" only if it was really run on the audited code. Tests are named `file::test`; the files are in `tests/`.

## Overview

| ID | Severity | Finding | Before | After | Status |
|---|---|---|---|---|---|
| B01 | S0 | "Empty Trash" in the sidebar deletes the open folder | reproduced | passes | FIXED AND VERIFIED |
| B02 | S0 | A pending confirmation deletes a replacement file | reproduced | passes | FIXED AND VERIFIED |
| B03 | S0 | A move removes the original although its copy is gone or edited | reproduced | passes | FIXED AND VERIFIED |
| B04 | S0 | An edit of the same size with the old date is discarded | reproduced | passes | FIXED AND VERIFIED |
| B05 | S0 | A failed temporary file deletes somebody else's file | reproduced | passes | FIXED AND VERIFIED |
| B06 | S0 | A restart erases files that only look like unfinished copies | reproduced | passes | FIXED AND VERIFIED |
| B07 | S0 | Restoring follows a parent folder that has become a link | reproduced | passes | FIXED AND VERIFIED |
| B08 | S0 | "Replace" hits whatever has come to the place since | reproduced | passes | FIXED AND VERIFIED |
| B09 | S0 | Undo removes another item with the same name | reproduced | passes | FIXED AND VERIFIED |
| B10 | S0 | Without `RENAME_NOREPLACE`, a new file can be overwritten | reproduced | passes | FIXED AND VERIFIED |
| B11 | S0 | The portable installer destroys files of others | reproduced | passes | FIXED AND VERIFIED |
| B12 | S1 | A write error after unpacking is not said | reproduced | passes | FIXED AND VERIFIED |
| B13 | S1 | A merged folder that could not be removed is not said | reproduced | passes | FIXED AND VERIFIED |
| B14 | S1 | Lost permissions after a move are not said | reproduced | passes | FIXED AND VERIFIED |
| B15 | S1 | A TAR that was cut off between two entries looks complete | reproduced | passes | FIXED AND VERIFIED |
| B16 | S1 | A swap of names that is cut short hides a file | reproduced | passes | FIXED AND VERIFIED |
| B17 | S2 | An incomplete copy gets the final name | reproduced | passes | FIXED AND VERIFIED |
| B18 | S2 | A failed replacement leaves the old item in the Trash | reproduced | passes | FIXED AND VERIFIED |
| B19 | S2 | The home folder can be renamed | reproduced | passes | FIXED AND VERIFIED |
| B20 | S2 | A file that is all hole is written out in full | reproduced | passes | FIXED AND VERIFIED |
| B21 | S2 | The release gate and AppStream fail | reproduced | gate stricter | **UNRESOLVED**: needs decisions by the owner |
| B22 | S2 | The local `.deb` asks for too old a glibc | reproduced | passes | FIXED AND VERIFIED |
| B23 | S3 | An empty merged folder does not come back with Undo | reproduced | passes | FIXED AND VERIFIED |
| B24 | S3 | The local Flatpak manifest names a private path | reproduced | passes | FIXED AND VERIFIED |
| B25 | S4 | Documents promise more than was shown | confirmed by reading | corrected | FIXED — PARTIALLY VERIFIED |

No finding was invalid or a duplicate.

"Verified" means here: by the person who corrected it, with automatic tests on generated data. It does not stand for the independent check.

---

## B01 · S0 · "Empty Trash" deletes the open folder

- **Cause.** `Action::AskEmptyTrash` took the entries of the open tab for the contents of the Trash. That was right only when the Trash itself was open.
- **Correction.** The action no longer looks at the tab. A thread lists every single item in the Trash folders of the home folder and the mounted drives; the dialog shows their names. The new operation `Op::EmptyTrash` carries exactly these items, and refuses each one that is not directly in one of these Trash folders. So even a mistake in the window could not reach another folder.
- **Files, functions.** `src/ui/run.rs` (`AskEmptyTrash`, `Delete`), `src/ui/changes.rs` (`Did::ToDelete`), `src/ui/dialogs.rs`, `src/ui/loading.rs` (`mounted`), `src/ui/mod.rs` (`Deleting`), `src/core/trash.rs` (`everything`, `all_trashes`), `src/core/ops/mod.rs` (`empty_trash`).
- **Tests.** `audit_window::b01_emptying_the_trash_never_touches_what_is_open` (from a folder with hidden files, from the overview, from the Trash), `audit_window::b01_only_what_was_there_when_it_was_asked`.
- **Related checks.** Emptying from the open Trash, the Trash of other drives, links in place of a Trash folder, cancelling.
- **Remaining risk.** None known. The window test failed once in 143 runs under load, at a message it waited for after the Trash was empty; no file was touched, and it could not be repeated. See [REMAINING_ISSUES.md](REMAINING_ISSUES.md).

## B02 · S0 · A pending confirmation deletes a replacement

- **Cause.** The dialog kept only paths. Between question and answer, a path can come to stand for something else.
- **Correction.** The items are looked at before the dialog opens and kept as `Seen`: path, identity (drive, number, sort, date of creation) and time of the last change. Each one is compared again right before it goes. The folder it is in is opened first, and the item is deleted inside that open folder.
- **Files, functions.** New `src/core/identity.rs`; `src/core/ops/mod.rs` (`Op::DeleteThese`, `delete`); `src/core/ops/erase.rs` (`Eraser::erase`, `contents`); `src/ui/run.rs`.
- **Tests.** `audit_window::b02_deleting_is_about_what_was_shown`, `audit_window::b02_an_edited_file_can_still_be_deleted`, `audit::b02_a_folder_swapped_for_a_link_is_not_followed`, `drives::deleting_what_was_shown` (six file systems).
- **Remaining risk.** Linux cannot compare and delete in one step. A few microseconds between the two remain (K40).

## B03 · S0 · A move removes the original although its copy is gone or edited

- **Cause.** The last step of a move looked only at the original. Nothing checked the copies, although questions and other files could lie between copying and removing.
- **Correction.** Before anything is removed, every original **and** every copy of the item is looked at again. One difference, and all of the original stays, with a message and "Try again". If only the time of the last change differs, the contents are compared. Each file is looked at once more right before it goes.
- **Files, functions.** New `src/core/ops/originals.rs` (`Original::check`, `Original::remove`, `Part`, `Stamp`); `src/core/ops/transfer.rs` (`finish`, `leave`).
- **Tests.** `audit::b03_the_original_stays_if_its_copy_is_gone_or_edited`, `audit::b03_an_empty_folder_and_a_link_count_as_well`, `faults::b03_a_move_that_fails_at_the_end_keeps_the_original`, `drives::power_cut`, `drives::pulled_out`.
- **Remaining risk.** K40 (as above); K44 for servers that tell of changes late.

## B04 · S0 · An edit with the same size and the old date is discarded

- **Cause.** A file counted as unchanged if number, size and date of the contents were the same. The date can be put back.
- **Correction.** The time of the last change of any kind (`ctime`) counts as well, which no program can set. It also changes with a new name or new permissions, so a difference leads to a comparison of the contents, not to a refusal. No file is read twice unless there is such a doubt.
- **Files, functions.** `src/core/ops/originals.rs` (`Stamp::untouched`, `same_data`); `src/core/ops/copy.rs` (`unchanged`).
- **Tests.** `audit::b04_an_edit_that_kept_the_date_is_not_lost`, `audit::b04_files_with_several_names_still_move`.
- **Remaining risk.** Kernels before 6.13 step their clock every few milliseconds. An edit within the same step as the copy, with the same size and the old date, would be missed.

## B05 · S0 · A failed temporary file deletes somebody else's file

- **Cause.** Copying, packing and saving removed the temporary name on every error, also when making the file had failed because somebody else's was there. The names could be foreseen.
- **Correction.** Only what this program has made itself is removed: the identity is taken from the file just made, and compared before it is removed. The names have 16 random characters.
- **Files, functions.** `src/core/unfinished.rs` (`temp_name`, `TempFile`, `Copies`, `new_file`); `src/core/files.rs` (`write`); `src/core/thumbs.rs` (`store`); `src/core/archive/pack.rs`, `unpack.rs`; `src/core/ops/copy.rs`.
- **Tests.** `audit::b05_what_others_have_under_such_a_name_is_left_alone`, `faults::saving_that_fails_leaves_the_old_file`.
- **Remaining risk.** None known.

## B06 · S0 · A restart erases files that only look like unfinished copies

- **Cause.** The note about unfinished work named only a folder. The cleaning removed everything in it whose name fitted a pattern.
- **Correction.** The note names each unfinished item with its identity, and is locked while the program is at work. Only these items are removed, and only if they are still the same. Notes of the old form are dropped without removing anything.
- **Files, functions.** `src/core/unfinished.rs` (`Note`, `Copies`, `tidy`, `remove_copies`).
- **Tests.** `audit::b06_a_restart_removes_only_what_was_really_left_behind`, `audit::b06_somebody_else_has_put_something_in_its_place`.
- **Changed test.** `file_ops::copies_cut_short_are_removed_on_the_next_start` had asserted the removal by pattern. It now writes a note as the program does, and checks that a file with a similar name stays.
- **Remaining risk.** Killed between making an empty temporary file and noting it, that file stays (K41).

## B07 · S0 · Restoring follows a parent folder that has become a link

- **Cause.** The path in the Trash was checked as text only. A link on the way led elsewhere.
- **Correction.** The way is gone step by step from the root, each folder opened inside the one before and never through a link, and it has to end on the drive of the Trash. The item goes into the folder that was opened. Platter now stores the real path and marks it, so that a link found there later must be new. For items of other programs, links are followed only if they stay on the drive, or belong to the user or the system.
- **Files, functions.** New `src/core/reach.rs` (`Folder::reach`, `settle`); `src/core/trash.rs` (`way_back`, `put_back`, `trash_this`).
- **Tests.** `audit::b07_restoring_never_leaves_the_drive`, `audit::b07_the_place_at_home_has_become_a_link`, `audit::b07_a_link_that_stays_on_the_drive_is_fine`, `audit::b07_a_link_that_has_always_been_there`.
- **Remaining risk.** K43: links of the user in the path of items that other programs deleted.

## B08 · S0 · "Replace" hits whatever has come to the place since

- **Cause.** The answer was applied to the path, not to the item that was shown.
- **Correction.** The identity of the item that was shown goes with the answer. If something else is there, the question comes again, also when "for all" had been chosen. It is compared once more right before the exchange, and when moving it to the Trash.
- **Files, functions.** `src/core/ops/transfer.rs` (`Decider::decide`, `item`, `place`); `src/core/ops/mod.rs` (`restore`); `src/core/trash.rs` (`trash_this`).
- **Tests.** `audit::b08_replace_is_about_the_item_that_was_shown`, `audit::b08_something_new_while_the_copy_was_made`, `audit::b08_restoring_asks_again_as_well`.
- **Remaining risk.** K40.

## B09 · S0 · Undo removes another item with the same name

- **Cause.** `Undo` was a list of paths.
- **Correction.** `Undo` also holds the identity of each item. What is not the same any more is left alone, and that is said. Items go back only into the folder they came from, found as in B07.
- **Files, functions.** `src/core/ops/mod.rs` (`Undo::made`, `went`, `still`, `undo`, `go_back`, `set_mode`).
- **Tests.** `audit::b09_undo_leaves_alone_what_it_has_not_made`, `audit::b09_an_edited_copy_is_still_the_copy`, `audit::b09_the_folder_it_was_in_has_become_a_link`, `audit::b09_permissions_go_back_only_to_the_same_item`.
- **Remaining risk.** Drives without dates of creation: a new file that got the number of the old one counts as the old one.

## B10 · S0 · Without `RENAME_NOREPLACE`, a new file can be overwritten

- **Cause.** The way for such drives looked first and renamed then.
- **Correction.** The name is taken in a way that fails if it is taken: a second name for a file (`link`), an empty folder for a folder, a new link, or a new file into which the contents are copied. If none of these is possible, nothing is done, and that is said.
- **Files, functions.** `src/core/ops/names.rs` (`rename_or_copy`, `without_flag`, `folder_without_flag`, `file_without_links`, `leave_old_name`).
- **Tests.** `faults::b10_without_the_flag_nothing_is_replaced_either` (32 combinations of kind, drive and moment), `faults::b10_the_trash_and_moving_work_without_the_flag`, `faults::b10_swapping_by_copying_when_it_is_cut_short`.
- **Remaining risk.** Tried with calls that `strace` lets fail, not with a real server.

## B11 · S0 · The portable installer destroys files of others

- **Cause.** `install.sh` overwrote whatever had its names, removed files by name, and changed every menu entry that ended in `Platter.desktop`.
- **Correction.** All is checked before anything is written. A file that is not known to be from Platter stops the installation. A list with checksums says what was installed; what the user has changed is kept as `NAME.platter-saved`. Each file is written beside its goal and then renamed. Uninstalling removes only what is on the list and unchanged.
- **Files.** `scripts/install.sh` (rewritten; this was not possible as a small change, as the script had no notion of ownership at all).
- **Tests.** All ten in `installer.rs`; all ten fail with the old script. Among them `installer::nothing_of_others_is_touched`, `installer::killed_at_any_moment`, `installer::an_old_or_forged_list_does_no_harm`, `installer::a_full_drive_changes_nothing`.
- **Remaining risk.** Two installations into the same folder at the same moment are not kept apart (K34).

## B12 · S1 · A write error after unpacking is not said

- **Cause.** The result of `syncfs` was thrown away. Also, the folder was opened only after writing; Linux reports a write error only to those who had it open before.
- **Correction.** Opened first, and the error is said with the advice to keep the archive.
- **Files, functions.** `src/core/archive/unpack.rs` (`unpack`); the same for copies in `src/core/ops/transfer.rs` (`Written`, `finish`).
- **Tests.** `faults::b12_a_write_error_after_unpacking_is_said`.

## B13 · S1 · A merged folder that could not be removed is not said

- **Cause.** The error of removing the folder was ignored.
- **Correction.** It is said, with "Try again". What was added meanwhile stays, and is said too. Folders inside each other go innermost first.
- **Files, functions.** `src/core/ops/transfer.rs` (`merge`, `clear_away`).
- **Tests.** `faults::b13_a_folder_that_cannot_be_removed_after_merging`, `audit::b13_what_is_left_of_a_merged_folder_is_said`, `audit::b13_merged_folders_inside_each_other_all_go`.

## B14 · S1 · Lost permissions after a move are not said

- **Cause.** Errors while setting permissions, dates and tags were ignored everywhere.
- **Correction.** Each is said, unless the drive cannot hold such a thing at all. When moving, the original then stays.
- **Files, functions.** `src/core/ops/copy.rs` (`dress`, `cannot_hold`); `src/core/ops/transfer.rs` (`by_copy`).
- **Tests.** `faults::b14_rights_and_dates_that_could_not_be_written`, `drives::what_a_drive_cannot_hold`.

## B15 · S1 · A TAR that was cut off between two entries looks complete

- **Cause.** The end of the file was taken for the end of the archive.
- **Correction.** The mark at the end is looked for. Without it, what has come out is kept in a folder called "… (incomplete)", and that is said. Another archive behind the first one is said as well.
- **Files, functions.** `src/core/archive/unpack.rs` (`Ends`, `behind`, `tar`).
- **Tests.** `audit::b15_a_tar_file_without_its_end`.
- **Remaining risk.** The few programs that leave the mark out on purpose lead to the same message (K03).

## B16 · S1 · A swap of names that is cut short hides a file

- **Cause.** The item that steps aside had a hidden name that was written down nowhere, and errors of going back were ignored.
- **Correction.** All steps are written to a journal that is on the disk before the first one. After a crash, the next start finishes or takes back all of it. If going back fails, the message names what each item is called now.
- **Files, functions.** `src/core/unfinished.rs` (`Names`, `Step`, `take_back`, `finish_names`); `src/core/ops/names.rs` (`in_order`, `change_names`); `src/ui/messages.rs` (`NamesBack`).
- **Tests.** `faults::b16_killed_in_the_middle_of_swapping_names` (killed at every step), `faults::b16_what_cannot_be_put_back_is_named`, `faults::b16_the_old_name_is_taken_by_then`.

## B17 · S2 · An incomplete copy gets the final name

- **Cause.** A file that changed while it was copied led to a warning only.
- **Correction.** The copy is called "… (incomplete)", replaces nothing, and can be tried again. When moving, the original stays.
- **Files, functions.** `src/core/ops/copy.rs` (`Copied::Unsure`, `fill`); `src/core/ops/names.rs` (`incomplete`); `src/core/ops/transfer.rs` (`by_copy`).
- **Tests.** `audit::b17_half_a_version_never_gets_the_real_name`, `audit::b17_inside_a_folder_as_well`.
- **Changed test.** `edges::a_file_that_grows_while_it_is_copied` had asserted the final name.

## B18 · S2 · A failed replacement leaves the old item in the Trash

- **Cause.** Restoring did not put it back at all; for copies, an error of putting it back was ignored.
- **Correction.** It is put back under its own name. If that fails too, the message says where it is, and Undo can bring it back.
- **Files, functions.** `src/core/ops/transfer.rs` (`place`); `src/core/ops/mod.rs` (`restore`); `src/core/trash.rs` (`never_mind`).
- **Tests.** `faults::b18_a_replacement_that_fails_puts_the_old_one_back`.

## B19 · S2 · The home folder can be renamed

- **Cause.** Renaming did not ask the guard that moving and deleting ask.
- **Correction.** It does now, for one and for many, and for Undo.
- **Files, functions.** `src/core/ops/names.rs` (`rename`, `rename_many`); `src/core/ops/guard.rs` (`Guard`).
- **Tests.** `audit::b19_the_home_folder_keeps_its_name`.

## B20 · S2 · A file that is all hole is written out in full

- **Cause.** "No data anywhere" was taken for "holes are not supported here".
- **Correction.** The two are told apart by the space in use. The copy has the same size and takes no space.
- **Files, functions.** `src/core/ops/copy.rs` (`copy_data`, `expect`).
- **Tests.** `audit::b20_a_file_that_is_all_hole`.

## B21 · S2 · The release gate and AppStream fail — UNRESOLVED

- **Confirmed.** Licence, address of the repository, application ID, contact and a dated entry in the changelog are missing. These are decisions of the owner; inventing them would be wrong.
- **What was done.** The gate was made stricter, so that nothing can slip through: `scripts/check-version.sh` also wants an `https` address and a licence that is not empty; the new `scripts/check-metadata.sh` runs both validators, and accepts for a release nothing they find. The workflow no longer ignores their errors.
- **Tests.** `packaging::an_incomplete_release_is_refused`, `packaging::what_the_desktop_tools_find_is_not_passed_over`.
- **Blocks a release** until the owner has decided. [docs/RELEASING.md](../docs/RELEASING.md) has the list.

## B22 · S2 · The local `.deb` asks for too old a glibc

- **Cause.** The number was written in the packaging script and not taken from the program.
- **Correction.** It is read from the program, and is never less than what is promised. If it cannot be read, no package is made.
- **Files.** `scripts/lib.sh` (`glibc_of`, `newest`, `promised`), `scripts/package-deb.sh`, `scripts/stage.sh`, `scripts/build-portable.sh`.
- **Tests.** `packaging::the_deb_asks_for_the_glibc_that_the_program_needs`, `packaging::the_glibc_of_a_real_program`.

## B23 · S3 · An empty merged folder does not come back with Undo

- **Cause.** The folder was removed without being noted for Undo.
- **Correction.** Folders that went after a merge are noted with their permissions, dates and tags, and made again, in the right order.
- **Files, functions.** `src/core/ops/mod.rs` (`Emptied`, `undo`); `src/core/ops/transfer.rs` (`merge`, `clear_away`).
- **Tests.** `audit::b23_an_empty_folder_that_was_merged_comes_back`.

## B24 · S3 · The local Flatpak manifest names a private path

- **Cause.** Without an address, the script wrote the full path of the source archive.
- **Correction.** The local manifest uses the archive beside it, with a relative path, in a folder of its own. One for publishing needs an `https` address, whose file is compared with the local one.
- **Files.** `scripts/make-flatpak-manifest.sh`, `packaging/flatpak/manifest.yml.in`.
- **Tests.** `packaging::the_flatpak_manifest_names_no_folder_of_this_computer`.

## B25 · S4 · Documents promise more than was shown

- **Correction.** README, release readiness, known issues, the audit of the project, the data safety report, the test report and the changelog say what is known, what was wrong, and what has not been tried. The claim that the program is ready for a beta was withdrawn.
- **Tests.** `docs.rs` checks links and names of tests. Whether a sentence promises too much needs a reader, so this is **partially verified**.

---

## Earlier findings that were called partly fixed or not verifiable

These are the numbers of [docs/PROJECT_AUDIT.md](../docs/PROJECT_AUDIT.md). The 21 that were verified as fixed are not repeated; their tests still pass.

| ID | What was still open | Now | Status |
|---|---|---|---|
| F03 | Edits with the old date | B03, B04 | FIXED AND VERIFIED |
| F05 | Renaming the home folder | B19 | FIXED AND VERIFIED |
| F08 | Unpacking: collisions, write errors, cut TAR | B05, B12, B15 | FIXED AND VERIFIED |
| F09 | Restoring through a link | B07 | FIXED AND VERIFIED |
| F10 | Names that can be foreseen | B05 | FIXED AND VERIFIED |
| F11 | Published in spite of the warning | B17 | FIXED AND VERIFIED |
| F12 | The old item stayed in the Trash | B18 | FIXED AND VERIFIED |
| F13 | Settings: a temporary file of others was removed; two windows | B05, and `faults::saving_that_fails_leaves_the_old_file`. If two windows save at the same moment, the last one counts; that is unchanged | FIXED — PARTIALLY VERIFIED |
| F14 | Two dialogs at once | was right already; now `audit_window::f14_a_report_waits_until_the_dialog_is_closed` | ALREADY RESOLVED |
| F16 | Calls that can hang in the window's thread: waiting 40 ms, saving on exit | Properties and links look in a thread; saving on exit ends after 10 s. The wait of 40 ms stays: it is short, and has an end. All four tests in `hung.rs` | FIXED AND VERIFIED |
| F17 | Programs without a time limit | looking into archives, unpacking, messages of the desktop; 3 tests in `programs.rs` | FIXED AND VERIFIED |
| F19 | Items that change during a job; pausing and stopping were not shown for certain | B03, B08; `ui::work_can_be_paused_and_stopped` now fails unless both were really used | FIXED AND VERIFIED |
| F23 | A second window and full screen under a real desktop; recent folders | not changed; recent folders are on the roadmap | FIXED — RUNTIME VERIFICATION REQUIRED |
| F28 | Holding Enter and Undo | was right already; now `audit_window::f28_holding_undo_or_enter_counts_once` | ALREADY RESOLVED |
| F32 | A server that hangs | `hung::opening_it` with a drive that nobody serves | FIXED — PARTIALLY VERIFIED (no real server) |
| F33 | `ffmpeg`, `ffprobe` that hang | `programs::what_never_answers_about_a_film_is_stopped`, `programs::a_player_that_is_stuck_is_let_go_at_once` | FIXED AND VERIFIED |
| F36 | Screen readers | not changed; needs a person who uses one | FIXED — RUNTIME VERIFICATION REQUIRED |
| F38 | A new folder on a slow drive | `audit_window::f38_a_new_folder_in_a_long_list` passes, on the old code too. Not tried with a listing that is slow on purpose | FIXED — PARTIALLY VERIFIED |
| F40 | Files that are all hole; the percentage while a password is asked for | B20. The percentage was not measured all the time | FIXED — PARTIALLY VERIFIED |
| F41 | Quick look starts at the top | was right already; now `audit_window::f41_quick_look_starts_at_the_top` | ALREADY RESOLVED |
| F42 | Paths in packages | B24; packages were searched again | FIXED AND VERIFIED |
| F43 | The Trash in a Flatpak | not changed; not tried again in a Flatpak | FIXED — RUNTIME VERIFICATION REQUIRED |

---

## Found while correcting

Not in the audit. "Old" were in the audited code. "Own" came in with the corrections and were removed before the end.

| ID | Origin | What was wrong | Proof |
|---|---|---|---|
| R01 | old | On FAT and exFAT, changing only capital letters in a name did nothing and was called done; "Rename many" refused it | `drives::renaming_many_at_once`, failed on the old code |
| R02 | old | Opening Properties of something on a drive that no longer answers stopped the window for ever | `hung::it_goes_away_while_it_is_open`, stopped the old code |
| R03 | old | Where a link leads to was read in the window's thread | `hung.rs` |
| R04 | old | Closing the player waited for the program it had stopped | `programs::a_player_that_is_stuck_is_let_go_at_once` |
| R05 | old | The folder for `syncfs` was opened after writing, so an error that another job had caused to be reported was lost | read in the code; see B12 |
| R06 | old | Unit tests wrote their notes into the state folder of whoever ran them | see [REGRESSION_TEST_REPORT.md](REGRESSION_TEST_REPORT.md) |
| R07 | old | Merged folders inside each other: the outer one was tried first, and stayed | `audit::b13_merged_folders_inside_each_other_all_go`, failed on the old code |
| R08 | old | Undo after a move whose originals could be removed only in part put the copy into the Trash, which is the only one of what had been removed | `audit::b03_undo_after_half_a_move_keeps_the_only_copy`, failed on the old code |
| R09 | own | Names in a circle on drives that rename by copying lost track of an item | `faults::b10_swapping_by_copying_when_it_is_cut_short` |
| R10 | own | Work without unfinished copies left an empty note behind | `faults::finished_work_leaves_no_notes` |
| R11 | own | Renaming very many items at once took a time that grew with the square of their number: 20,000 took 6.4 s instead of 0.14 s. Found by the load test, 0.2 s now | `file_ops::renaming_very_many_does_not_take_ever_longer` |
