# Test report

Version 0.1.0, 30 December 2026, **after the second corrections (N01 to N15)**, on one computer: Linux Mint, kernel 7.0, x86_64, 16 threads, 31 GB. What has not been run is listed at the end.

The first form of this report said that all was well: 285 tests had passed. An independent check then found 25 faults that they had not found. After these were corrected, 376 tests passed, and a second check found 15 more faults. So a long list of passed tests is no proof. For each fault there is now at least one test that was also run on the old program and failed there.

## Result

| | |
|---|---|
| Automatic tests | **422 passed, 0 failed**, in debug and release builds; 15 of these do nothing without a sandbox or a virtual machine, and were run there. 6 are ignored: 5 load tests, which were run by themselves, and one with a real disc image, `mount::mounts_and_unmounts`, which was not run |
| Tests in a sandbox or a virtual machine | all passed: a full drive, a drive that hangs, six file systems, a stick that is pulled out, 12 power cuts |
| Cases for users ([TEST_CASES.md](TEST_CASES.md), [NEGATIVE_TEST_CASES.md](NEGATIVE_TEST_CASES.md)) | 200 of 201 passed, 1 not run. That was before the corrections; it was not gone through again |
| Random use | 61,743 actions on the present code, 612,511 before: 0 panics, no file lost |
| Warnings: `clippy -D warnings`, `cargo fmt --check`, `cargo doc -D warnings` | none |
| Oldest Rust, 1.95 | builds |
| Known holes in libraries | none; three libraries without further updates ([K33](KNOWN_ISSUES.md)) |
| Licences of libraries (`cargo deny`) | all may be passed on under MIT, Apache-2.0 or GPL-3.0. Checked before the second corrections; the libraries have not changed since |

## Tests by kind

| Where | Tests | |
|---|---|---|
| `src/` | 150 | single functions |
| `tests/file_ops.rs`, `safety.rs`, `edges.rs` | 63 | work on real files |
| `tests/audit.rs`, `audit_window.rs` | 39 | the findings of the first independent check |
| `tests/reverify.rs` | 23 | the findings of the second one |
| `tests/faults.rs` | 24 | errors of the system and being killed at a chosen moment, with `strace` |
| `tests/installer.rs`, `packaging.rs` | 18 | `install.sh`, the packages, the gate for a release |
| `tests/archives.rs` | 14 | archives of all formats, also hostile ones |
| `tests/properties.rs` | 9 | each with 128 random inputs |
| `tests/damaged_files.rs` | 5 | thousands of changed files |
| `tests/ui.rs`, `window_programs.rs` | 38 | the window |
| `tests/programs.rs` | 21 | other programs, that fail and hang too |
| `tests/full_disk.rs`, `stress.rs`, `monkey.rs`, `hung.rs`, `drives.rs` | 21 | limits and drives; run by scripts |
| `tests/mount.rs` | 1 | a real disc image; ignored |
| `tests/docs.rs` | 2 | these documents |

## Coverage

Lines of code that the tests reach, measured with the LLVM tools of the same Rust version, only what `cargo test` runs by itself. The first form of this report had 90.6 %, but with random use included, which changes from run to run; the independent check measured 84.93 % for the old code without it:

| Part | Reached | Aim | |
|---|---|---|---|
| All | **86.00 %** of 24,154 lines | 85 % | reached |
| `core` | 90.30 % | | |
| `ui` | 81.21 % | | |
| Work on files: `core/ops`, `core/archive`, `trash`, `jobs`, `unfinished`, `aside` | **91.39 %** of 6,621 lines | 95 % | **not reached** |

What is missing in the last line is nearly all of one sort: answers to errors of the system in the middle of an operation, such as a drive that fails between two calls. They have been read, not run. `ui/frame.rs`, which draws with OpenGL on the real screen, and `core/drives.rs`, which needs real drives, are hardly covered either.

## Packages

Tried in containers with the present program on eight distributions, on more with earlier ones ([matrix](COMPATIBILITY_MATRIX.md)).

| Checker | Says |
|---|---|
| `desktop-file-validate` | nothing |
| `appstreamcli validate` | one warning: no homepage yet |
| `lintian` | one warning: no copyright notice, as there is no licence yet |
| `rpmlint`, `shellcheck`, `actionlint` | not run again after the corrections |

## What tests found on the way

Tests that failed at first, because the app was wrong, are in the [audit](PROJECT_AUDIT.md). These failed because the test was wrong, and were corrected: a few that waited a fixed time and were too impatient on a busy computer, and the check after removing a package, which asked a shell that remembered where the program had been.

## Not tested

* **On a real desktop by a person along a list**: [MANUAL_TESTING.md](MANUAL_TESTING.md) is open.
* GNOME, KDE Plasma, XFCE, MATE, LXQt; any Wayland session; ARM.
* Real USB sticks: plugging in, ejecting, pulling out while copying. In a virtual machine, a stick was pulled out.
* A screen reader with a person who uses one.
* The workflows for GitHub. They were checked with `actionlint`, and the scripts they call were run here, but they have never run there.
* Upgrading from an older version, as there is none. Installing over the same version was tried.
