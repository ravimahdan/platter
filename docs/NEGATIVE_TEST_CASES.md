# Negative test cases

77 cases of wrong use, damaged input, missing rights, missing programs and other failures. In every one of them it has to say what went wrong, lose nothing, and go on working. The other cases are in [TEST_CASES.md](TEST_CASES.md).

**Where:** all on Linux Mint, kernel 7.0, x86_64, 30 December 2026, version 0.1.0.

| | |
|---|---|
| E1 | real files in a temporary folder |
| E2 | the real window code without a screen, with made-up drives |
| E3 | the same in a sandbox with a home folder in memory, at most 3 GB of memory |
| E4 | up to 100,000 files, at most 2 GB of memory |
| E5 | a file system of 4 MB in memory |
| E6 | a disc image, mounted through `udisks2` |

The name of a test says where it is: `safety::…` is in `tests/safety.rs`, `jobs::…` in `src/core/jobs.rs`. `cargo test NAME` runs one alone.

## COPY: Copy and paste

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| COPY-N01 | empty folder | Paste five times into the same folder | Five copies with names of their own | as expected | E1 | auto | passed | `safety::pasting_five_times_makes_five` |
| COPY-N02 | window on an empty folder | Press Ctrl+V again and again quickly | Every copy is there, none is mixed up | as expected | E2 | auto | passed | `ui::pasting_again_and_again_keeps_every_copy` |
| COPY-N03 | empty folder | Paste a folder into itself, into a child, and through a link to one | Refused with "inside itself"; nothing is made | as expected | E1 | auto | passed | `safety::into_itself_or_its_own_child` |
| COPY-N04 | window on an empty folder | Do the same in the window | A message; nothing has changed | as expected | E2 | auto | passed | `ui::a_folder_cannot_go_into_itself` |
| COPY-N05 | empty folder | The source is gone, or the target is gone or is a file | Said for that item; the others are copied | as expected | E1 | auto | passed | `safety::sources_and_targets_that_are_gone` |
| COPY-N06 | empty folder | A file in the folder may not be read | The others are copied, no empty or cut-off file is left, the name is said | as expected | E1 | auto | passed | `safety::a_file_that_cannot_be_read_leaves_nothing_behind` |
| COPY-N07 | empty folder | The target may not be changed | "Permission" is named as the reason; the original stays | as expected | E1 | auto | passed | `safety::a_folder_that_may_not_be_changed` |
| COPY-N08 | empty folder | The target cannot even be opened | Said; nothing has changed | as expected | E1 | auto | passed | `edges::a_target_that_cannot_be_opened` |
| COPY-N09 | empty folder | Pipes and sockets in the folder | Left out and said; it does not hang | as expected | E1 | auto | passed | `edges::pipes_and_sockets_are_left_out_and_said` |
| COPY-N10 | empty folder | The drive is too small | Said before anything is written | as expected | E1 | auto | passed | `file_ops::refuses_when_the_drive_is_too_small` |
| COPY-N11 | drive of 4 MB | The drive becomes full in the middle (a real file system of 4 MB) | Said; no part is left under a real name | as expected | E5 | auto | passed | `full_disk::a_tiny_drive` |
| COPY-N12 | empty folder | Another program goes on writing to the file | Said, and no half copy stays | as expected | E1 | auto | passed | `edges::a_file_that_grows_while_it_is_copied` |

## MOVE: Cut and move

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| MOVE-N01 | empty folder | A file is added to the folder while it moves to another drive | The new file stays, and that is said | as expected | E1 | auto | passed | `safety::f03_what_is_added_while_moving_stays` |
| MOVE-N02 | empty folder | A file is changed while it moves | The changed original stays, and that is said | as expected | E1 | auto | passed | `safety::f03_what_is_changed_while_moving_stays_too` |
| MOVE-N03 | empty folder | One file cannot be read | The original folder stays with that file | as expected | E1 | auto | passed | `file_ops::a_failed_move_keeps_the_original` |
| MOVE-N04 | empty folder | The original may not be removed | No second copy is left at the target | as expected | E1 | auto | passed | `edges::moving_what_may_not_be_removed` |
| MOVE-N05 | window on an empty folder | Paste a second time after a cut | Nothing left to move, and that is said | as expected | E2 | auto | passed | `ui::copies_cuts_and_pastes` |
| MOVE-N06 | empty folder | Move the home folder, or `/usr` | Refused with the reason | as expected | E1 | auto | passed | `safety::f05_home_and_system_folders_stay` |

