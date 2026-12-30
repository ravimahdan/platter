# Feature regression matrix

Does everything that worked still work? The features are those of the matrix of the audit. "Result" is about the automatic tests on the corrected code, in debug and release builds. A person has not gone through the window by hand: see [docs/MANUAL_TESTING.md](../docs/MANUAL_TESTING.md).

| Feature | Changed by the corrections? | Tests | Result | Not shown by them |
|---|---|---|---|---|
| Copy, paste, copy to, duplicate | yes: B05, B14, B17, B20 | `file_ops.rs`, `safety.rs`, `edges.rs`, `ui::copies_cuts_and_pastes`, `ui::copies_to_a_chosen_folder_and_by_dragging`, `drives::copying_and_moving_there_and_back` | pass | real slow drives |
| Move on the same drive | yes: B10, B13, B23 | `safety.rs`, `properties.rs`, `faults::b10_the_trash_and_moving_work_without_the_flag` | pass | |
| Move to another drive | yes: B03, B04 | `file_ops::moving_between_drives_and_back`, `audit.rs`, `drives::power_cut` | pass | real hardware |
| Conflicts, merging | yes: B08, B13 | `safety::every_answer_does_what_it_says`, `safety::an_answer_for_all_counts_only_for_the_same_sort`, `ui::a_name_that_is_taken_is_asked_about` | pass | |
| New files, folders, templates | a little | `ui::makes_and_names_a_folder`, `file_ops::new_files_have_contents_and_never_replace`, `safety::many_new_folders_at_once_all_get_a_name` | pass | |
| Rename one | yes: B10, B19, R01 | `file_ops::renaming`, `safety::renaming_never_replaces`, `drives::renaming_many_at_once` | pass | input methods (IME) |
| Rename many | yes: B16 | `ui::renames_many_at_once`, `edges::renaming_many_when_one_fails`, `faults.rs` | pass | |
| Trash, restore | yes: B07, B08, B18 | `file_ops::trash_and_restore`, `file_ops::other_drives_use_their_own_trash`, `edges::odd_things_in_the_trash` | pass | the Trash of a real desktop |
| Empty Trash | yes: B01 | `audit_window.rs` | pass | |
| Delete for good | yes: B02 | `ui::trash_undo_and_deleting_for_good`, `file_ops::deleting_a_link_keeps_its_target`, `safety::f21_folders_thousands_deep` | pass | |
| Undo | yes: B09, B23 | `properties.rs` (128 random trees for each kind), `audit.rs` | pass | |
| Making archives | a little: B05 | `archives::every_format_there_and_back`, `archives::others_can_read_ours_and_we_theirs`, `archives::passwords` | pass | |
| Unpacking | yes: B12, B15 | `archives.rs`, `edges::zip_archives_of_other_programs`, `edges::links_inside_an_archive` | pass | |
| Other programs for archives | yes: F17 | `programs::unpacking_with_other_programs`, `programs::looking_into_archives_with_7zip` | pass | the real `unrar` |
| List of jobs, pause, stop, skip, again | no | `ui::work_can_be_paused_and_stopped`, `file_ops::a_paused_copy_waits_and_then_finishes`, `safety::leaving_out_one_file_goes_on_with_the_next` | pass | accuracy of the time left |
| Cleaning up at the start | yes: B06, B16 | `audit.rs`, `faults.rs`, `file_ops::copies_cut_short_are_removed_on_the_next_start` | pass | |
| Navigation, history, path bar | no | `ui::a_path_that_is_not_there`, `ui::every_view_and_window_opens` | pass | |
| Refresh, watching | no | unit tests of `watch.rs`, `ui::a_folder_that_goes_away_while_it_is_open` | pass | |
| Tabs, two sides | no | `ui::sorting_searching_tabs_and_sides` | pass | |
| Second window, full screen, edges | no | `ui::works_in_a_tiny_and_in_a_huge_window` | pass | a real desktop |
| List, icons, columns, zoom | no | `ui::every_view_and_window_opens` | pass | |
| Selecting | no | `ui.rs` | pass | |
| Clipboard | no | `ui::pasting_again_and_again_keeps_every_copy` | pass | other programs |
| Dragging | no | `ui::copies_to_a_chosen_folder_and_by_dragging` | pass | other programs |
| Menus, keys | a little: B01 | `ui::the_menu_key_opens_a_menu_for_the_arrow_keys`, `ui::typing_a_name_does_not_run_shortcuts`, `audit_window::f28_holding_undo_or_enter_counts_once` | pass | |
| Hidden files, sorting, search | no | `ui::sorting_searching_tabs_and_sides` | pass | |
| Bookmarks, sidebar | no | `ui::duplicates_links_and_bookmarks`, `window_programs::bookmarks_have_names` | pass | |
| Thumbnails, icons | a little: B05 | `damaged_files.rs`, `window_programs::chooses_the_usual_program_and_icons` | pass | |
| Preview, quick look | yes: R03, F33 | `ui::quick_look_at_every_kind`, `window_programs::looks_at_documents_films_and_music`, `audit_window::f41_quick_look_starts_at_the_top` | pass | |
| Properties, permissions | yes: R02 | `ui::properties_change_rights`, `file_ops::rights_for_everything_inside`, `hung::it_goes_away_while_it_is_open` | pass | |
| Open, open with, usual app | no | `programs.rs`, `window_programs::opens_files_and_programs` | pass | real programs |
| Terminal, as root, own actions | no | `programs::a_terminal_starts_in_the_folder`, `programs::as_root`, `window_programs::an_action_from_the_beginning_to_the_end` | pass | a real `pkexec` |
| Links | a little | `safety::links_are_copied_as_links`, `edges::links_get_free_names_and_need_something_to_lead_to` | pass | |
| Overview of drives, map of space | no | `ui::the_overview_and_its_menus` | pass | |
| Mount, unmount, eject | no | `window_programs::drives_are_mounted_and_let_go`, with a stand-in | pass | **real drives: blocked**, as in the audit |
| Settings | yes: B05, F16 | `window_programs::every_setting`, `files::many_at_once_leave_one_whole_file`, `hung::settings_that_cannot_be_saved` | pass | |
| Colours, dates, language | no | unit tests of `themes.rs`, `dates.rs` | pass | |
| Names for screen readers, keyboard only | dialogs only | `ui::everything_has_a_name_for_screen_readers` | pass | a person with a screen reader |
| Installing, removing | yes: B11, B22 | `installer.rs`, `packaging.rs`, packages in containers | see [COMPATIBILITY_TEST_REPORT.md](COMPATIBILITY_TEST_REPORT.md) | |

Shortcuts, menus, settings and their file, and the command line were not changed. The list of shortcuts (F1) and the menus are the same code as before, but for the two entries about deleting, which now look at the items first.
