# Stability tests

Does the corrected program crash, hang, grow or get slow? Computer: 16 threads, 31 GB, NVMe drive, Linux Mint, kernel 7.0, virtual screens without a graphics card. All with generated files, a home folder of their own, and limits for memory.

**Result: no crash, no endless wait and no growth was seen.** The longest single test took minutes. Hours of use have not been tried.

## Waiting for a drive that does not answer

`scripts/test-hung-drive.sh` mounts a file system that nobody serves, in a sandbox. Every access to it waits for ever. This is what a server that has gone away does.

| What | Audited program | Now |
|---|---|---|
| Properties of an item there | the window stops for ever | opens at once; the values follow or are left out |
| Closing the window while a copy is stuck there | never ends | 5.0 s |
| Closing while the settings cannot be saved | never ends | 10.0 s |
| Starting the program with a folder there | not measured | 1.05 s |
| Typing a path there | not measured | 1.05 s |
| Pasting there | not measured | 1.18 s |
| Everything else in the window meanwhile | | 0.15 s at most |

About one second is the time that the program waits for a drive before it goes on without it.

## Random use

`scripts/test-monkey.sh`: clicks, keys, dragging and typing at random in eight windows at once, while another program changes the same files.

| | |
|---|---|
| Actions | 85,502 in 25 s; 69,250 in a run before |
| Crashes | 0 |
| Slowest single action | 87 ms; 270 ms in the run before, while the computer was busy (debug build) |
| Files lost that nobody had deleted | 0 |

## Very many files

`scripts/test-stress.sh 100000`, at most 2 GB of memory allowed. "Audited" is the old program on the same computer, one right after the other.

| What | Items | Audited | Now |
|---|---|---|---|
| Read a folder | 100,000 | 25 ms | 27 ms |
| Sort by name | 100,000 | 11 ms | 11 ms |
| Search all names | 100,000 | 44 ms | 43 ms |
| Measure the space | 100,000 | 28 ms | 29 ms |
| Copy | 100,000 | 2.14 s | 2.25 s |
| Copy again, every name is taken, skip | 100,000 | 174 ms | 177 ms |
| To the Trash, one by one | 100,000 | 6.31 s | 5.75 s |
| … and Undo | 100,000 | 1.47 s | 2.33 s |
| Delete for good | 100,000 | 660 ms | 660 ms |
| Rename many | 20,000 | 144 ms | 208 ms |
| … and Undo | 20,000 | 128 ms | 247 ms |
| Move to another drive, one by one | 2,000 | 123 ms | 135 ms |
| … and Undo | 2,000 | 12.09 s | 11.47 s |
| Pack as ZIP | 20,000 | 149 ms | 140 ms |
| Unpack ZIP | 20,000 | 258 ms | 257 ms |
| Show them in the window | 100,000 | 48 ms | 47 ms |
| Slowest single step in the window | 100,000 | 17 ms | 18 ms |
| Most memory in all of these tests | | 120 MB | 124 MB |

* **Renaming and Undo take longer**, by 3 to 9 millionths of a second for each item. Before anything happens to it, each one is compared with the one that was meant. That is the correction. The differences in the other lines change from run to run.
* The first corrected version took **6.4 s** to rename 20,000 items. That was a fault of the correction (R11). It has been removed, and a test looks for it.
* **Taking back a move to another drive is slow, in both versions**: each item waits for the drive ([K46](../docs/KNOWN_ISSUES.md)), about 6 ms. It was not changed, as it is safe and the audit had not named it.

| | Before | After |
|---|---|---|
| Memory, 400 rounds of tabs, folders and searches | 25 MB | 27 MB |
| Open files | 8 | 8 |

## Start

From starting the program to the first picture, middle of 15 starts each, in turns:

| | Audited | Now |
|---|---|---|
| Overview | 130 ms (123–153) | 135 ms (125–163) |
| A folder with 10,000 files | 134 ms (121–147) | 136 ms (124–154) |
| Memory, overview / 10,000 files | 127 / 130 MB | 127 / 131 MB |
| Processor at rest | 0 % | 0 % |

The spread is larger than the difference, so this shows no real change.

## Program

| | Audited | Now |
|---|---|---|
| Size of the program | 26,098,096 bytes | 26,344,112 bytes |
| Release build from nothing | 148 s | 153 s, with other work going on |

## Other things that could end or stop it

| | Test | Result |
|---|---|---|
| Helper programs that hang, crash, or say too much | `programs.rs` (20) | pass; time limits, all of their children end |
| Damaged files and archives | `damaged_files.rs` (5), `archives.rs` (14) | pass |
| An archive with 60 GB of zeros | `stress::an_archive_bomb` | asked before, 0.2 s |
| Folders thousands deep | `safety::f21_folders_thousands_deep` | pass |
| No space left, also for the settings | `scripts/test-full-disk.sh` | pass |
| Killed at any step | `faults.rs`, `audit::b06_…` | the next start puts it right |

## Not tested

* Hours or days without a break; real slow drives; a real network share.
* A real desktop: Wayland, graphics drivers, sleeping and waking up.
* More than 100,000 files in one folder, and files larger than the memory.

## Repeat it

```sh
scripts/test-hung-drive.sh          # needs bubblewrap and systemd
scripts/test-monkey.sh
scripts/test-stress.sh 100000
scripts/test-full-disk.sh
```