## CONF: A name that is taken

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| CONF-N01 | empty folder | Copy onto a name that is taken, without asking | The old file is never lost | as expected | E1 | auto | passed | `file_ops::conflicts_never_lose_the_old_file` |
| CONF-N02 | empty folder | Copy an item onto itself | A duplicate | as expected | E1 | auto | passed | `file_ops::copying_onto_itself_makes_a_duplicate` |
| CONF-N03 | empty folder | Move `a/x/x` into `a` with "Replace" | Refused, as it would remove the folder it is in | as expected | E1 | auto | passed | `safety::f01_replacing_never_removes_the_folder_an_item_is_in` |
| CONF-N04 | empty folder | A new name with `/` in it | Asked again | as expected | E1 | auto | passed | `safety::every_answer_does_what_it_says` |

## NEW: New folders and files

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| NEW-N01 | window on an empty folder | Names that are empty, too long, or have `/` | Refused with the reason, the field stays open | as expected | E2 | auto | passed | `ui::a_bad_name_is_refused_with_a_reason` |
| NEW-N02 | empty folder | Many threads make "New folder" at once | Each gets a name of its own | as expected | E1 | auto | passed | `safety::many_new_folders_at_once_all_get_a_name` |

## NAME: Rename one or many

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| NAME-N01 | empty folder | A name that is taken | Refused; nothing is replaced | as expected | E1 | auto | passed | `safety::renaming_never_replaces` |
| NAME-N02 | empty folder | One of many cannot be renamed | None is; what was done is put back | as expected | E1 | auto | passed | `edges::renaming_many_when_one_fails` |
| NAME-N03 | window on an empty folder | Type letters that are shortcuts, then Escape | No shortcut runs, the old name stays | as expected | E2 | auto | passed | `ui::typing_a_name_does_not_run_shortcuts` |
| NAME-N04 | empty folder | Change the ending of a file | Asked, but only about real endings | as expected | E1 | auto | passed | `dialogs::asks_only_about_real_endings` |

## TRASH: Trash and restore

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| TRASH-N01 | empty folder | Restore where something else has the name now | Asks; the other one is not lost | as expected | E1 | auto | passed | `edges::restoring_where_something_else_is` |
| TRASH-N02 | empty folder | Restore to a folder that is gone | The folder is made again | as expected | E1 | auto | passed | `safety::restoring_to_a_folder_that_is_gone_or_a_name_that_is_taken` |
| TRASH-N03 | empty folder | An item without its note | Said; it stays in the Trash | as expected | E1 | auto | passed | `safety::an_item_the_trash_knows_nothing_about` |
| TRASH-N04 | empty folder | A USB stick whose Trash names a path outside of it | Refused; nothing is written there | as expected | E1 | auto | passed | `safety::f09_a_trash_cannot_plant_files_elsewhere` |
| TRASH-N05 | drive of 4 MB | `.Trash` of a drive is a link, or a file has its name | Not used; nothing is lost | as expected | E5 | auto | passed | `full_disk::a_tiny_drive` |
| TRASH-N06 | window on an empty folder | Hold the Delete key down | Only what was selected goes | as expected | E2 | auto | passed | `ui::trash_undo_and_deleting_for_good` |

## DEL: Delete for good

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| DEL-N01 | window on an empty folder | Shift+Delete with nothing selected | Nothing happens | as expected | E2 | auto | passed | `ui::trash_undo_and_deleting_for_good` |
| DEL-N02 | empty folder | Delete the home folder, also written as `Documents/../../me` | Refused with the reason | as expected | E1 | auto | passed | `safety::f05_home_and_system_folders_stay` |
| DEL-N03 | empty folder | An item in a folder that may not be changed | Said, with "permission" as the reason | as expected | E1 | auto | passed | `safety::a_folder_that_may_not_be_changed` |

