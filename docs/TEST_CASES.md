# Test cases

133 cases: what each feature should do (`P`), limits (`B`), stopping (`C`), recovering (`R`) and load (`S`). Wrong use and failures are in [NEGATIVE_TEST_CASES.md](NEGATIVE_TEST_CASES.md), packages in [COMPATIBILITY_MATRIX.md](COMPATIBILITY_MATRIX.md), what a person has to look at in [MANUAL_TESTING.md](MANUAL_TESTING.md).

These are the cases that matter for users. There are more tests for details of the code.

**Where:** all on Linux Mint, kernel 7.0, x86_64, 30 December 2026, version 0.1.0.

| | |
|---|---|
| E1 | real files in a temporary folder |
| E2 | the real window code without a screen, with made-up drives |
| E3 | the same in a sandbox with a home folder in memory, at most 3 GB of memory |
| E4 | up to 100,000 files, at most 2 GB of memory |
| E5 | a file system of 4 MB in memory |
| E6 | a disc image, mounted through `udisks2` |
| E7 | GNOME, KDE and Sway with Wayland on virtual screens, in containers |

The name of a test says where it is: `safety::…` is in `tests/safety.rs`, `jobs::…` in `src/core/jobs.rs`. `cargo test NAME` runs one alone.

## COPY: Copy and paste

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| COPY-P01 | empty folder | A folder with files, links, rights and dates is copied | The copy has the same contents, links, rights and dates | as expected | E1 | auto | passed | `file_ops::copies_a_tree_with_links_modes_and_dates` |
| COPY-P02 | window on an empty folder | Select a file, Ctrl+C, open a folder, Ctrl+V | The file is in both places | as expected | E2 | auto | passed | `ui::copies_cuts_and_pastes` |
| COPY-P03 | window on an empty folder | Right-click, "Copy to…", choose a folder; drag a file onto a folder | The file arrives; Escape and dropping it on itself change nothing | as expected | E2 | auto | passed | `ui::copies_to_a_chosen_folder_and_by_dragging` |
| COPY-P04 | empty folder | Copy a file with extended attributes | They are on the copy | as expected | E1 | auto | passed | `edges::tags_are_copied_along` |
| COPY-P05 | window on an empty folder | Duplicate | A second one with a free name | as expected | E2 | auto | passed | `ui::duplicates_links_and_bookmarks` |
| COPY-B01 | empty folder | Files of 0 bytes and of sizes around every buffer limit, by each way of copying | Every byte is the same | as expected | E1 | auto | passed | `file_ops::contents_survive_every_copy_path` |
| COPY-B02 | empty folder | A file with large gaps | The copy has the same gaps and takes no more room | as expected | E1 | auto | passed | `file_ops::sparse_files_stay_sparse` |
| COPY-B03 | empty folder | A tree so deep that its path has 4,000 characters | Copied, then deleted, without a crash | as expected | E1 | auto | passed | `safety::f21_folders_thousands_deep` |
| COPY-B04 | empty folder | Links that lead nowhere, to themselves, in circles, upwards | Copied as links; none is followed | as expected | E1 | auto | passed | `safety::links_are_copied_as_links` |
| COPY-B05 | empty folder | 128 trees with random names (any bytes) and contents, copied and undone | The same tree, then nothing left | as expected | E1 | auto | passed | `properties::copying_and_taking_it_back` |
| COPY-C01 | empty folder | Stop a copy | Nothing half done is left | as expected | E1 | auto | passed | `file_ops::cancelling_leaves_nothing_behind` |
| COPY-C02 | empty folder | Stop at many different moments | Every file is whole or not there | as expected | E1 | auto | passed | `safety::stopping_at_any_moment_leaves_nothing_half_done` |
| COPY-R01 | empty folder | The app was killed in the middle of a copy, then started again | The unfinished parts are removed, nothing else is | as expected | E1 | auto | passed | `file_ops::copies_cut_short_are_removed_on_the_next_start` |
| COPY-S01 | many files | 100,000 small files, then all of them again | All there; the second time every one is skipped | as expected | E4 | auto | passed | `stress::one_folder_with_many_files` |
| COPY-P06 | an X server of its own | Copy and cut files, paste them in another program, and the other way round; also 60,000 at once | They arrive as files, and cut stays cut | as expected | E1 | auto | passed | `clipboard::other_programs_understand_it` |
| COPY-P08 | window on an X server of its own | Another program offers files, but no text; Ctrl+V | Pasted once V comes up; a typed "v", or a V that went down in another window, pastes nothing | as expected | E1 | auto, and once in a real window | passed | `keys::ctrl_v_without_any_text_is_noticed_once_v_comes_up`, `keys::a_v_that_went_down_elsewhere_pastes_nothing` |
| COPY-P07 | an X server of its own | Copy files, then end the program | The desktop is asked to keep them | as expected | E1 | auto | passed | `clipboard::it_is_handed_over_at_the_end` |
| COPY-P09 | an X server of its own | Drag files over another program and back, let go, let go where they are not wanted, Escape | Only what is let go over a window that wants them arrives, as a copy; nothing goes into our window below it | as expected | E1 | auto, and once with a GTK program | passed | `dragout::files_go_to_the_window_under_the_pointer` |
| COPY-P10 | GNOME, KDE, Sway | Drag a file into another program; out, back and into a folder; let go outside; Escape; from another program into the window, also after the focus has changed often | It arrives where it is let go, once; otherwise nothing happens, and the next drag works | as expected | E7 | auto, with a GTK program | passed | `scripts/test-wayland.sh` |
| COPY-P11 | GNOME, KDE, Sway | Copy and cut files, paste them in another program, and the other way round | They arrive as files, and always the last ones that were copied | as expected | E7 | auto, with a GTK program | passed | `scripts/test-wayland.sh` |

