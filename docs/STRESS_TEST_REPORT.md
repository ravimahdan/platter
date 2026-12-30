# Under load

`tests/stress.rs` and `tests/full_disk.rs`, 30 December 2026, version 0.1.0 after the second corrections (N01 to N15). How fast it was is in [PERFORMANCE.md](PERFORMANCE.md); here it is about whether it holds.

| What | Limit | Result |
|---|---|---|
| 100,000 files: read, sort, search, measure, copy, copy again, move, Trash, undo, delete | 2 GB of memory | all right; 104 MB at most, 80 MB with the window |
| 100,000 files in the window, while some come and go | no step longer than 1 s | slowest 18 ms |
| 20,000 files renamed at once, packed as ZIP, TAR.ZST and 7z, and unpacked | 2 GB of memory | all right |
| 300 rounds of copy, undo, pack, unpack, delete | must not grow | 8 MB at the end |
| 400 rounds of tabs, folders, searches in the window | must not grow | memory 21 → 24 MB, open files 8 → 8 |
| 2,000 files moved to another drive one by one, and back with Undo | | all right, but Undo takes 12 s ([K46](KNOWN_ISSUES.md)) |
| An archive with 60 GB of zeros | must ask | asked within half a second; "No" left nothing |
| A file system of 4 MB, full from the start or in the middle: copy, move, pack, unpack, Trash, settings, rename, delete | nothing lost | all right |
| A tree with a path of 4,000 characters | no crash | all right |
| 8 windows with random use at the same time | 3 GB of memory | see [CRASH_TEST_REPORT.md](CRASH_TEST_REPORT.md) |

## Not tested

* More than 100,000 files in one folder.
* Real slow drives, such as old USB sticks and hard disks. Files were in memory or on an NVMe drive.
* Days without a break. The longest test takes about a minute, as many short rounds.
* A file larger than the memory of the computer. Files are copied piece by piece, so this should make no difference, but it has not been tried.

## Repeat it

```sh
scripts/test-stress.sh 100000
scripts/test-full-disk.sh
```

Both keep to temporary folders and have limits, so they cannot fill the drive or the memory of the computer.