## PACK: Make archives

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| PACK-N01 | empty folder | A file cannot be read | Said; the rest is in the archive | as expected | E1 | auto | passed | `archives::a_file_that_cannot_be_read_is_said` |
| PACK-N02 | empty folder | A file gets shorter while it is packed | Said; everything else in the archive can be used | as expected | E1 | auto | passed | `edges::a_file_that_becomes_shorter_while_it_is_packed` |
| PACK-N03 | drive of 4 MB | The drive becomes full | Said; no half archive is left | as expected | E5 | auto | passed | `full_disk::a_tiny_drive` |

## UNPACK: Unpack archives

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| UNPACK-N01 | empty folder | Names with `../`, or full paths | Nothing is written outside the folder | as expected | E1 | auto | passed | `archives::names_that_lead_out` |
| UNPACK-N02 | empty folder | A link that leads out, then a file through it; hard links to files outside | Refused | as expected | E1 | auto | passed | `archives::links_that_lead_out` |
| UNPACK-N03 | empty folder | Devices, pipes, setuid rights | Left out; rights that give power are dropped | as expected | E1 | auto | passed | `archives::devices_pipes_and_rights` |
| UNPACK-N04 | empty folder | Cut off or changed at many places, all formats | Said; nothing half done, no crash | as expected | E1 | auto | passed | `archives::damaged_archives` |
| UNPACK-N05 | empty folder | A text file that is called `.zip` | Said that it is no archive | as expected | E1 | auto | passed | `archives::what_is_no_archive` |
| UNPACK-N06 | window on an empty folder | A wrong password, again and again | Asked again; Escape leaves nothing behind | as expected | E2 | auto | passed | `ui::archives_with_a_password` |
| UNPACK-N07 | window on an empty folder | A damaged archive, in the window | Said; nothing is left | as expected | E2 | auto | passed | `ui::a_damaged_archive_is_reported` |
| UNPACK-N08 | many files | 60 GB of zeros in a few MB | Asks before 2 GB are written; "No" leaves nothing | as expected | E4 | auto | passed | `stress::an_archive_bomb` |
| UNPACK-N09 | drive of 4 MB | The drive becomes full | Said; nothing half done is left | as expected | E5 | auto | passed | `full_disk::a_tiny_drive` |
| UNPACK-N10 | empty folder | Something behind the end of a `.gz` | Does no harm | as expected | E1 | auto | passed | `archives::something_behind_the_end_of_a_gz_harms_nothing` |
| UNPACK-N11 | empty folder | Take out a file whose name leads out, or names that are not on the list | Nothing is written outside the folder | as expected | E1 | auto | passed | `archives::chosen_files_never_lead_out` |
| UNPACK-N12 | empty folder | Take single files out of a damaged archive | What is whole arrives; what is missing is said | as expected | E1 | auto | passed | `archives::single_files_out_of_a_damaged_archive` |

## JOBS: Progress, pause, stop, queue

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| JOBS-N01 | window on an empty folder | A part fails, then "Try again" | Only that part is done again | as expected | E2 | auto | passed | `ui::a_locked_folder_is_reported_and_tried_again` |
| JOBS-N02 | empty folder | A job panics | Said as failed; the next one runs | as expected | E1 | auto | passed | `jobs::a_job_that_panics_is_reported_and_the_next_one_runs` |

## SAFE: Crashes, own files, log

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| SAFE-N01 | empty folder | The settings file is damaged | A copy is kept, it starts with defaults, and says so | as expected | E1 | auto | passed | `config::a_damaged_file_is_kept_and_said` |
| SAFE-N02 | empty folder | Anything at all in the settings file | No crash | as expected | E1 | auto | passed | `properties::nonsense_in_settings` |
| SAFE-N03 | empty folder | Many programs write the same file | One whole file, never a mix | as expected | E1 | auto | passed | `files::many_at_once_leave_one_whole_file` |
| SAFE-N04 | drive of 4 MB | No room to save the settings | The old ones stay whole | as expected | E5 | auto | passed | `full_disk::a_tiny_drive` |
| SAFE-N05 | empty folder | The system has no room for another thread | Logged; no crash | as expected | E1 | auto | passed | `sync::a_thread_that_cannot_start_is_reported` |
| SAFE-N06 | window on an empty folder | The shown folder is deleted by another program | Said; the way out works | as expected | E2 | auto | passed | `ui::a_folder_that_goes_away_while_it_is_open` |
| SAFE-N07 | empty folder | Four `install.sh` at once | One after the other, nothing left over | as expected | E1 | auto | passed | `installer::two_at_once_wait_for_each_other` |