## MOVE: Cut and move

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| MOVE-P01 | window on an empty folder | Ctrl+X, Ctrl+V on the same drive | Moved at once | as expected | E2 | auto | passed | `ui::copies_cuts_and_pastes` |
| MOVE-P02 | empty folder | Move to another drive and back | The same contents, and nothing left behind | as expected | E1 | auto | passed | `file_ops::moving_between_drives_and_back` |
| MOVE-B01 | empty folder | Move into the folder it is in, through a link, with "Replace" | Nothing happens; the item stays | as expected | E1 | auto | passed | `safety::f02_the_same_folder_through_a_link` |
| MOVE-B02 | empty folder | 128 random trees moved or copied onto each other with every answer | No contents are ever lost, and Undo goes back | as expected | E1 | auto | passed | `properties::nothing_is_lost` |
| MOVE-C01 | empty folder | Stop a move to another drive | Every file is whole in at least one of the two places | as expected | E1 | auto | passed | `safety::stopping_at_any_moment_leaves_nothing_half_done` |
| MOVE-C02 | two drives | Stop while the copy is compared | The copy is gone, the original whole | as expected | E1 | auto | passed | `file_ops::stopping_at_the_very_end` |
| MOVE-C03 | two drives | The same, while something is written to either of them | Nothing that was written is lost | as expected | E1 | auto | passed | `file_ops::stopping_at_the_very_end_takes_nothing_from_others` |
| MOVE-C04 | two drives | Killed while the copy goes again | The original or the copy is whole; nothing half done after the next start | as expected | E1 | auto | passed | `faults::k50_killed_while_a_copy_is_taken_back` |

## CONF: A name that is taken

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| CONF-P01 | empty folder | Answer Replace, Keep both, Skip, Rename and Cancel, for a copy and a move | Each does what it says, and Undo brings the old state back | as expected | E1 | auto | passed | `safety::every_answer_does_what_it_says` |
| CONF-P02 | window on an empty folder | The same in the window | The question names both files; Skip, Stop and Escape change nothing | as expected | E2 | auto | passed | `ui::a_name_that_is_taken_is_asked_about` |
| CONF-P03 | empty folder | Replace a folder with a folder | They are not mixed; the old one is in the Trash | as expected | E1 | auto | passed | `file_ops::replacing_a_folder_does_not_mix_the_two` |
| CONF-B01 | empty folder | "For all" answered about folders, then a file comes | It asks again, as this is another sort of question | as expected | E1 | auto | passed | `safety::an_answer_for_all_counts_only_for_the_same_sort` |

## NEW: New folders and files

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| NEW-P01 | window on an empty folder | Ctrl+Shift+N, type a name, Enter | The folder is there, with that name | as expected | E2 | auto | passed | `ui::makes_and_names_a_folder` |
| NEW-P02 | empty folder | New file from a template, with an ending, as blank Office file | It is there and opens as what it is | as expected | E1 | auto | passed | `file_ops::new_files_have_contents_and_never_replace` |
| NEW-P03 | empty folder | Blank Office files | They are whole, and hold nobody's name | as expected | E1 | auto | passed | `newfile::blank_office_files_are_whole_and_name_nobody` |
| NEW-P04 | empty folder | Templates of the user | Offered by name | as expected | E1 | auto | passed | `newfile::templates_are_offered_by_name` |
| NEW-B01 | empty folder | Free names for many items with random names | Always free, never too long | as expected | E1 | auto | passed | `properties::a_free_name_is_free` |

