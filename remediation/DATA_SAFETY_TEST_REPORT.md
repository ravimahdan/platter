# Data safety tests

What was done to the files of the corrected program, and what became of them. All of it on generated files in temporary folders, with a home folder, Trash and settings of their own. No personal file, real Trash, system folder or drive was used, and nothing ran as root on this computer.

**Result: no file was lost in any of these tests.** That is a statement about these tests, not a proof that it cannot happen. What is known to remain is in [REMAINING_ISSUES.md](REMAINING_ISSUES.md).

## How "not lost" is checked

The state of the disk is what counts, not what the program says. The tests compare contents byte by byte, names, permissions, dates, and what is in the Trash. Files for drives are made from their number, so every one can be told to be whole without a list. Hidden leftovers are looked for each time.

## The findings of the audit

| Scenario | On the audited code | Now |
|---|---|---|
| Empty Trash from an open folder with hidden files and folders | the folder is gone, the Trash is full | the folder is whole, the Trash is empty |
| Something new comes into the Trash while the question is open | deleted too | stays |
| Another file takes the name while "Delete for good?" is open | the other one is deleted | it stays, and that is said |
| The copy is deleted or edited before the original goes | the original goes too | all of the original stays |
| The original is edited, same size, old date | the edit is lost | the original stays |
| Somebody else has a file with our temporary name: copy, pack, save | it is deleted | it stays |
| Killed while copying, with a similar file beside it | both are deleted | only ours |
| … and ours was exchanged for a file, a folder, a link | deleted | stays |
| Restoring, and the folder has become a link to another drive | written there | refused; stays in the Trash |
| "Replace", and something else is there by then | goes to the Trash | asked again |
| Undo, and something else has the name | goes to the Trash | stays, and that is said |
| Renaming without `RENAME_NOREPLACE`, a file appears meanwhile (32 combinations) | overwritten | both stay |
| Two names swapped, killed at every single step | a file stays hidden | the next start finishes it or takes all of it back |
| Undo after a move that could remove only half of the originals | the only copies go to the Trash | nothing to undo; the copies stay |

## Errors of the system

Made with `strace`, which lets a chosen call fail or kills the program in it. The files are real.

| Error | Result |
|---|---|
| `syncfs` fails after copying, moving, unpacking | said; no original is removed |
| `rmdir` fails after merging | said, with "Try again" |
| `fchmod`, `utimensat`, `fsetxattr` fail | said; when moving, the original stays |
| Renaming fails at the second step of a swap | everything is put back |
| … and putting back fails as well | each file is named with the name it has now |
| "Replace" fails after the old item has gone to the Trash | it comes back |
| Saving the settings fails at each step | the old settings are whole |
| Removing an original fails | copy and the rest of the original stay |

## Other file systems

`scripts/test-drives.sh drives`: FAT32, exFAT, NTFS (`ntfs3`), Btrfs, XFS, ext4, each on an image of 500 MB in a virtual machine of its own, while the kernel is made to forget all it knows about files every 20 ms. That matters on FAT and exFAT, which have no lasting numbers for files.

| Test | FAT32 | exFAT | NTFS | Btrfs | XFS | ext4 |
|---|---|---|---|---|---|---|
| Copying and moving there and back | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |
| Replacing, merging, Trash, restoring, Undo | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |
| Deleting what was shown, and only that | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |
| Renaming one and many, swaps, only capital letters | ✔ (failed before) | ✔ (failed before) | ✔ | ✔ | ✔ | ✔ |
| Links, rights, names that a drive cannot hold: said | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |
| Archives packed and unpacked there | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |
| A drive that is too small | ✔ | ✔ | ✔ | ✔ | ✔ | ✔ |

## A stick that is pulled out

`scripts/test-drives.sh pull`: a USB stick of a virtual machine disappears after 20 MB or more of a move of 120 MB.

| | FAT32 | exFAT | ext4 |
|---|---|---|---|
| An error is said | ✔ | ✔ | ✔ |
| All originals are whole | ✔ | ✔ | ✔ |

## Power cuts

`scripts/test-drives.sh power`: 400 files are moved one by one from an ext4 drive to another one. The virtual machine is killed right after file 3, or after file 120. Then a new one looks at both drives. In between, the drive with the originals is made to write all the time: so it is certain that an original is gone, and only the program can have made certain that the copy is there. That is the worst case.

| Target | After file 3: moved / twice / not yet | After file 120: moved / twice / not yet | Lost |
|---|---|---|---|
| FAT32 | 0 / 11 / 389 | 115 / 11 / 274 | **0** |
| exFAT | 0 / 9 / 391 | 114 / 16 / 270 | **0** |
| NTFS | 1 / 4 / 395 | 119 / 3 / 278 | **0** |
| Btrfs | 3 / 1 / 396 | 120 / 2 / 278 | **0** |
| XFS | 2 / 3 / 395 | 120 / 1 / 279 | **0** |
| ext4 | 3 / 2 / 395 | 121 / 0 / 278 | **0** |

The table is one run of all twelve. A second one, on the final code, had slightly different numbers in the middle and lost nothing either.

**Can this test fail at all?** Yes. In a copy of the program, waiting for the drive was taken out. Then all twelve runs failed, and in several a file was on neither side.

**What it does not show.** The virtual drive keeps what it has been given. A real one can lie about that, or be damaged by the cut itself. In an earlier form of the test, two of twelve runs left a damaged copy of the file that was just on its way, beside its whole original (K42).

## A full drive

`scripts/test-full-disk.sh`: a file system of 4 MB. Too large from the start, full in the middle of a move, packing, unpacking, saving. In the middle, the program is stopped for a moment, everything that is free is taken by somebody else, and it goes on. All ten originals were whole, compared byte by byte; nothing half done was left. Three runs, all good.

## Repeat it

```sh
cargo test --locked --test audit --test faults --test audit_window --test safety --test file_ops --test edges
scripts/test-full-disk.sh
KERNEL=/path/to/a/readable/vmlinuz scripts/test-drives.sh        # needs QEMU with KVM
```