## LIST: Reading and watching folders

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| LIST-N01 | empty folder | A folder that is not there, or may not be read | Said, with the reason | as expected | E1 | auto | passed | `listing::errors_are_reported` |
| LIST-N02 | window on an empty folder | Type a path that is not there | Said; you stay where you are | as expected | E2 | auto | passed | `ui::a_path_that_is_not_there` |

## OPEN: Open files, programs, terminal, as root

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| OPEN-N01 | empty folder | No program is installed at all | Said for each thing that needs one | as expected | E1 | auto | passed | `programs::opening_without_any_program` |
| OPEN-N02 | empty folder | The program fails at once | Its message is shown | as expected | E1 | auto | passed | `programs::opening_and_what_goes_wrong` |
| OPEN-N03 | empty folder | Close the question for the password of "as root" | No error | as expected | E1 | auto | passed | `programs::as_root` |
| OPEN-N04 | empty folder | File names with quotes, `$()`, line breaks, bytes that are no text | Reach the program unchanged; no shell sees them | as expected | E1 | auto | passed | `programs::names_that_are_no_text_reach_programs_whole` |
| OPEN-N05 | empty folder | A program entry with an empty or broken `Exec=` | Never starts the file itself | as expected | E1 | auto | passed | `apps::lines_of_programs` |
| OPEN-N06 | policy of an installed Platter | "As root" from a Platter in another place, or with a policy that lets no window through | The policy is not relied on | as expected | E1 | auto | passed | `apps::the_question_for_root_belongs_to_one_program` |

## LOOK: Quick look, preview, thumbnails

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| LOOK-N01 | empty folder | Pictures changed at random bytes, thousands of them | No crash | as expected | E1 | auto | passed | `damaged_files::pictures_changed_at_random` |
| LOOK-N02 | empty folder | A picture that claims 100,000 x 100,000 pixels | Refused; no memory is taken | as expected | E1 | auto | passed | `damaged_files::pictures_that_claim_to_be_enormous` |
| LOOK-N03 | empty folder | Drawings that contain themselves | Refused; no hang | as expected | E1 | auto | passed | `damaged_files::drawings_that_never_end` |
| LOOK-N04 | empty folder | Damaged documents and films | Said | as expected | E1 | auto | passed | `damaged_files::documents_and_films` |
| LOOK-N05 | empty folder | `ffmpeg` never ends | Stopped after its time | as expected | E1 | auto | passed | `programs::sound_and_video` |

## DRIVE: Drives

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| DRIVE-N01 | empty folder | A drive that does not answer | Said after a while; the window goes on | as expected | E1 | auto | passed | `programs::drives_that_do_not_answer` |
| DRIVE-N02 | empty folder | Unmount the running system | Not offered | as expected | E1 | auto | passed | `overview::the_running_system_stays_mounted` |
| DRIVE-N03 | made-up programs | A wrong password for an encrypted drive | Said; the password is on no command line | as expected | E1 | auto | passed | `programs::an_encrypted_drive_is_unlocked_and_mounted` |

## PROPS: Properties and permissions

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| PROPS-N01 | empty folder | Something inside cannot be read | Said; the rest is changed | as expected | E1 | auto | passed | `edges::rights_of_what_cannot_be_read` |

## SET: Settings, themes, dates

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| SET-N01 | empty folder | Unknown lines and nonsense values | Kept, or the default is used | as expected | E1 | auto | passed | `config::nonsense_falls_back` |

## MENU: Own entries in the right-click menu

| ID | Before | Steps | Expected | Actual | Where | How | Status | Test |
|---|---|---|---|---|---|---|---|---|
| MENU-N01 | empty folder | File names that look like commands | Put in as one quoted word | as expected | E1 | auto | passed | `actions::file_names_cannot_become_commands` |
| MENU-N02 | empty folder | A command that fails | Its message is shown | as expected | E1 | auto | passed | `actions::failures_are_explained` |