## NAME: Rename one or many

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| NAME-P01 | empty folder | F2, a new name, Enter | Renamed | as expected | E1 | auto | passed | `file_ops::renaming` |
| NAME-P02 | window on an empty folder | Select many, F2, a pattern with numbers | All renamed as shown before | as expected | E2 | auto | passed | `ui::renames_many_at_once` |
| NAME-P03 | empty folder | Upper and lower case, first number, replacing words | The names shown are the names made | as expected | E1 | auto | passed | `rename::makes_new_names` |
| NAME-P04 | window on a folder | Work ends with a report, asks something, or changes the list while a name is typed there | The name goes on; the report or question comes after it, and is not closed by the Enter that ended the name | as expected | E2 | auto | passed | `audit_window::a_report_waits_until_a_name_in_the_list_is_finished`, `audit_window::a_question_is_not_answered_by_the_enter_before_it`, `audit_window::a_name_in_a_long_list_can_be_typed_while_the_list_changes`, `audit_window::a_name_out_of_sight_can_be_finished` |
| NAME-B01 | empty folder | Spaces, line breaks, emoji, `*`, `$(reboot)`, `-rf` as names | Allowed as Linux allows them, and never run | as expected | E1 | auto | passed | `safety::names_linux_allows_are_allowed` |
| NAME-B02 | empty folder | Names that change places among each other | Everyone gets the new name | as expected | E1 | auto | passed | `file_ops::renaming_many_at_once` |
| NAME-B03 | empty folder | A name that is not valid UTF-8, Enter without a change | The name stays byte by byte | as expected | E1 | auto | passed | `safety::f06_a_name_that_is_no_text_stays_as_it_is` |
| NAME-S01 | many files | 10,000 files renamed at once | All renamed | as expected | E4 | auto | passed | `stress::renaming_and_packing_many` |

## TRASH: Trash and restore

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| TRASH-P01 | empty folder | Delete, then restore from the Trash | Back in its place | as expected | E1 | auto | passed | `file_ops::trash_and_restore` |
| TRASH-P02 | window on an empty folder | Delete, Ctrl+Z | Back in its place | as expected | E2 | auto | passed | `ui::trash_undo_and_deleting_for_good` |
| TRASH-P03 | empty folder | An item on another drive | Goes to the Trash of that drive | as expected | E1 | auto | passed | `file_ops::other_drives_use_their_own_trash` |
| TRASH-B01 | empty folder | 128 random names, also not valid UTF-8 and 255 bytes long | There and back, name by name | as expected | E1 | auto | passed | `properties::trash_and_back` |
| TRASH-B02 | empty folder | Links, and names that are no text | Come back as they were | as expected | E1 | auto | passed | `edges::odd_things_in_the_trash` |
| TRASH-P04 | empty folder | Old notes without an item, when the Trash is emptied | They go; new ones and other files stay | as expected | E1 | auto | passed | `trash::finds_old_notes_without_an_item` |

## DEL: Delete for good

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| DEL-P01 | window on an empty folder | Shift+Delete, then "Delete" | Gone, after a question | as expected | E2 | auto | passed | `ui::trash_undo_and_deleting_for_good` |
| DEL-P02 | empty folder | Delete a link | What it leads to stays | as expected | E1 | auto | passed | `file_ops::deleting_a_link_keeps_its_target` |
| DEL-P03 | window on an empty folder | Shift+Delete, Tab to "Cancel", Enter | Nothing is deleted | as expected | E2 | auto | passed | `ui::enter_on_cancel_does_not_delete` |
| DEL-B01 | empty folder | A tree thousands of folders deep | Gone, without a crash | as expected | E1 | auto | passed | `safety::f21_folders_thousands_deep` |
| DEL-B02 | drive of 4 MB | With no room left on the drive | Deleting still works | as expected | E5 | auto | passed | `full_disk::a_tiny_drive` |
| DEL-C01 | empty folder | Stop before it begins | Nothing is touched | as expected | E1 | auto | passed | `edges::stopped_before_it_begins` |
| DEL-S01 | many files | 100,000 files | All gone | as expected | E4 | auto | passed | `stress::one_folder_with_many_files` |

## UNDO: Undo

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| UNDO-P01 | window on an empty folder | Ctrl+Z after copy, move, rename, new, permissions, Trash | The state before | as expected | E2 | auto | passed | `ui::trash_undo_and_deleting_for_good` |
| UNDO-B01 | empty folder | After "Replace" | The old file is back, the new one is where it was | as expected | E1 | auto | passed | `safety::every_answer_does_what_it_says` |
| UNDO-B02 | empty folder | After each of 128 random copies and moves | Exactly the tree from before | as expected | E1 | auto | passed | `properties::nothing_is_lost` |
| UNDO-P02 | two drives | Move 205 files to another drive, some to names that are taken, then Undo | All back together, under their old names; one that was changed since stays | as expected | E1 | auto | passed | `file_ops::a_move_across_drives_is_taken_back_together` |

