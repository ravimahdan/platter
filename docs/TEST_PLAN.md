# Test plan

How Platter is tested, and what to run when. The cases are in [TEST_CASES.md](TEST_CASES.md) and [NEGATIVE_TEST_CASES.md](NEGATIVE_TEST_CASES.md), the results in [TEST_REPORT.md](TEST_REPORT.md).

## What matters most

1. **No file is lost or damaged**, whatever goes wrong.
2. **It does not crash or hang**, whatever it is given.
3. **A failure is said** in words that help.
4. Everything else.

A new kind of work on files is not finished without tests for: a name that is taken, no permission, a full drive, stopping in the middle, and undo.

## Kinds of tests

| Kind | Where | What | Run with |
|---|---|---|---|
| Unit | in the files of `src/` | one function | `make test` |
| Files | `tests/file_ops.rs`, `safety.rs`, `edges.rs`, `archives.rs` | real files in a temporary folder | `make test` |
| Findings of the first independent check, B01 to B25 | `tests/audit.rs`, `audit_window.rs`, `installer.rs`, `packaging.rs` | one test or more for each | `make test` |
| Findings of the second one, N01 to N15 | `tests/reverify.rs`; those with names that begin with `n` in `faults.rs`, `audit.rs`, `installer.rs` | one test or more for each | `make test` |
| Errors of the system | `tests/faults.rs` | calls that fail or are cut short, made with `strace` | `make test`; skipped without `strace` |
| Random input | `tests/properties.rs` | 128 random names, trees and texts for each rule | `make test` |
| Damaged files | `tests/damaged_files.rs` | pictures, texts and documents changed at random | `make test` |
| Window | `tests/ui.rs`, `views.rs`, `window_programs.rs` | clicks and types in the real window code, without a screen, with made-up drives | `make test` |
| Other programs | `tests/programs.rs` | stand-ins that note how they were called, or fail, or hang | `make test` |
| Documents | `tests/docs.rs` | links between the documents, and names of tests in them | `make test` |
| Full drive | `tests/full_disk.rs` | a file system of 4 MB in memory | `scripts/test-full-disk.sh` |
| A drive that does not answer | `tests/hung.rs` | a FUSE file system that nobody serves | `scripts/test-hung-drive.sh` |
| Other file systems, unplugging, power cuts | `tests/drives.rs` | FAT, exFAT, NTFS, Btrfs, XFS and ext4 in virtual machines | `scripts/test-drives.sh` |
| Servers | `tests/servers.rs` | OpenSSH and Samba in a container, through GVfs | `scripts/test-servers.sh` |
| Wayland | `scripts/wayland-inside.sh` | a mouse, keys and another program on GNOME, KDE and Sway, in containers | `scripts/test-wayland.sh` |
| Load | `tests/stress.rs` | up to 100,000 files, with at most 2 GB of memory | `scripts/test-stress.sh 100000` |
| Random use | `tests/monkey.rs` | clicks and keys at random, in a sandbox | `scripts/test-monkey.sh 60` |
| Real drive | `tests/mount.rs` | mounts a disc image, and unlocks an encrypted one; needs `udisks2` and the images | see the file |
| Packages | `scripts/test-package.sh` | install, use, install again, remove, in a container | see the script |
| By hand | [MANUAL_TESTING.md](MANUAL_TESTING.md) | what only a person on a real desktop can judge | before a release |

## When to run what

| When | What |
|---|---|
| Before each commit | `make check` |
| Changed `core/ops`, `core/archive`, `core/trash`, `core/identity`, `core/aside` or `core/unfinished` | also `make test-more` and `make test-drives` |
| Changed `core/servers.rs` | also `make test-servers` |
| Changed `ui/wayland.rs`, `ui/dragout.rs`, `ui/clipboard.rs` or `core/single.rs` | also `make test-wayland` |
| Changed `packaging/` or `scripts/` | also `scripts/test-package.sh` with one `.deb` and one `.rpm` |
| Before a release | all of it, `make coverage`, and the list for testing by hand |

CI does the first and third for every pull request.

## Safety of the tests themselves

* They work in temporary folders, with settings and a Trash of their own. `setup()` in `tests/common` stops the test if they were the real ones.
* The tests of the window see made-up drives, and no installed programs.
* Some tests move files to a second drive, which is `/dev/shm`. There they use folders of their own, and take only their own items out of the Trash of that drive. 512 MB of room there are enough. With less, some of them fail and say so, but none waits for ever.
* `scripts/test-drives.sh` starts up to six virtual machines with 2 GB of memory each at the same time. Do not run it beside something else that needs much memory.
* The random test can press "Empty Trash" and everything else. It refuses to run where it could reach anything real, and has a limit for memory and files. **Never start it any other way than with its script.**

## Coverage

`make coverage` shows it line by line. The aim is 85 % for everything and 95 % for `core/ops`, `core/archive`, `core/trash` and `core/jobs`. [TEST_REPORT.md](TEST_REPORT.md) has the present values. What is missing in the second group is nearly all of one sort: errors of the system that are hard to bring about, such as a drive that fails between two calls.
