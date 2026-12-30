# What was changed

Compared with the audited source (`platter-0.1.0.tar.gz`, SHA-256 `105adcff…f1dff`). Name, version, licence state, application ID, menu entries, shortcuts, settings and the format of the settings file are the same. `Cargo.toml` and `Cargo.lock` are byte for byte the same: no library was added, removed or upgraded.

## Program

| File | Why | What |
|---|---|---|
| `src/core/identity.rs` (new) | B02, B03, B05–B09 | which item a name stands for; renaming only that one |
| `src/core/reach.rs` (new) | B07, B09 | going to a folder without following a link |
| `src/core/ops/originals.rs` (new; was a part of `copy.rs`) | B03, B04 | the last look at originals and copies, and removing the originals |
| `src/core/ops/transfer.rs` | B03, B08, B12, B13, B17, B18, B23 | `Decider::decide`, `item`, `by_copy`, `place`, `merge`, `finish`, `leave`, `clear_away` |
| `src/core/ops/copy.rs` | B04, B05, B14, B17, B20 | `copy_file`, `fill`, `unchanged`, `dress`, `copy_folder`, `copy_data` |
| `src/core/ops/names.rs` | B10, B16, B17, B19, R01, R09, R11 | `rename_or_copy`, `without_flag`, `publish`, `incomplete`, `only_case`, `in_order`, `change_names`, `rename`, `rename_many`, `create` |
| `src/core/ops/mod.rs` | B01, B02, B08, B09, B18, B23 | `Op::DeleteThese`, `Op::EmptyTrash`, `Undo`, `Emptied`, `delete`, `empty_trash`, `restore`, `undo`, `go_back`, `set_mode` |
| `src/core/ops/erase.rs` | B02 | only the item that was meant, inside a folder that is open |
| `src/core/ops/guard.rs` | B19 | `Guard`, so that asking for 10,000 items stays quick |
| `src/core/unfinished.rs` | B05, B06, B16, R10 | notes with single items, locked; the journal for names |
| `src/core/trash.rs` | B01, B07, B08, B18 | `everything`, `trash_this`, `way_back`, `put_back`, `restore_this`, `never_mind` |
| `src/core/files.rs`, `src/core/thumbs.rs` | B05 | temporary files |
| `src/core/archive/unpack.rs`, `pack.rs` | B05, B12, B15, F17 | the end of a TAR, `syncfs`, private folder, helpers |
| `src/core/archive/list.rs`, `src/core/proc.rs`, `src/core/apps.rs`, `src/core/media.rs` | F17, F33, R04 | time limits, stopping with all that was started, not waiting in the window |
| `src/core/places.rs` | R06 | unit tests get folders of their own |
| `src/ui/run.rs`, `changes.rs`, `dialogs.rs`, `loading.rs`, `messages.rs`, `mod.rs` | B01, B02, B16, F16 | what is asked about, message after a rename that was cut short, closing |
| `src/ui/props.rs`, `files.rs`, `preview.rs` | R02, R03 | looking in a thread |
| `src/ui/jobs.rs` | F17 | the message of the desktop |

One new `unsafe` block, in `proc::helper`: it asks Linux to end a helper program when Platter is gone. It only changes the new process, between `fork` and `exec`, and the reason is written beside it.

## Scripts, packaging, workflows

| File | Why | What |
|---|---|---|
| `scripts/install.sh` | B11 | rewritten: a list with checksums, everything checked before, each file exchanged at once |
| `scripts/lib.sh`, `package-deb.sh`, `stage.sh`, `build-portable.sh` | B22 | the glibc that the program really needs |
| `scripts/check-version.sh`, `check-metadata.sh` (new) | B21 | a stricter gate |
| `scripts/make-flatpak-manifest.sh`, `packaging/flatpak/` | B24 | no path of this computer; the archive at a public address is compared |
| `.github/workflows/package.yml`, `ci.yml` | B21 | errors of the validators count; `strace` and the validators are installed; the test with a drive that hangs |
| `scripts/test-hung-drive.sh`, `test-drives.sh` (both new), `Makefile` | tests | `make test-more`, `make test-drives` |
| `scripts/test-full-disk.sh`, `test-monkey.sh`, `test-stress.sh` | tests | find the test program also if `CARGO_TARGET_DIR` is set |

## What a user will notice

None of the usual ways of working has changed. These are different, each because the old behaviour was the fault:

| Before | Now | Why |
|---|---|---|
| The copy of a file that was changing got the usual name, with a warning | it is called "… (incomplete)" and replaces nothing | B17 |
| A TAR without its end was unpacked without a word | it is unpacked into "… (incomplete)", with a message | B15 |
| If one file could not be moved to another drive for certain, the others were removed at the old place | all of that item stays at the old place as well; "Try again" goes on | B03, B04, B14 |
| "Empty the Trash?" said how many | it shows the names too; if there is nothing, it says so | B01 |
| Undo, "Replace" and deleting did what they could with the path | they leave alone what is another item now, and say so | B02, B08, B09 |
| The Trash stored the path as it was typed | it stores the real one, without links | B07 |
| `install.sh` replaced everything | it stops if something in its way is not from Platter, and keeps what you have changed as `NAME.platter-saved` | B11 |
| Without an address, `make-flatpak-manifest.sh` wrote to `dist/flatpak` | it writes to `dist/flatpak-local` | B24 |
| On FAT and exFAT, "a.txt" to "A.txt" did nothing | it works | R01 |

Settings, bookmarks and Trash of the audited version work without any change. Its notes about unfinished copies are dropped: they do not say which items were meant, so parts left by a crash of the *old* version stay, with names like `.platter-123-4.part`.

## Tests

New: `tests/audit.rs`, `faults.rs`, `audit_window.rs`, `installer.rs`, `packaging.rs`, `hung.rs`, `drives.rs`; five more in `programs.rs`; one in `file_ops.rs` (R11); eleven more in `src/`. `stress.rs` also moves files to another drive and back.

Four existing tests were changed. None was removed or skipped, and none asks for less:

| Test | Change | Reason |
|---|---|---|
| `file_ops::copies_cut_short_are_removed_on_the_next_start` | writes a note in the new form; checks also that a similar file stays | it had asserted B06 |
| `edges::a_file_that_grows_while_it_is_copied` | expects "(incomplete)" and "Try again" instead of the final name | it had asserted B17 |
| `ui::work_can_be_paused_and_stopped` | fails if pausing, going on and stopping were not all really used, and checks that nothing is written while it is paused | the audit had named it as too weak |
| `full_disk::a_tiny_drive` | the drive is certain to be full in the middle of the move; contents are compared, not only sizes | the same |

## Documents

Corrected: `README.md`, `INSTALL.md`, `CHANGELOG.md`, `TASKS.md`, and in `docs/` the pages on architecture, development, release readiness, releasing, known issues, the audit of the project, data safety, crashes, load, speed, compatibility, features, test plan and test report.

## Not touched

* The reports of the independent verification.
* `dist/`: the packages there are the audited ones, **with the faults**. They must not be passed on. New ones are described in [COMPATIBILITY_TEST_REPORT.md](COMPATIBILITY_TEST_REPORT.md).
* Everything that belongs to the decisions of the owner.
