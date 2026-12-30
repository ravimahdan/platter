# Root cause analysis

Why the 25 findings existed. Most are not separate slips: twenty-three of them go back to five wrong assumptions. The single corrections are in [DEFECT_RESOLUTION_REGISTER.md](DEFECT_RESOLUTION_REGISTER.md).

## 1. "A path is the item"

**Findings:** B01, B02, B05, B06, B07, B08, B09, B11, and in part B03.

The program decided about an item, remembered its path, and acted on the path later. In between lay a dialog, a question, a long copy, or a restart. Whatever had the path by then was deleted, replaced, removed or restored over. B01 is the plainest form: the paths were those of another folder altogether.

**What was changed.** One notion for "this item and no other": `Identity` (drive, number, sort, date of creation), in `src/core/identity.rs`. Everything that lasts longer than a moment keeps it: the dialog before deleting, the answer "Replace", `Undo`, notes about unfinished work, temporary files. It is compared right before the act. Where folders are on the way, `src/core/reach.rs` goes through them one by one and never through a link.

**Why not simply look more often?** Looking at the path again only makes the gap smaller. Comparing the identity tells whether it is still the same item. The act itself then happens inside a folder that is held open, so that this part cannot be exchanged any more.

**What stays.** Linux has no call that compares and deletes in one step. A gap of microseconds remains, and is documented (K40).

## 2. "What was true when it was copied is still true at the end"

**Findings:** B03, B04, B17.

A move to another drive copies everything, waits for the drive, may ask questions, and only then removes the originals. The old code compared size and date of the original, and nothing on the side of the copy. The date can be put back by any program, and a copy can be deleted or edited like any file.

**What was changed.** `src/core/ops/originals.rs` looks at both sides of the whole item again, before the first original goes. `ctime` tells of every change, also of those that hide the date. In doubt, the contents are compared; without doubt, nothing is read twice, so an ordinary move is not slower. If anything is different, nothing at all of this item is removed: a folder that is half here and half there would be worse than two whole ones.

## 3. "If it fails, that does not matter much"

**Findings:** B12, B13, B14, B16, B18, B23.

Behind each of these six, the result of a call was thrown away with `let _ =`: writing to the drive, removing a merged folder, setting permissions, going back after a failed swap, bringing back what was to be replaced. Each looked harmless by itself. Together they meant that the program said "done" when it was not.

**What was changed.** These errors are said, with what it means for the files and, where that makes sense, "Try again". The rest of the `let _ =` in `src/core` were read one by one; those that remain are for cleaning up after an error that is reported anyway, or for things that are not needed.

**A trap on the way.** Linux tells of a write error only once, and only to those who had a file or folder of the drive open before it happened. The old code opened it afterwards for `syncfs`. So even where the result was looked at, an error could have been missed (R05). It is opened before the first byte now.

## 4. "The drive does what ext4 does"

**Findings:** B10, B15, B20, and R01.

For drives without `RENAME_NOREPLACE` there was a second way that looked first and renamed then. That "no data" and "holes are not known here" give the same answer was overlooked. A TAR file without its end was taken for whole, as reading it gives no error. On FAT, two names that differ only in capital letters are one, and Linux calls such a rename done without doing it.

**What was changed.** The way without the flag takes the name in a manner that every drive knows and that fails if it is taken. The work on files was then tried on six real file systems in virtual machines, which is how R01 was found.

## 5. "It is only packaging"

**Findings:** B11, B21, B22, B24.

The scripts had been written for one computer: `install.sh` believed that everything with its names was its own, the `.deb` had a number written into it that was right only for the container, the manifest had the path of the developer.

**What was changed.** The installer knows what it has installed, by checksum. The number of the glibc is read from the program. The manifest names a file beside it. The gate before a release refuses what is missing, and does not ignore the validators any more. The scripts have tests now: before, they had none.

## On their own

* **B19**: renaming was written before the guard for the home folder, and was forgotten when the guard came.
* **B25**: the documents were written from the results of the project's own tests. These did not look for the faults above, so "no way to lose files is known" was true and of little worth.
* **R02 to R04** (the window waits for a drive): the rule "the window's thread never touches files" was kept in new code and not checked in old code. There is a test now with a drive that never answers.

## Why the tests had not found it

| Reason | What was changed |
|---|---|
| All tests worked alone. No other program ever changed anything in the wrong moment | `tests/audit.rs` changes things while questions are open and between two steps |
| Errors of the system could not be brought about | `tests/faults.rs` lets single calls fail, and kills the program in the middle |
| Two tests asserted the fault (B06, B17) | corrected; see [CHANGES_SUMMARY.md](CHANGES_SUMMARY.md) |
| Some tests passed whether or not they had done what they are named after | they fail now unless it has happened: pausing, stopping, a drive that fills up |
| "Empty Trash" was never pressed from another folder | `tests/audit_window.rs` |
| Scripts had no tests | `tests/installer.rs`, `tests/packaging.rs` |
| Only ext4 and tmpfs were tried | `scripts/test-drives.sh` |

## Were the recommendations of the audit followed?

Yes, in substance. In three places it was done differently:

* **B03, B04:** a checksum of every file was not added. `ctime` and the identity answer the question without reading everything twice; only in doubt are the contents compared.
* **B15:** what comes out of a cut-off TAR is not thrown away. It may be all that is left. It is named "(incomplete)" instead.
* **B21:** the missing decisions were not made up. The gate was made stricter.