## PACK: Make archives

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| PACK-P01 | empty folder | Each of the 7 formats, with files, links and empty folders | Unpacked again it is the same | as expected | E1 | auto | passed | `archives::every_format_there_and_back` |
| PACK-P02 | empty folder | `tar`, `unzip` and `7z` read ours, and we read theirs | The same contents | as expected | E1 | auto | passed | `archives::others_can_read_ours_and_we_theirs` |
| PACK-P03 | window on an empty folder | In the window: Compress, choose, OK | The archive is there | as expected | E2 | auto | passed | `ui::compresses_and_extracts` |
| PACK-P04 | empty folder | With a password (ZIP, 7z) | Opens with it only; it is never written anywhere | as expected | E1 | auto | passed | `archives::passwords` |
| PACK-B01 | empty folder | Every strength in every format | Unpacked again it is the same | as expected | E1 | auto | passed | `edges::every_strength` |
| PACK-B02 | empty folder | Nothing in it | An empty archive that opens | as expected | E1 | auto | passed | `edges::an_archive_with_nothing_in_it` |
| PACK-B03 | empty folder | The archive goes into the folder that is packed; same names from two folders | It does not pack itself; both files are in it | as expected | E1 | auto | passed | `archives::compressing_what_is_not_easy` |
| PACK-B04 | empty folder | Random names and contents in every format | The same again; what ZIP and 7z cannot hold is said | as expected | E1 | auto | passed | `properties::archives_keep_names_and_contents` |
| PACK-C01 | empty folder | Stop | Nothing is left | as expected | E1 | auto | passed | `archives::stopping_leaves_nothing` |
| PACK-S01 | many files | 10,000 files, ZIP, tar.zst and 7z | All in it | as expected | E4 | auto | passed | `stress::renaming_and_packing_many` |

## UNPACK: Unpack archives

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| UNPACK-P01 | window on an empty folder | "Extract here", in the window | One folder with everything | as expected | E2 | auto | passed | `ui::compresses_and_extracts` |
| UNPACK-P02 | empty folder | Formats we do not know (RAR and others), with a program for them | Unpacked by it, under the same rules | as expected | E1 | auto | passed | `programs::unpacking_with_other_programs` |
| UNPACK-P03 | empty folder | ZIP files of other programs: old Windows names, two passwords, a rare method | Read, or said what is missing | as expected | E1 | auto | passed | `edges::zip_archives_of_other_programs` |
| UNPACK-B01 | empty folder | Five times next to each other | Five folders | as expected | E1 | auto | passed | `archives::unpacking_next_to_what_is_there` |
| UNPACK-B02 | empty folder | The same name many times in one archive | The last counts, as with `tar`; nothing outside is replaced | as expected | E1 | auto | passed | `archives::the_same_name_many_times` |
| UNPACK-P04 | window on an empty folder | Space on an archive, choose with click, Ctrl and Ctrl+A, "Extract here" and "Extract to…" | Only what was chosen; can be undone | as expected | E2 | auto | passed | `ui::takes_single_files_out_of_an_archive` |
| UNPACK-P05 | empty folder | Single files and folders, in all 7 formats | The same as in the archive, without the folders around them | as expected | E1 | auto | passed | `archives::single_files_and_folders_out_of_every_format` |
| UNPACK-P06 | empty folder | Single files with a password (ZIP, 7z) | Asked only if a chosen file is locked | as expected | E1 | auto | passed | `archives::single_files_with_a_password` |
| UNPACK-P07 | empty folder | Single files with 7z and `unrar` | Only what was chosen arrives | as expected | E1 | auto | passed | `programs::single_files_with_other_programs` |
| UNPACK-B03 | empty folder | Two chosen files with the same name, and one that is there already | Both arrive; the one that was there is asked about | as expected | E1 | auto | passed | `archives::chosen_files_whose_name_is_taken` |
| UNPACK-B04 | empty folder | Chosen links and second names of files | They work, or are left out and that is said | as expected | E1 | auto | passed | `archives::chosen_links_and_second_names` |
| UNPACK-B05 | empty folder | First, last and middle file of a 7z block | Whole | as expected | E1 | auto | passed | `archives::single_files_out_of_7z_blocks` |
| UNPACK-B06 | empty folder | Old names with backslashes | Shown and unpacked as folders | as expected | E1 | auto | passed | `archives::old_names_with_backslashes_have_folders` |
| UNPACK-C01 | empty folder | Stop, in all 7 formats | Nothing is left | as expected | E1 | auto | passed | `archives::stopping_leaves_nothing` |
| UNPACK-C03 | empty folder | Stop while taking out files; try again | Nothing is left; the second try works | as expected | E1 | auto | passed | `archives::taking_out_can_be_stopped_and_tried_again` |
| UNPACK-C02 | empty folder | Stop another program that unpacks | It ends, with all it started | as expected | E1 | auto | passed | `programs::another_program_can_be_stopped` |
| UNPACK-P08 | empty folder | Single files out of a RAR archive with the real `unrar` | Only these, also with odd names | as expected | E1 | auto | passed | `archives::single_files_out_of_a_rar_archive` |
| UNPACK-P09 | programs that only pretend | A RAR archive, a chosen name like `*` | 7-Zip is asked first if it knows RAR | as expected | E1 | auto | passed | `programs::k02_odd_names_in_a_rar_archive_are_for_7z` |
| UNPACK-B08 | programs that only pretend | Another program fills the drive while a small archive is unpacked | No question about its size | as expected | E1 | auto | passed | `programs::only_what_is_unpacked_counts_as_large` |
| UNPACK-B07 | empty folder | A compressed TAR without the mark at its end | Whole; if it is cut off, that is said | as expected | E1 | auto | passed | `archives::a_compressed_tar_without_the_mark_at_its_end` |

