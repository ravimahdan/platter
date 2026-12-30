# Regression tests

What was run, on which code, and what came out. Computer: Linux Mint, kernel 7.0, x86_64, 16 threads, 31 GB. Rust 1.96.0; 1.95 for the oldest version.

## Before and after

| | Audited code | Corrected code |
|---|---|---|
| `cargo fmt --all -- --check` | pass | pass |
| `cargo check --workspace --all-targets --locked` | pass | pass |
| `cargo clippy --workspace --all-targets --locked -- -D warnings` | pass | pass |
| `cargo test --workspace --locked` | 280 passed, 0 failed, 6 ignored | **376 passed, 0 failed, 6 ignored** |
| `cargo test --workspace --release --locked` | 280 passed, 0 failed, 6 ignored | **376 passed, 0 failed, 6 ignored** |
| `cargo build --release --locked` | pass | pass |
| `cargo doc --workspace --no-deps --locked`, warnings as errors | pass | pass |
| `cargo +1.95 check --all-targets --locked` | not repeated | pass |
| Coverage of lines, `cargo llvm-cov` | 84.93 % (measured by the audit) | 85.77 % |
| … of the work on files | 92.56 % (measured by the audit) | 92.16 % of 5,067 lines |
| `cargo audit` | no vulnerabilities, 3 libraries without upkeep | the same |
| `cargo deny check` | pass | pass |

The test programs were run four at a time, with the same tests and options as `cargo test`.

**Read these numbers with care:**

* **Ignored** are five load tests, which `scripts/test-stress.sh` runs, and `mount::mounts_and_unmounts`, which needs a real disc image. The load tests were run. The mount test was **not**, in the audit neither: it would use the mounting service of this computer.
* **15 of the 376 do nothing** in a plain `cargo test`: `drives.rs` (9), `hung.rs` (4), the one of `full_disk.rs`, and `monkey::random_use`. They need a sandbox or a virtual machine and return at once without it. Their scripts were run, see below.
* **Coverage of the work on files fell by 0.4 points** and stays below the aim of 95 %. There are about 1,000 more lines, many of them answers to errors that are hard to bring about. It was measured just before the last correction (R11, three lines in `rename_many`).

## Tests in a sandbox or a virtual machine

| Script | What | Result on the corrected code |
|---|---|---|
| `scripts/test-full-disk.sh` | a file system of 4 MB, full | pass, 4 of 4 runs |
| `scripts/test-hung-drive.sh` | a drive that never answers | 4 of 4 tests pass, 3 of 3 runs |
| `scripts/test-drives.sh drives` | FAT32, exFAT, NTFS, Btrfs, XFS, ext4 | pass |
| `scripts/test-drives.sh pull` | a stick that is pulled out | pass, 3 of 3 |
| `scripts/test-drives.sh power` | the power is cut | pass, 12 of 12 |
| `scripts/test-monkey.sh` | random use of 8 windows | 0 panics |
| `scripts/test-stress.sh 100000` | very many files | 5 of 5 tests pass |

## Do the new tests prove anything?

They were run on the audited code as well, in a copy. A test that passes there proves nothing about the correction.

| File | On the audited code | Now |
|---|---|---|
| `audit.rs` (29 tests) | 23 fail | pass |
| `faults.rs` (14) | 9 fail. One of them, `b10_without_the_flag_nothing_is_replaced_either`, depends on the moment: it passed in the first run and overwrote a file in the second | pass |
| `audit_window.rs` (8) | 3 fail: B01 twice, B02 | pass |
| `installer.rs` (10) | 10 fail | pass |
| `packaging.rs` (5) | 5 fail; two of them only because the script is new | pass |
| `hung.rs` (4) | Properties and closing never end | pass |
| `drives.rs` on FAT32 and exFAT | changing capital letters fails | pass |
| `file_ops::renaming_very_many_does_not_take_ever_longer` | fails (5,000 and 20,000 items: more than 80 s) | pass (1 s) |

The others pass on both: they show that something which worked still does, or are about faults that the corrections themselves had brought in.

Two tests were checked by breaking the program on purpose, in a copy: without waiting for the drive, all 12 power cuts fail; with the slow search of R11, the test about 20,000 names fails, in debug and optimized builds.

## Existing tests

None was removed, skipped or made weaker. Four were changed; the reasons are in [CHANGES_SUMMARY.md](CHANGES_SUMMARY.md#tests). `stress.rs` also got a move to another drive and its Undo.

## What regressions were found

The audit had established none. The corrections brought in three, which were found and removed: R09, R10, R11 ([register](DEFECT_RESOLUTION_REGISTER.md#found-while-correcting)). R11 was found on the last day, by the load test and not by the usual tests; that is why there is a usual test for it now.

One test failed once in 143 runs: see [REMAINING_ISSUES.md](REMAINING_ISSUES.md#one-test-that-failed-once).

## Something that went wrong during the tests

The unit tests in `src/` did not have a state folder of their own, neither in the audited code nor at first in the corrected one (R06). Five runs therefore wrote **20 notes of 7 bytes into the real state folder of the user**, `~/.local/state/platter/unfinished`. Each said only `copies` and named no file, so the program would have dropped them at its next start.

They were compared with the process numbers of the runs, and these 20 and nothing else were removed. Unit tests now have temporary folders of their own. All later runs, debug and release, had a decoy as the home folder; it was empty afterwards. No other file of the user was touched as far as is known.

## Not run

| Tool | Why |
|---|---|
| `cargo nextest`, `cargo machete`, `shellcheck`, `actionlint` | not on this computer. For the scripts, `sh -n` and their tests were used |
| The workflows on GitHub | nothing may be published |
| Testing by hand | see [REMAINING_ISSUES.md](REMAINING_ISSUES.md) |
