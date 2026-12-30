# Audit

What was found when Platter was made ready for others to use, on 30 December 2026, and what became of it. The audit read all code (about 19,000 lines), ran it on a hidden screen, and tried to break it.

> **It had not found enough.** An independent check afterwards confirmed 21 of these 43 corrections. 19 were incomplete, 3 could not be checked, and there were 25 findings in all, 11 of which could cost files. In the tables, ◐ marks what was incomplete. What was still wrong and what has been done about it is in the [register](../remediation/DEFECT_RESOLUTION_REGISTER.md).

## Where it started

| | At the start | Now |
|---|---|---|
| Tests | 109 | see [TEST_REPORT.md](TEST_REPORT.md) |
| Tests that click through the window | none | 38 |
| `cargo clippy -D warnings` | not clean | clean |
| `cargo fmt --check` | 1,120 places | clean |
| Packages | none | `.deb`, `.rpm`, AppImage, `.tar.gz`, Flatpak, PKGBUILD |
| Documents | README | this folder |

## Findings

**High**: files can be lost, or something harmful can happen. **Medium**: work is lost or it hangs. **Low**: a nuisance. "Proof" is the test that failed before and passes now.

### High

| ID | What was wrong | What was done | Proof |
|---|---|---|---|
| F01 | "Replace" could move the folder that held the moved item into the Trash (`a/x/x` into `a`) | Refused when the target holds the source | `safety::f01_replacing_never_removes_the_folder_an_item_is_in` |
| F02 | Moving into the same folder through a symbolic link, with "Replace", sent the item itself to the Trash | Items are compared by device and number, not by path | `safety::f02_the_same_folder_through_a_link` |
| F03 ◐ | Moving to another drive deleted files that were added to the folder meanwhile | Only what was copied is deleted, and only if neither it nor the copy has changed since. At first, an edit that kept the date and a copy that was gone were overlooked | `safety::f03_what_is_added_while_moving_stays`, `safety::f03_what_is_changed_while_moving_stays_too` |
| F04 | A read error left a cut-off file under its real name | A copy has a temporary name until it is complete | `safety::a_file_that_cannot_be_read_leaves_nothing_behind` |
| F05 ◐ | Nothing stopped you from deleting `/`, your home folder, system folders, or a folder with a drive mounted in it | Refused, with the reason | `safety::f05_home_and_system_folders_stay` |
| F06 | Names that are not valid UTF-8 were damaged by renaming | The name stays unless you type a new one | `safety::f06_a_name_that_is_no_text_stays_as_it_is` |
| F07 | One damaged picture could end the app, also in the middle of a copy | A failing part ends alone; the job is reported as failed | `sync::a_panic_costs_one_file`, `jobs::a_job_that_panics_is_reported_and_the_next_one_runs` |
| F08 ◐ | Archives could not be made or unpacked | Built in, safe against hostile ones | all of `archives.rs` |
| F09 ◐ | The Trash of a USB stick could name a path on another drive; "Restore" would have written there | Such paths are refused | `safety::f09_a_trash_cannot_plant_files_elsewhere` |
| F10 ◐ | Files in `/tmp` had names that others could guess | Random names, private folders | code review |
| F26 | A program entry (`.desktop`) with an empty `Exec=` would have started the opened file itself | Refused | `apps::lines_of_programs` |

### Medium

| ID | What was wrong | What was done |
|---|---|---|
| F11 ◐ | A file that changed while it was copied was not noticed | Looked at before and after; said, and the copy is called "… (incomplete)" |
| F12 ◐ | If the exchange after "Replace" failed, the old item stayed in the Trash | It is put back |
| F13 ◐ | Settings: two windows could mix them up, errors were silent, a damaged file was replaced by defaults | Written whole or not at all; the damaged file is kept and said |
| F14 | A new message closed a dialog somebody was typing in | They wait for each other |
| F15 | Cut, then a failed paste, forgot what was cut | It is kept |
| F16 ◐ | Some calls that can hang ran in the window's thread | Moved to threads |
| F17 ◐ | Other programs could run for ever | Time limits; what hangs is stopped with all it started |
| F18 | Deleting a large folder could not be stopped, and showed no progress | It can, and does |
| F19 ◐ | No list of jobs, no queue, one answer for all conflicts | Jobs list, queue, merge, skip, try again |
| F20 | A first number with thousands of digits crashed "Rename many" | Limits, and calculations that cannot overflow |
| F21 | Folders thousands of levels deep overflowed the stack | A larger stack, and files opened level by level |
| F22 | Failures to open a file were silent; few terminals were known | Said; 20 terminals, and the one from `$TERMINAL` |
| F27 | Escape while renaming kept the new name | Leaves the old one |
| F28 ◐ | Held keys repeated Delete, Enter and Undo | They count once |
| F29 | Items with names near 255 bytes could not go to the Trash | Shortened there; the full name is remembered |
| F30 | The view stopped updating when the system had no change notifications left | Looks every 2 seconds instead |
| F31 | A folder reached by two paths was watched under one only | Both |
| F32 | A network drive that hung could stop the window while a folder was opened | No lock is held during calls that can hang |
| F33 ◐ | The time limit was missing for `ffmpeg` and `ffprobe` | Added |
| F34 | An unknown packing method in a ZIP was called "damaged", with a password asked for again and again | Said as what it is |
| F35 | An archive that unpacks to far more than its size could fill the drive | Asks before |

### Low

| ID | What was wrong | What was done |
|---|---|---|
| F23 ◐ | No Ctrl+N, F11, Alt+Home, Duplicate, links; no warning when an ending changes | Added. A list of recent folders is on the [roadmap](../ROADMAP.md) |
| F24 | Layout of the code differed from `rustfmt` in 1,120 places | Formatted, checked by CI |
| F25 | No log | `~/.local/state/platter/log`, without names of files |
| F36 ◐ | Screen readers were not connected; many controls had no name | Connected; a test looks for controls without a name |
| F37 | Words in light grey were too pale in some themes | At least 4.5 : 1 in all themes, checked by a test |
| F38 ◐ | After "New folder" on a slow drive, the name could not be typed | The field opens when the item appears |
| F39 | Entries that came late moved the menu under the pointer | They come at the end |
| F40 ◐ | Progress went beyond 100 % for files with gaps, or stood at 99 % while waiting for a password | Counted correctly |
| F41 | Quick look opened the next document where the last one was scrolled to | Starts at the top |
| F42 ◐ | The packages held paths of the computer they were built on, with the user's name | Built under a neutral path |
| F43 ◐ | In a Flatpak, deleted files went to a Trash that no other program sees | The shared Trash is used |

## What was looked at and found good

* No network access anywhere, no usage data, no file names in the log.
* Other programs are started with separate arguments, never through a shell, except for commands the user has written.
* No known vulnerabilities in the libraries (`cargo audit`, `cargo deny`), and none that is unused (`cargo machete`).
* Little `unsafe` code, each place with its reason.

## What stays

[KNOWN_ISSUES.md](KNOWN_ISSUES.md) lists it.