## JOBS: Progress, pause, stop, queue

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| JOBS-P01 | empty folder | Start more jobs than may run at once | A few run, the others wait, all end | as expected | E1 | auto | passed | `jobs::many_jobs_run_a_few_at_a_time_and_all_end` |
| JOBS-P02 | empty folder | Pause and go on | It waits, then finishes; the wait is not counted as work | as expected | E1 | auto | passed | `file_ops::a_paused_copy_waits_and_then_finishes` |
| JOBS-P03 | window on an empty folder | See, pause and stop in the window (Ctrl+J) | The list shows it | as expected | E2 | auto | passed | `ui::work_can_be_paused_and_stopped` |
| JOBS-P04 | window on an empty folder | Click on a file while the list of jobs is open | The list goes away, the click counts | as expected | E2 | auto | passed | `ui::the_jobs_make_room_for_the_next_click` |
| JOBS-P05 | a slow drive | Copy a large file | The bar goes along with the drive | as expected | E1 | auto | passed | `copy::how_much_is_written_at_once_follows_the_drive` |
| JOBS-P06 | window on an empty folder | Click on the button for file jobs after all has ended | What has ended is listed | as expected | E2 | auto | passed | `ui::the_jobs_make_room_for_the_next_click` |
| JOBS-B01 | empty folder | Progress at its end | Never 100 % before all is done | as expected | E1 | auto | passed | `progress::never_all_done_before_the_end` |
| JOBS-B02 | empty folder | Two jobs in the same folder | The second waits | as expected | E1 | auto | passed | `jobs::a_job_waits_for_the_one_it_would_disturb` |
| JOBS-C01 | empty folder | Take a waiting job off the list | It never starts | as expected | E1 | auto | passed | `jobs::a_waiting_job_can_be_taken_off_the_list` |
| JOBS-C02 | empty folder | Leave out the file that is being copied | Goes on with the next | as expected | E1 | auto | passed | `safety::leaving_out_one_file_goes_on_with_the_next` |
| JOBS-C03 | window on an empty folder | Close the window while a copy runs | Asks; after "Stop" nothing half done is left | as expected | E2 | auto | passed | `ui::closing_while_work_goes_on` |
| JOBS-S01 | many files | 300 rounds of copy, undo, pack, unpack, delete | Memory and open files do not grow | as expected | E4 | auto | passed | `stress::hundreds_of_rounds_do_not_add_up` |

## SAFE: Crashes, own files, log

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| SAFE-P01 | empty folder | A panic in a part of the app | Costs that one picture or job, not the app | as expected | E1 | auto | passed | `sync::a_panic_costs_one_file` |
| SAFE-P02 | empty folder | Log what went wrong | Without names of files | as expected | E1 | auto | passed | `log::stamps` |
| SAFE-C01 | two drives | Killed right after a hidden file was made | Nothing is left after the next start | as expected | E1 | auto | passed | `faults::k41_killed_right_after_something_was_made` |
| SAFE-S01 | files in a sandbox | Clicks, keys and text at random, in 8 windows, while another program changes the folders | No panic, no file lost | as expected | E3 | auto | passed | `monkey::random_use` |
| SAFE-S02 | many files | 400 rounds of tabs, folders and searches in the window | Memory does not grow | as expected | E4 | auto | passed | `stress::hundreds_of_rounds_do_not_add_up` |

## LIST: Reading and watching folders

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| LIST-P01 | empty folder | Files, folders, links, pipes and odd names | Listed as what they are | as expected | E1 | auto | passed | `listing::lists_types_links_and_odd_names` |
| LIST-P02 | empty folder | Another program makes and removes files | The view follows | as expected | E1 | auto | passed | `watch::reports_changes` |
| LIST-B01 | empty folder | A folder reached by two paths | Both views follow | as expected | E1 | auto | passed | `watch::a_folder_under_two_paths` |
| LIST-B02 | empty folder | A large folder | Complete | as expected | E1 | auto | passed | `listing::large_folder_is_complete` |
| LIST-S01 | many files | 100,000 files in the window, some coming and going | No step longer than a moment | as expected | E4 | auto | passed | `stress::the_window_with_many_files` |
| LIST-P03 | empty folder | A file grows where the system reports nothing | Noticed within seconds, once | as expected | E1 | auto | passed | `watch::a_new_size_is_noticed_without_notices` |

