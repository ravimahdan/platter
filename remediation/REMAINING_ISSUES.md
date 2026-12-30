# What remains

State after the corrections. Nothing here was found and kept quiet; if the re-verification finds more, this page was incomplete, not the finding wrong.

## Blocks a release

| | What | Who |
|---|---|---|
| **B21** (S2) | Licence, address of the repository, application ID, contact for the packages, a dated entry in the changelog. `scripts/check-version.sh v0.1.0` and `scripts/check-metadata.sh v0.1.0` refuse a release until then | the owner |
| **Re-verification** | All corrections were tested by the one who made them. An independent check has to follow | the auditor |
| **Old packages** | The files in `dist/` hold the audited program with all its faults, B01 among them. They must not be passed on | the owner |

No S0 or S1 finding is known to be open.

## Known risks for files

| ID | What | Why it stays | How likely, how bad |
|---|---|---|---|
| K40 | Between the last comparison of an item and its removal or replacement, another program can put something else under the name | Linux has no call that does both at once | microseconds, and only if another program does this at this moment; that one item would be lost |
| K41 | Killed between making an empty temporary file and writing it down, the file stays | One of the two has to come first. The other way round, something of others could be removed | an empty hidden file; harmless |
| K42 | After a power cut, a file can be there twice, or the copy of the last one can be damaged beside its good original | The removal of originals is not forced onto the disk, as losing it costs nothing. The damaged copy already has its final name | seen in the tests; no loss, but the last copy needs a look |
| K43 | Items that *other* programs put into the Trash go back through links that belong to the user or to the system | A home folder with such links is usual, and the other program does not say what it saw | needs an attacker who can already write as the user |
| K44 | On servers, a change after the comparison that keeps size and date is not noticed | Servers tell of changes late, and their dates are not exact | seconds; needs a second person at the same file |
| – | On Linux before 6.13, an edit in the same clock step (some milliseconds) as the copy, with the same size and the old date, is not noticed | The kernel does not tell | needs a program that hides its edit on purpose |
| – | On drives without dates of creation, a new file that got the number of an old one can be taken for it by Undo. For deleting, any change counts there | Such drives give nothing else to tell by | rare; Undo only moves to the Trash |

## Known limits

* **K45** Another program that unpacks (`7z`, `unrar`) has no time limit. "Stop" ends it with all it has started.
* **K34** Two `install.sh` into the same folder at the same moment are not kept apart.
* **K03** A TAR that lacks its end on purpose is called "(incomplete)".
* Settings: if two windows save at the same moment, the last one counts (F13).
* Typing a path to a drive that does not answer can stop the window for up to about 1.2 s; closing with work that is stuck takes 5 s, with settings that cannot be saved 10 s. All of these end by themselves.
* Work folders of the preview of Office documents stay in the private cache after a crash.
* Parts that a crash of the *audited* version left behind are not removed any more, as nobody can know for certain that they are parts.

## One test that failed once

`audit_window::b01_emptying_the_trash_never_touches_what_is_open` failed once in 143 runs, while the computer was busy on purpose. It waited in vain for the message "The Trash is empty". The files that it guards were untouched. It could not be brought about again, and has not failed in any later run; probably the click of the test was lost while the list was still changing. The test now says so if a message of an error is on the screen. **If it fails again, it should be looked at, not repeated.**

## Not tested, and why

| What | Why | Gap in the audit |
|---|---|---|
| Real USB sticks, ejecting, a real network share | no such hardware may be used here; virtual ones were | G01, G04, G05 |
| Wayland; GNOME, KDE, XFCE, MATE with a person | no session here | G02 |
| A screen reader with a person who uses it | needs a person | G03 |
| ARM | no such computer | G06 |
| All twelve distributions again | see [COMPATIBILITY_TEST_REPORT.md](COMPATIBILITY_TEST_REPORT.md) for those that were | G07 |
| The Flatpak in use, with the Trash of the desktop | not repeated with the corrected program | G08 |
| A RAR with a password and the real `unrar` | the program is not free and not here | G09 |
| The workflows on GitHub | nothing may be published | G12 |
| Hours of use with slow drives | the longest run took minutes | N06 |
| ZFS, F2FS, bcachefs, `ntfs-3g` | not available here without root | G04 |

[docs/MANUAL_TESTING.md](../docs/MANUAL_TESTING.md) is the list for a person. **Nobody has gone through it yet**; the first ones to do are M04, M05, M07 and M08.
