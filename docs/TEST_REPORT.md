# Test report

Version 0.1.0, 31 December 2026, **after the second corrections (N01 to N15) what the owner found on a real desktop, and the known issues that could be closed**, on one computer: Linux Mint, kernel 7.0, x86_64, 16 threads, 31 GB. What has not been run is listed at the end.

The first form of this report said that all was well: 285 tests had passed. An independent check then found 25 faults that they had not found. After these were corrected, 376 tests passed, and a second check found 15 more faults. So a long list of passed tests is no proof. For each fault there is now at least one test that was also run on the old program and failed there.

The tables below are from before the last changes of that day. These were: files dragged into other programs, changing the owner, the known issues K01, K02, K06, K07, K10, K12, K41, K50, K52, K54 and K57. What was run again after them:

| After the last changes | |
|---|---|
| Automatic tests | 501 passed, 0 failed, 8 ignored, with Rust 1.101: those below, and one with a real encrypted disc image. Before that, one of 499 had failed under load, and had found a fault: a file chosen while a job ended did not stay chosen ([changelog](../CHANGELOG.md)) |
| Random use for 30 seconds, a full drive, a drive that hangs | passed |
| 10,000 files, six file systems, the pulled and the slow stick, power cuts, servers | passed with the program before K01, K10, K12 and K57, and not run again: these have not touched the work on files |
| Wayland, `scripts/test-wayland.sh` | 10 checks on each of GNOME Shell 46 and 48, KWin 5.27 and 6.3, Sway 1.9 and 1.10: all 60 passed |
| A drive with real LUKS encryption, through the real `udisks2`, in a virtual machine | a wrong key file and a wrong password are refused, the right key file opens it: `mount::a_real_encrypted_drive_opens_with_its_key_file` |
| Packages | the `.deb` on Ubuntu 24.04 and Debian 12, the `.rpm` on Fedora 45 and Rocky Linux 9: installed, used, installed again, removed. `udisks2` comes along. Not on openSUSE, whose server gave out a damaged list of packages that day. Those of the test version 0.1.0-rc.1, made before the last corrections in the window: also the AppImage and the archive on Debian 12, and the PKGBUILD on Arch |
| `clippy`, `rustfmt`, `cargo doc`, `shellcheck` | no warnings |
| Coverage, `cargo deny`, the other packages | not run again |

On 1 January 2027 "Recent" was added to the sidebar, its icon and that of the Trash were given the colour of the folders, and a maximised window is now remembered. After that, on the same computer:

| After these changes | |
|---|---|
| Automatic tests | 510 passed, 0 failed, 8 ignored, with Rust 1.96; 1.95 builds |
| A drive that hangs, a full drive, random use for 30 seconds, 10,000 files | passed. The first one had found a fault: one recent file on a drive that does not answer kept the whole list empty. Its test, `hung::recent_files_on_it`, failed before the correction |
| The program itself on a virtual X11 screen | opens a file and notes it; GTK reads that, and what GTK adds shows up by itself; the list is there after a restart |
| The size of the window, under the window managers muffin and metacity (X11, zoom 1.3) | the same after closing and starting again: resized, maximised, and made smaller again after that |
| Six file systems, the pulled and the slow stick, power cuts | passed |
| Wayland, `scripts/test-wayland.sh`, on Ubuntu 24.04 | all 30 passed, twice. Before that, one had failed on GNOME, "dragged in from another program", while four virtual machines were running; alone it passed every time. That a maximised window is remembered has not been tried on Wayland |
| Servers | passed three times. Before that, it had failed once: the Windows share answered "not supported". Why is not known. This part of the program is the same as in 0.1.0-rc.1 |
| `clippy`, `rustfmt`, `cargo doc`, `shellcheck` | no warnings |
| Packages, coverage, `cargo deny` | not run on this computer. GitHub makes and tries the packages, and runs `cargo deny`, for every version |

Later that day each folder got a view of its own, and Enter and Space were put right in questions. After that, on the same computer, which had got a newer system in the meantime (Ubuntu 26.04 below Linux Mint):