## WIN: Views, tabs, windows, keyboard

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| WIN-P01 | window on an empty folder | List, icons, columns, tabs, two sides, all windows | All open and close | as expected | E2 | auto | passed | `ui::every_view_and_window_opens` |
| WIN-P02 | window on an empty folder | Sort, search, tabs, sides by keyboard | As the keys say | as expected | E2 | auto | passed | `ui::sorting_searching_tabs_and_sides` |
| WIN-P03 | window on an empty folder | A folder with names of every kind | Shown and opened | as expected | E2 | auto | passed | `ui::names_of_every_kind` |
| WIN-B01 | window on an empty folder | 320 x 240 up to 3840 x 2160, changed while open | No crash, nothing painted outside | as expected | E2 | auto | passed | `ui::works_in_a_tiny_and_in_a_huge_window` |
| WIN-B02 | empty folder | The toolbar at every width | Always fits | as expected | E1 | auto | passed | `chrome::the_toolbar_always_fits` |
| WIN-P04 | empty folder | The selection after the folder is read again | Stays | as expected | E1 | auto | passed | `tab::selection_survives_a_reload` |
| WIN-P05 | window on an empty folder | Arrows and renaming in compact and tiles | Across and down, as it looks | as expected | E2 | auto | passed | `ui::the_arrows_walk_through_compact_and_tiles` |
| WIN-P06 | empty folder | Open a place that a window shows already | That window is asked to come forward; one that is gone does not matter | as expected | E1 | auto | passed | `single::only_the_window_that_shows_it_answers` |
| WIN-P07 | GNOME, KDE, and Sway set to allow it | Another program starts Platter for a folder that a window shows already | That window comes to the front, no second one opens | as expected | E7 | auto | passed | `scripts/test-wayland.sh`, `single::the_word_of_the_desktop_arrives` |
| WIN-P08 | window on an empty folder | Another view, order and size in some folders, then from one to the other; columns in between | Each is as it was left; columns go along and change nothing of that | as expected | E2 | auto | passed | `ui::each_folder_keeps_its_view` |
| WIN-P09 | window on an empty folder | Make a view the usual one, go back to it, forget all, turn it off | Folders without a view of their own follow the usual one | as expected | E2 | auto | passed | `ui::the_usual_view_can_be_changed` |
| WIN-B03 | empty folder | Two windows change the views of different folders | Both are kept | as expected | E1 | auto | passed | `views::two_windows_keep_the_views_of_each_other` |
| WIN-R01 | window on an empty folder | Change views while they cannot be written, then close the window and open another | That is said, and they are written later | as expected | E2 | auto | passed | `views::views_are_written_sooner_or_later` |
| WIN-S01 | empty folder | Eight windows write their views at once | None is lost | as expected | E1 | auto | passed | `views::windows_that_close_at_once_lose_nothing` |
| WIN-B04 | window on an empty folder | The keys for a view in the overview and the Trash | No other folder is shown in another way | as expected | E2 | auto | passed | `ui::a_view_is_only_chosen_where_it_is_seen` |
| WIN-P10 | window on an empty folder | Forget the views when remembering them is turned off | They can be forgotten all the same | as expected | E2 | auto | passed | `ui::views_can_be_forgotten_when_it_is_off` |

## FIND: Filter, search, sort

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| FIND-P01 | empty folder | Search by words, with and without hidden files | Finds what fits | as expected | E1 | auto | passed | `search::finds_by_words_and_respects_hidden` |
| FIND-P02 | empty folder | Sort by name, number in the name, owner, date made | As a person would | as expected | E1 | auto | passed | `listing::natural_order` |
| FIND-B01 | empty folder | Random names in any order | The order never contradicts itself | as expected | E1 | auto | passed | `properties::an_order_is_an_order` |
| FIND-P03 | empty folder | Filter, folders first | As chosen | as expected | E1 | auto | passed | `listing::arranging_filters_and_puts_folders_first` |

