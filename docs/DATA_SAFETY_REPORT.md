# Is it safe for my files?

What Platter does so that no file is lost, how that has been tested, and what it cannot promise. State: version 0.1.0, 30 December 2026.

**In short: not proven, and not approved.** This page once said that no way to lose files was known. An independent check then found eleven ([the register](../remediation/DEFECT_RESOLUTION_REGISTER.md)), and a second one found seven more in the corrected program. Each of them got a test that failed, and was then removed as far as Linux allows. What is known to remain is under [What can still cost a file](KNOWN_ISSUES.md#what-can-still-cost-a-file). Nobody else has checked the last corrections yet. Keep backups.

## What it promises

| Promise | How | Tested by |
|---|---|---|
| Nothing is overwritten | The last step of every copy is a rename that fails if the name is taken (`RENAME_NOREPLACE`), or something else that does where a drive does not know that. "Replace" moves the item that was shown to the Trash first, and puts it back if the exchange fails | `file_ops::conflicts_never_lose_the_old_file`, `safety::every_answer_does_what_it_says`, `faults::b10_without_the_flag_nothing_is_replaced_either` |
| Only what was meant is deleted, replaced, moved or undone, also after waiting in the list of jobs and with "Try again" | Every item is known by more than its name. Before it is deleted, it gets a hidden name and is looked at once more there; if it is another one, it gets its name back | `audit_window::b02_deleting_is_about_what_was_shown`, `audit::b08_replace_is_about_the_item_that_was_shown`, `audit::b09_undo_leaves_alone_what_it_has_not_made`, `faults::n05_what_comes_to_the_place_of_something_that_goes_stays`, `reverify::n10_a_job_that_had_to_wait_takes_only_what_was_there` |
| "Empty Trash" empties the Trash, and nothing else | The items are looked up in the Trash folders, never in the open folder. These folders are opened without following a link, and stay open until all is done, so nobody can exchange them. The note about an item goes only if the item really was in that Trash | `audit_window::b01_emptying_the_trash_never_touches_what_is_open`, `reverify::n01_a_trash_that_leads_elsewhere_is_never_emptied`, `reverify::n02_deleting_a_file_leaves_records_of_others_alone`, `reverify::n08_every_name_in_the_trash_is_emptied` |
| A half copy never looks finished | It is called `.platter-….part` until all of it has arrived, and "… (incomplete)" if the original was changed meanwhile | `safety::stopping_at_any_moment_leaves_nothing_half_done`, `audit::b17_half_a_version_never_gets_the_real_name` |
| Moving to another drive does not lose anything | Copy all, wait until the drive has written it, then read every original and every copy again and compare them byte for byte, while nobody else can write to them. Only then the originals go, and each is written again if its copy was touched in that very moment | `safety::f03_what_is_added_while_moving_stays`, `audit::b03_the_original_stays_if_its_copy_is_gone_or_edited`, `audit::b04_an_edit_that_kept_the_date_is_not_lost`, `reverify::n04_an_original_goes_only_if_its_copy_is_the_same`, `faults::n05_what_is_written_at_the_last_moment_is_not_lost`, `drives::power_cut` |
| Renaming on a drive that cannot promise not to replace does not lose an edit, and opens the file to nobody | Where nothing but copying is left, the copy can be read by the owner only until it is complete, and the original goes only after the same comparison | `faults::n06_an_edit_while_a_name_is_changed_by_copying_is_kept`, `faults::n09_a_name_that_is_changed_by_copying_never_opens_a_file_to_others` |
| What cannot be done is said, and the rest goes on | Every item has its own result, with the reason | `safety::a_file_that_cannot_be_read_leaves_nothing_behind` |
| Undo brings back the state before | Checked for all kinds of work, also with random files | `properties::nothing_is_lost` |
| The home folder, system folders, and folders with a drive in them cannot be deleted, not even by a mistake in a path | Refused before anything starts | `safety::f05_home_and_system_folders_stay` |
| An archive cannot write outside its folder | Names are checked, links are made last, everything goes to a new folder first | `archives::names_that_lead_out`, `archives::links_that_lead_out` |
| A USB stick cannot do so through its Trash either | Paths that leave the drive are refused | `safety::f09_a_trash_cannot_plant_files_elsewhere` |
| What a crash or "Stop" left is put right, and nothing else is touched | Everything that is made in an unfinished copy is written down one by one, with how it was left. Only what is still like that is removed; the rest is kept as "… (left over)", and that is said | `audit::b06_a_restart_removes_only_what_was_really_left_behind`, `reverify::n03_cancelling_keeps_what_others_have_put_into_a_copy`, `reverify::n03_starting_again_after_a_crash_keeps_what_others_have_put_into_a_copy`, `faults::b16_killed_in_the_middle_of_swapping_names` |
| Settings and bookmarks survive a full drive and two windows | Written to a new file, then renamed | `files::many_at_once_leave_one_whole_file`, `full_disk::a_tiny_drive` |
| A password is never stored, logged, or visible to others | Kept in memory only, handed to other programs through a pipe | `archives::passwords`, `programs::unpacking_with_other_programs` |

## When something goes wrong

| What | What happens |
|---|---|
| Drive full before the start | Said; nothing is written |
| Drive full in the middle | The part is removed, what is complete stays, the originals stay |
| Drive pulled out | Said; the originals stay. *Tried with a USB stick in a virtual computer (FAT, exFAT, ext4), not with a real one* |
| App killed | Originals are never touched before the copy is complete. The next start removes the parts, and gives an item that was just being deleted its name back |
| Power cut | The same. *Tried in virtual computers with six file systems, each cut off twice while 400 files were moved: every file was whole on one side or the other. Without waiting for the drive, all twelve tries lost files* |
| A drive that does not answer any more | The job waits, the window goes on, and it can be closed |
| Another program changes a file while it is copied | Noticed, said, and the copy is called "… (incomplete)". When moving, the original stays |
| Another program changes the copy while it is made | When moving, all of the original stays. When copying a folder, that is said; the bytes are not compared then |
| Another program has a file open for writing | It can be copied, but not moved to another drive: the original stays, and that is said |
| The drive reports a write error | Said, also after unpacking; no original is removed |
| "Stop", or closing the window | Asks, then as with a full drive |

## Random files, random work

* 128 random trees each for copying, moving with every answer, undoing, the Trash, and every archive format: no contents lost.
* 527,009 clicks, keys and other actions at random, in 8 windows at once, while another program changed the same folders. Then every file was looked for: none was missing. The numbers are in [CRASH_TEST_REPORT.md](CRASH_TEST_REPORT.md).

## What it does not promise

* **Delete for good and emptying the Trash cannot be undone.** Both ask first.
* **The Trash of a drive needs room.** If "Replace" cannot use the Trash, it does not replace.
* **A drive that lies.** Some USB sticks say that they have written what they have not. Eject before you pull one out.
* **Faults in the file system or in the memory of the computer.** After moving to another drive, all is compared. After copying it is not; what Linux still has in memory may differ from what a bad drive has stored.
* **Two small gaps** when an item is deleted for good and when an original goes: [K40 and K47](KNOWN_ISSUES.md#what-can-still-cost-a-file).
* **Servers.** They cannot keep others from writing to a file while it is compared ([K44](KNOWN_ISSUES.md#what-can-still-cost-a-file)).
* **Other programs.** RAR files are unpacked by `7z` or `unrar`. What they make is checked, but not that it is complete, beyond what they say themselves.
* **Two programs that write to one file at the same moment** can still spoil it between themselves.
