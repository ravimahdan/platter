# Summary of the remediation

Platter 0.1.0, 30 December 2026. The independent final verification had refused the release. This is what became of its findings.

**The program is ready to be checked again. It is not ready to be released**, and this page does not approve it: all corrections were tested only by the one who made them, and one finding waits for the owner.

## Findings

| Severity | Total | Fixed and verified | Partially verified | Unresolved |
|---|---|---|---|---|
| S0, files can be lost | 11 | 11 | 0 | 0 |
| S1, wrong or missing messages about files | 5 | 5 | 0 | 0 |
| S2 | 6 | 5 | 0 | **1** (B21) |
| S3 | 2 | 2 | 0 | 0 |
| S4 | 1 | 0 | 1 (B25) | 0 |
| **All** | **25** | **23** | **1** | **1** |

* All 25 were confirmed in the source. None was invalid, a duplicate or blocked. The audit had named no regression.
* **B21** needs decisions that only the owner can take: licence, address of the repository, application ID, contact, and the date in the changelog. **It blocks the release.** The scripts refuse a release until then.
* **B25** was about documents that promised too much. They have been corrected. Whether they are right now is for somebody else to say.
* The 22 older corrections that the audit had looked at again are in the [register](DEFECT_RESOLUTION_REGISTER.md) too.
* **11 more faults** were found on the way: eight in the audited program (R01–R08) and three that the corrections had brought in (R09–R11). All eleven are corrected.

## What was wrong at the root

Three things explain most of the findings ([ROOT_CAUSE_ANALYSIS.md](ROOT_CAUSE_ANALYSIS.md)):

1. **A path was taken for the item.** Between a question and its answer, or between copying and removing, a path can come to stand for something else. Now every item is known by what it is, and looked at again right before anything happens to it.
2. **Errors at the end were dropped**: after unpacking, merging, writing rights, putting back. Now they are said, and the original stays.
3. **"Not there a moment ago" was taken for "free".** Now names are taken in a way that fails if somebody was quicker.

## Tests

| | Audited | Now |
|---|---|---|
| Automatic tests, debug and release | 280 passed, 6 ignored | 376 passed, 0 failed, 6 ignored |
| Coverage of lines | 84.93 % | 85.77 % |
| … of the work on files | 92.56 % | 92.16 % (aim: 95 %) |

For every finding from S0 to S3, at least one new test was also run on the audited program and failed there, so the tests do find the faults. On top of these: six file systems, a stick that is pulled out, 12 power cuts, a full drive, a drive that hangs, 85,502 random actions, 100,000 files, and the packages in containers of eight systems. No file was lost in any of them.

15 of the 376 tests do nothing without a sandbox or a virtual machine; they were run there. Details: [REGRESSION_TEST_REPORT.md](REGRESSION_TEST_REPORT.md).

## What it costs

* Renaming and Undo take 3 to 9 millionths of a second longer for each item. Nothing else got slower that could be measured.
* No feature, shortcut, setting or library was removed or exchanged. A few messages and names are different where the old behaviour was the fault: [CHANGES_SUMMARY.md](CHANGES_SUMMARY.md#what-a-user-will-notice).

## What remains

[REMAINING_ISSUES.md](REMAINING_ISSUES.md) has all of it. The most important:

* Between the last look at an item and its removal, a few microseconds remain in which another program could exchange it (K40). Linux has no call that does both at once.
* Nobody has tried the program by hand on a real desktop, on Wayland, with a real USB stick or with a screen reader.
* The packages in `dist/` are the old ones, **with all the faults**. They must not be passed on.
* While testing, 20 small notes were written into the real state folder of the user by mistake, and removed again: [what happened](REGRESSION_TEST_REPORT.md#something-that-went-wrong-during-the-tests).

## The documents

| | |
|---|---|
| [DEFECT_RESOLUTION_REGISTER.md](DEFECT_RESOLUTION_REGISTER.md) | every finding, its cause, correction, tests, risk |
| [ROOT_CAUSE_ANALYSIS.md](ROOT_CAUSE_ANALYSIS.md) | why it happened |
| [CHANGES_SUMMARY.md](CHANGES_SUMMARY.md) | what is different, file by file |
| [REGRESSION_TEST_REPORT.md](REGRESSION_TEST_REPORT.md), [DATA_SAFETY_TEST_REPORT.md](DATA_SAFETY_TEST_REPORT.md), [STABILITY_TEST_REPORT.md](STABILITY_TEST_REPORT.md), [COMPATIBILITY_TEST_REPORT.md](COMPATIBILITY_TEST_REPORT.md) | the tests |
| [FEATURE_REGRESSION_MATRIX.md](FEATURE_REGRESSION_MATRIX.md) | does everything still work |
| [REMAINING_ISSUES.md](REMAINING_ISSUES.md) | what is open |
| [READY_FOR_REVERIFICATION.md](READY_FOR_REVERIFICATION.md) | for the auditor: where to begin |