## OPEN: Open files, programs, terminal, as root

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| OPEN-P01 | window on an empty folder | Open with the usual app, with another, in a terminal, as root | The right program gets the right file | as expected | E2 | auto | passed | `window_programs::opens_files_and_programs` |
| OPEN-P02 | empty folder | Choose the usual app | Kept for next time | as expected | E1 | auto | passed | `programs::the_usual_program` |
| OPEN-P03 | empty folder | Open a terminal | It starts in this folder | as expected | E1 | auto | passed | `programs::a_terminal_starts_in_the_folder` |
| OPEN-P04 | empty folder | A new window of an AppImage | Starts the AppImage, not what is inside | as expected | E1 | auto | passed | `apps::a_new_window_starts_the_appimage` |
| OPEN-P05 | made-up environments of X11 and Wayland | Build the command line for "as root", with and without the policy | With it, `pkexec /usr/bin/platter`; without it or without `DISPLAY`, by way of `env` as before | as expected | E1 | auto | passed | `apps::root_finds_the_screen` |
| OPEN-P06 | made-up programs | "Open with" | The likely ones come first | as expected | E1 | auto | passed | `apps::the_likely_programs_come_first` |
| OPEN-P07 | window with stand-ins for other programs | "Open as root", then change the size of the app | The new window is told the whole look at the start and each change, and nothing else of the settings | as expected | E1 | auto, and once with two real windows | passed | `window_programs::opens_files_and_programs`, `looks::root_looks_like_the_user`, `looks::nothing_but_the_look_is_taken` |

## LOOK: Quick look, preview, thumbnails

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| LOOK-P01 | window on an empty folder | Space on one file of each kind | Shown, or said why not | as expected | E2 | auto | passed | `ui::quick_look_at_every_kind` |
| LOOK-P02 | window on an empty folder | Documents, films, music | Pages, picture and sound | as expected | E2 | auto | passed | `window_programs::looks_at_documents_films_and_music` |
| LOOK-P03 | window on an empty folder | Archives, long texts, fonts | Contents, any line, letters | as expected | E2 | auto | passed | `window_programs::looks_into_archives_texts_and_fonts` |
| LOOK-P04 | empty folder | Photos turned by the camera | Upright | as expected | E1 | auto | passed | `thumbs::large_photos_keep_their_shape_and_direction` |
| LOOK-P05 | window on an empty folder | Ctrl+L and Ctrl+F during quick look | Quick look makes room for what is typed | as expected | E2 | auto | passed | `ui::quick_look_makes_room_for_typing` |
| LOOK-B01 | empty folder | A text with very long lines; other encodings; made shorter while it is read | Shown, no crash | as expected | E1 | auto | passed | `damaged_files::texts_of_any_kind` |

## DRIVE: Drives

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| DRIVE-P01 | window on an empty folder | Mount, open, unmount, eject (made-up drives) | The right command for the right drive | as expected | E2 | auto | passed | `window_programs::drives_are_mounted_and_let_go` |
| DRIVE-P02 | disc image | Mount and unmount a real disc image | Mounted, refused while in use, then unmounted | – | E6 | auto | not run | `mount::mounts_and_unmounts` |
| DRIVE-P03 | window on an empty folder | The overview and its menus | Every entry can be reached | as expected | E2 | auto | passed | `ui::the_overview_and_its_menus` |
| DRIVE-B01 | empty folder | Names with spaces, reserved blocks, system partitions | Read correctly | as expected | E1 | auto | passed | `drives::mountinfo_with_spaces_and_optional_fields` |
| DRIVE-P04 | window on an empty folder | Unlock an encrypted drive (made-up) | It asks for the password, then shows the folder | as expected | E2 | auto | passed | `window_programs::an_encrypted_drive_asks_for_its_password` |
| DRIVE-P05 | programs that only pretend; window on an empty folder | Unlock an encrypted drive with a key file; with one that is empty, too large or no file | The whole file is the key; the others are refused with a reason | as expected | E1, E2 | auto | passed | `programs::k10_a_key_file_unlocks_a_drive`, `window_programs::an_encrypted_drive_can_have_a_key_file` |
| DRIVE-P06 | disc image with LUKS | A wrong key file, a wrong password, the right key file | Refused twice, then open | as expected | E6 | by hand, in a virtual machine | passed | `mount::a_real_encrypted_drive_opens_with_its_key_file` |

## SPACE: What is using the space

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| SPACE-P01 | empty folder | Measure a folder | The same sum as `du` | as expected | E1 | auto | passed | `scan::agrees_with_du` |
| SPACE-P02 | empty folder | The map | Fills the space without overlap | as expected | E1 | auto | passed | `scan::treemap_fills_the_space_without_overlap` |

## PROPS: Properties and permissions

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| PROPS-P01 | window on an empty folder | Change rights in the window, then undo | Changed, then as before | as expected | E2 | auto | passed | `ui::properties_change_rights` |
| PROPS-P02 | empty folder | For everything inside | Folders stay open to their owner | as expected | E1 | auto | passed | `file_ops::rights_for_everything_inside` |
| PROPS-P03 | programs that only pretend | Give an item to another user; close the question for the password; another item in its place | Only the item that was looked at | as expected | E1 | auto | passed | `programs::k07_an_item_is_given_to_another_user` |