| After these changes, 0.1.0-rc.4 | |
|---|---|
| Automatic tests | 524 passed, 0 failed, 8 ignored, with Rust 1.96 |
| Found on the way | four faults in the new views, each with a test that failed before the correction: windows that closed at once lost the views of each other, views that could not be written were lost, keys changed the view of folders out of sight, and views could not be forgotten while the setting was off |
| A full drive, random use for 30 seconds, 10,000 files | passed |
| A drive that hangs | passed, but not with `scripts/test-hung-drive.sh`: AppArmor of the newer system does not let `bwrap` mount. The same tests were started with `unshare` instead |
| The program itself on a virtual X11 screen | the views are there after a restart. With 2000 folders remembered, the first frame comes after about 60 ms instead of 50 |
| Six file systems, the pulled and the slow stick, power cuts | passed |
| Wayland, on Ubuntu 24.04 | all 30 passed, with the program from `scripts/build-portable.sh`: one made on the newer system does not start there |
| Servers | not run: AppArmor of the newer system does not let the service for servers mount in a container. This part of the program is the same as in 0.1.0-rc.2, where it passed |
| `clippy`, `rustfmt`, `cargo doc` | no warnings |
| Packages | the `.deb` on Ubuntu 26.04. GitHub makes and tries all of them, and runs `cargo deny`, for every version |
| Coverage | not run |
| `zbus` 5.19.3 instead of 5.19.2, the last change of all | the automatic tests, `clippy` and the packages again; the other lines are from before it |

## Result

| | |
|---|---|
| Automatic tests | **481 passed, 0 failed**, with Rust 1.96 and with 1.101, the newest one. 16 of these do nothing without a sandbox or a virtual machine, and were run there. 7 are ignored: 5 load tests and one of the clipboard on Wayland, which were run by themselves, and one with a real disc image, `mount::mounts_and_unmounts`, which was not run |
| Tests in a sandbox or a virtual machine | all passed: a full drive, a drive that hangs, six file systems, a stick that is pulled out, a slow stick, 12 power cuts, an SSH server and a Windows share in a container. All of them were run again on the present code, and five more power cuts on made-up drives of 8 TB |
| Cases for users ([TEST_CASES.md](TEST_CASES.md), [NEGATIVE_TEST_CASES.md](NEGATIVE_TEST_CASES.md)) | 200 of 201 passed, 1 not run. That was before the corrections; it was not gone through again |
| Random use | 128,637 actions on the present code, 1,068,859 before: 0 panics, no file lost |
| Warnings: `clippy -D warnings` (Rust 1.96 and 1.101), `cargo fmt --check`, `cargo doc -D warnings`, `shellcheck` | none |
| Oldest Rust, 1.95 | builds |
| Known holes in libraries | none; three libraries without further updates ([K33](KNOWN_ISSUES.md)) |
| Licences of libraries (`cargo deny`) | all may be passed on under MIT, Apache-2.0 or GPL-3.0. Checked before the second corrections; the libraries have not changed since |

## Tests by kind

| Where | Tests | |
|---|---|---|
| `src/` | 171 | single functions |
| `tests/file_ops.rs`, `safety.rs`, `edges.rs` | 65 | work on real files |
| `tests/audit.rs`, `audit_window.rs` | 43 | the findings of the first independent check, and names being typed while something else happens |
| `tests/reverify.rs` | 23 | the findings of the second one |
| `tests/faults.rs` | 28 | errors of the system and being killed at a chosen moment, with `strace` |
| `tests/installer.rs`, `packaging.rs` | 21 | `install.sh`, the packages, the gate for a release |
| `tests/archives.rs` | 26 | archives of all formats, also hostile ones |
| `tests/properties.rs` | 9 | each with 128 random inputs |
| `tests/damaged_files.rs` | 5 | thousands of changed files |
| `tests/ui.rs`, `window_programs.rs` | 44 | the window |
| `tests/clipboard.rs` | 4 | files on the clipboard, between two programs; one is for Wayland and ignored |
| `tests/programs.rs` | 23 | other programs, that fail and hang too |
| `tests/full_disk.rs`, `stress.rs`, `monkey.rs`, `hung.rs`, `drives.rs`, `servers.rs` | 23 | limits, drives and servers; run by scripts |
| `tests/mount.rs` | 2 | a real disc image, and an encrypted one; ignored |
| `tests/docs.rs` | 2 | these documents |

## Coverage

Lines of code that the tests reach on 31 December, measured with the LLVM tools of the same Rust version, only what `cargo test` runs by itself. The first form of this report had 90.6 %, but with random use included, which changes from run to run; the independent check measured 84.93 % for the old code without it:

