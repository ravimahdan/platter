# Speed

Measured on 30 December 2026 on one computer (16 threads, 31 GB, NVMe drive, Linux Mint, kernel 7.0). Other computers give other numbers; what matters is that they do not get worse. Every value is the middle of five runs, with the lowest and highest behind it.

## Start, memory, rest

The window was opened on a virtual screen **without a graphics card** (Mesa llvmpipe), as only that can be repeated anywhere. With a graphics card the first picture came after 64 to 106 ms.

"Before" is the program as it was when this work began. "Now" is the one before the independent check; what its corrections cost is [below](#after-the-corrections).

| | | First picture | Memory (RSS) | Processor at rest |
|---|---|---|---|---|
| Overview | before | 113 ms (110–115) | 134 MB | 0 % |
| | now | 118 ms (113–191) | 138 MB | 0 % |
| 1,000 files | before | 113 ms (109–115) | 137 MB | 0 % |
| | now | 120 ms (111–124) | 141 MB | 0 % |
| 10,000 files | before | 112 ms (111–114) | 138 MB | 0 % |
| | now | 119 ms (115–125) | 142 MB | 0 % |
| 100,000 files | before | 116 ms (115–116) | 151 MB | 0 % |
| | now | 121 ms (119–123) | 155 MB | 0 % |

So safety, archives and the log cost **about 6 ms at the start and 4 MB of memory**. The program has grown from 18.2 to 26.1 MB, mostly from the archive formats.

Most of the memory is the window: fonts, and what the graphics driver takes. In the test without a window, 100,000 files stay below 69 MB.

On **one core** of the same computer, also without a graphics card (31 December 2026, one run each, while other work went on): the window came after 185 ms with 100 files and 187 ms with 100,000. At most 138 and 153 MB of memory were used.

## Large folders

`scripts/test-stress.sh 100000`, small files in memory (`tmpfs`), at most 2 GB allowed:

| | 10,000 files | 100,000 files |
|---|---|---|
| Read the folder | 2 ms | 29 ms |
| Sort it by any column | | 9–11 ms |
| Search all names | | 46 ms |
| Measure the space | | 28 ms |
| Seen in the window | | after 55 ms |
| Slowest single picture of the window | 3 ms | 20 ms |
| Copy all | 0.22 s | 4.4 s |
| Copy again, every name is taken, skip | | 0.18 s |
| Move on the same drive | | 0 ms |
| To the Trash, each by itself | 0.52 s | 5.6 s |
| Take that back | 0.13 s | 1.4 s |
| Delete for good | 0.05 s | 0.66 s |
| Rename all | 0.07 s | |

| 10,000 files | Make | Unpack |
|---|---|---|
| ZIP | 85 ms | 129 ms |
| TAR.ZST | 42 ms | 80 ms |
| 7z | 98 ms | 81 ms |

Copying from one real drive to another is limited by the drives. Copies on the same Btrfs or XFS share their data and take no time.

## After the corrections

The independent check led to many more looks at files before anything happens to them. Both programs were measured in turns on the same computer; these numbers must not be compared with the ones above, as other things were going on.

| | Before the corrections | After |
|---|---|---|
| First picture, overview, middle of 15 | 130 ms (123–153) | 135 ms (125–163) |
| First picture, 10,000 files | 134 ms (121–147) | 136 ms (124–154) |
| Memory, 10,000 files | 130 MB | 131 MB |
| Copy 100,000 files | 2.14 s | 2.25 s |
| 100,000 to the Trash, one by one | 6.31 s | 5.75 s |
| Take that back | 1.47 s | 2.33 s |
| Rename 20,000 at once | 0.14 s | 0.21 s |
| Take back 2,000 that were moved to another drive one by one | 12.1 s | 11.5 s |

So Undo and renaming cost 3 to 9 millionths of a second more for each item. All else is within what changes from run to run. The last line was slow in both, as each item waited for the drive. Since then they wait together, and it takes 0.5 s ([K46](KNOWN_ISSUES.md) says when it does not).

## After the second corrections

"Before" is the program after the first corrections, "after" the present one. Both ran in turns on the same computer, the first table twice on its NVMe drive (`tests/stress.rs`).

| Many small files | Before | After |
|---|---|---|
| Read, sort, search or measure 100,000 | the same | the same |
| Copy 100,000 | 2.5–4.2 s | 4.9 s |
| 100,000 to the Trash, one by one | 5.3 s | 6.1 s |
| Take that back | 2.7 s | 5.7 s |
| Delete 100,000 for good | 0.69 s | 0.71 s |
| Rename 20,000 at once, and take it back | 0.52 s | 0.53 s |
| Move 2,000 to another drive, one by one | 0.14 s | 0.21 s |
| Take that back ([K46](KNOWN_ISSUES.md)) | 12 and 27 s | 12 and 26 s; since 31 December 0.5 to 0.6 s |
| Compress 20,000 to ZIP, TAR.ZST, 7z | 0.15, 0.09, 0.21 s | 0.34, 0.09, 0.21 s |
| Unpack them | 0.26, 0.16, 0.16 s | 0.42, 0.32, 0.31 s |

| In memory, middle of five | Before | After |
|---|---|---|
| Move a file of 256 MB to another drive | 59 ms | 88 ms |
| Move a folder of 5,000 files to another drive | 119 ms | 350 ms |
| Copy a folder of 20,000 files | 725 ms | 711 ms |
| Delete a folder of 20,000 files | 109 ms | 107 ms |
| Delete 5,000 files one by one | 33 ms | 74 ms |

So safety costs time. Moving to another drive reads everything again on both sides and compares it, so it takes longer the larger the files are. Copying, unpacking and Undo write down and check each item, which costs 10 to 30 millionths of a second for each; with very many small files, unpacking and taking things back from the Trash take about twice as long. Moving within one drive is still a rename and takes no time.

## Does it grow?

300 rounds of copying, undoing, packing, unpacking and deleting, and 400 rounds of tabs, folders and searches in the window: 23 MB before and after, 7 open files before and after.

## What was made faster, and what was not

* Entries of the right-click menu that take long to decide no longer hold it up.
* Folders are read by several threads, and thumbnails only for what can be seen. Both were there before.
* Scrolling through icons takes about 10 % of one processor, 16 % with previews of 1,500 photos. egui paints the whole window each time; that is its nature.

## How to measure again

```sh
PLATTER_TIMING=1 platter ~/some/folder      # prints the time to the first picture
scripts/test-stress.sh 100000               # everything in "Large folders"
```