## SIDE: Sidebar and bookmarks

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| SIDE-P01 | window on an empty folder | Add, rename, move and remove bookmarks | Kept, and seen by other file managers | as expected | E2 | auto | passed | `window_programs::bookmarks_have_names` |
| SIDE-P02 | window on an empty folder | The tree of folders | Follows the open folder, folds, shows new folders | as expected | E2 | auto | passed | `ui::the_tree_follows_the_open_folder` |
| SIDE-P03 | window on an empty folder | Connect to a server without GVfs | Says what is missing | as expected | E2 | auto | passed | `ui::a_server_is_asked_for` |
| SIDE-P04 | window on an empty folder | Scroll the sidebar at 100, 130 and 200 % | "Overview" stays, the rest goes below the toolbar | as expected | E2 | auto | passed | `ui::the_sidebar_scrolls_below_the_toolbar` |
| SIDE-P05 | window on an empty folder | Recent files: noted by another program, sorted, shown in their folder | The last one first; new ones appear by themselves | as expected | E2 | auto | passed | `ui::recent_files` |
| SIDE-P06 | programs that only pretend | Open files, also with "Open with", and once with the desktop told not to remember files | All but that one are under "Recent" | as expected | E2 | auto | passed | `window_programs::opened_files_are_recent_ones` |
| SIDE-P07 | a drive that does not answer | Recent files on it and elsewhere | The others are listed and noted all the same | as expected | E2 | auto | passed | `hung::recent_files_on_it` |
| SIDE-B01 | empty folder | Add the same twice | Once | as expected | E1 | auto | passed | `bookmarks::adds_reorders_and_never_repeats` |

## SET: Settings, themes, dates

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| SET-P01 | window on an empty folder | Every switch, there and back | Works at once | as expected | E2 | auto | passed | `window_programs::every_setting` |
| SET-P02 | empty folder | Save and read | The same | as expected | E1 | auto | passed | `config::round_trip` |
| SET-P03 | empty folder | All 14 themes and 16 accent colours | Words have at least 4.5 : 1 of contrast | as expected | E1 | auto | passed | `theme::the_themes_that_come_with_it_are_readable` |
| SET-B01 | empty folder | A desktop theme with odd colours | Still readable | as expected | E1 | auto | passed | `theme::any_palette_stays_readable` |
| SET-P04 | empty folder | Every date style, 12 and 24 hours | As the language or the setting says | as expected | E1 | auto | passed | `dates::every_style` |
| SET-P05 | window without a folder | Begin with Home | A new window and a new tab show Home | as expected | E2 | auto | passed | `ui::it_can_begin_in_home` |
| SET-P06 | window on an empty folder | Every button under "More" | What it opens is in front; the settings come back after the actions and the shortcuts | as expected | E2 | auto | passed | `ui::what_the_settings_open_comes_to_the_front` |
| SET-B02 | empty folder | The app icon in the colours of the desktop, on and off | Only our own icon files are replaced and removed | as expected | E1 | auto | passed | `appicon::only_our_own_files_are_replaced_and_removed` |

## MENU: Own entries in the right-click menu

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| MENU-P01 | window on an empty folder | Make an entry, use it, change it, remove it | It runs what was written | as expected | E2 | auto | passed | `window_programs::an_action_from_the_beginning_to_the_end` |
| MENU-P02 | empty folder | Actions made for Nemo | Appear where they should | as expected | E1 | auto | passed | `actions::nemo_actions_appear_where_they_should` |
| MENU-B01 | window on an empty folder | An entry that needs long to decide | Comes at the end; nothing moves under the pointer | as expected | E2 | auto | passed | `window_programs::a_slow_entry_comes_at_the_end` |

## ICON: Icons and colours of folders

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| ICON-P01 | window on an empty folder | A folder in another colour, with an icon, with a picture | Shown, and by other file managers too | as expected | E2 | auto | passed | `window_programs::chooses_the_usual_program_and_icons` |
| ICON-B01 | empty folder | Colours on grey and on empty pictures | No crash, still visible | as expected | E1 | auto | passed | `tint::a_grey_folder_takes_the_colour_too` |

## READ: Screen readers and keyboard only

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| READ-P01 | window on an empty folder | Go through every window with the Tab key | Every control has a name | as expected | E2 | auto | passed | `ui::everything_has_a_name_for_screen_readers` |
| READ-P02 | window on an empty folder | The menu key, then arrows and Enter | The menu opens and works | as expected | E2 | auto | passed | `ui::the_menu_key_opens_a_menu_for_the_arrow_keys` |
| READ-P03 | window on an empty folder | Tab to a place in the sidebar, then Enter or Space, while a file is selected | The place opens, and not the file. The arrows give the keys back to the list | as expected | E2 | auto | passed | `ui::enter_and_space_are_for_the_button_that_tab_led_to` |