| Part | Reached | Aim | |
|---|---|---|---|
| All | **86.20 %** of 26,395 lines | 85 % | reached |
| `core` | 90.07 % | | |
| `ui` | 82.04 % | | |
| Work on files: `core/ops`, `core/archive`, `trash`, `jobs`, `unfinished`, `aside` | **91.90 %** of 7,159 lines | 95 % | **not reached** |

What is missing in the last line is nearly all of one sort: answers to errors of the system in the middle of an operation, such as a drive that fails between two calls. They have been read, not run. `ui/frame.rs`, which draws with OpenGL on the real screen, and `core/drives.rs`, which needs real drives, are hardly covered either.

## Packages

Tried in containers with the present program on eight distributions, on more with earlier ones ([matrix](COMPATIBILITY_MATRIX.md)).

| Checker | Says |
|---|---|
| `desktop-file-validate` | nothing |
| `appstreamcli validate` | nothing to correct |
| `lintian`, for a `.deb` with the licence in it | nothing |
| `rpmlint`, `actionlint` | not run again after the corrections |

## What tests found on the way

Many tests failed at first because the app was wrong. These failed because the test was wrong, and were corrected: a few that waited a fixed time and were too impatient on a busy computer, and the check after removing a package, which asked a shell that remembered where the program had been.

On 31 December, two tests failed when they were measured for coverage on a busy computer. One was too impatient. The other one had found something: when work ended with a report, or asked a question, while a name was typed in the list, the keys went there, and the half of the name became the name. Looking at that showed that the Enter which ended the name then closed the report, unread. Both are corrected, with tests that fail on the old program.

Two tests of the second independent check failed in about one of ten runs on a busy computer. One emptied the Trash that another one was using. Others stopped a copy too late, when it was finished already; they now make sure that it stands still in the middle, and begin again with new files if not. After that, `reverify.rs` was run 27 times on busy processors, and the other tests of work on files 70 times, without a failure. The search also led to a fault in the app: a note about running work could be seen for a moment before it was locked.

Repeating also found a fault in the last correction, before it was passed on. When a folder was deleted for good that had been written to a moment before, files in it were sometimes kept, as if somebody had just changed them: Linux gives some files a date that is a little ahead of the clock for the others. The first run of all tests had passed.

The test in which a stick is pulled out failed two times in more than a hundred on a very busy computer: the virtual stick could not be read yet, and the script tried only once. It waits now.

Of about 90 power cuts with NTFS, a few left a drive that the driver of Linux refused to open, and the test took that for lost files. Four of these drives were looked at: the driver had left the table of files and its copy out of step. After `ntfsfix`, every file that had been moved there was whole. The script repairs such a drive now, says so, and then looks as strictly as before ([K58](KNOWN_ISSUES.md)).

On GitHub, on ARM, two more failed because they were wrong. One made a call fail that ARM does not have. The other one, about access lists, had never really run before: the sandbox here refused the made-up user in it, the test said "skipped", and was counted as passed. It runs everywhere now, and all tests have passed on ARM since. Looking at it led to one more fault: the rights of a copy were set in the wrong order.

On Wayland, dragging worked in GNOME and Sway at first, but in KDE nothing that was dragged over the window arrived. KDE says so only to the first part of a program that asks to be told, GNOME only to the last, and the clipboard for text that comes with the window library asks as well. Platter asks twice now, and the script changes the focus often in between, as the order in GNOME depends on that.

## Not tested

* **On a real desktop by a person along a list**: [MANUAL_TESTING.md](MANUAL_TESTING.md) is open.
* A whole desktop other than Cinnamon. On Wayland, the window was used in GNOME Shell, KWin and Sway, on screens that exist only in memory. KDE Plasma, XFCE, MATE and LXQt were not tried.
* Dragging files in the Wayland session of Cinnamon. Its window manager, muffin, tells all programs wrong places of the mouse on a virtual screen; a GTK program could not drag anything within its own window there either.
* The real question for the password when an owner is changed.
* A computer with ARM, by a person. The tests have run there, on GitHub.
* Real USB sticks along the list. The owner has copied to one, and it was pulled out too early once: the original stayed. In a virtual machine, a stick was pulled out many times.
* A real server, and connecting from the Flatpak.
* A screen reader with a person who uses one.
* Upgrading from an older version, as there is none. Installing over the same version was tried.
