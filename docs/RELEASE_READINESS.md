# Is it ready to be released?

**NO, NOT YET.** State: version 0.1.0, 30 December 2026.

This page has been wrong twice. It said "ready for beta testing", and then an independent check found 25 faults (B01 to B25), 11 of which could destroy files. It said that all but one had been corrected, and then a second check found 15 more (N01 to N15) in the corrected program, 7 of which could destroy files. 13 of these have been corrected, each with a test that fails on the old program. Three things are missing:

1. **An independent check of these corrections.** So far only the one who made them has tested them.
2. **A decision about N05.** A file can still be lost if another program, or a power cut, does the wrong thing at the wrong moment: [what can still cost a file](KNOWN_ISSUES.md#what-can-still-cost-a-file).
3. **The decisions of the owner** below (B21, N11).

After these, a beta makes sense, and not more: nearly everything was tested by machines, on one computer, on virtual screens. Nobody has yet gone through it by hand on a real desktop, pulled out a real USB stick, or used it on Wayland, GNOME, KDE or ARM.

## What was done

| | |
|---|---|
| Found and corrected | 43 findings of the first audit: [PROJECT_AUDIT.md](PROJECT_AUDIT.md); 24 of 25 of the first independent check, and 8 more on the way: [register](../remediation/DEFECT_RESOLUTION_REGISTER.md); 13 of 15 of the second one: the [changelog](../CHANGELOG.md) says what they were |
| Added | archives, a list of jobs with pausing and stopping, a question for every name that is taken, merging, protection of system folders, a log, names for screen readers: [FEATURE_GAP_ANALYSIS.md](FEATURE_GAP_ANALYSIS.md) |
| Tested | [TEST_REPORT.md](TEST_REPORT.md), and in detail [data safety](DATA_SAFETY_REPORT.md), [crashes](CRASH_TEST_REPORT.md), [load](STRESS_TEST_REPORT.md) |
| Speed | [PERFORMANCE.md](PERFORMANCE.md); moving to another drive, unpacking and Undo take up to three times as long as before with many small files: [table](PERFORMANCE.md#after-the-second-corrections) |
| Where it runs | [COMPATIBILITY_MATRIX.md](COMPATIBILITY_MATRIX.md) |

## The list for a release

| | | |
|---|---|---|
| No known way to lose files | ✘ | what is known needs another program at the same moment, or a power cut: [K40, K42, K44, K47](KNOWN_ISSUES.md#what-can-still-cost-a-file) |
| No known crash | ✔ | 61,743 random actions on the present code; that is no proof |
| All P0 features there and tested | ✔ | [FEATURE_TEST_MATRIX.md](FEATURE_TEST_MATRIX.md) |
| Full drive, missing rights, damaged and hostile files, hanging programs | ✔ | |
| Stopping leaves nothing half done | ✔ | |
| The corrections have been checked by somebody else | ✘ | |
| Starts again cleanly after it was killed | ✔ | |
| No warnings of the compiler, `clippy`, `rustfmt`, `cargo doc` | ✔ | |
| Coverage: 85 % of everything | ✔ | 86.00 % |
| Coverage: 95 % of the work on files | ✘ | 91.39 %; the rest are errors that are hard to bring about |
| No known holes in libraries, licences fit | ✔ | libraries unchanged; the licences were checked before the second corrections |
| Packages can be installed, used, installed again, removed | ✔ | the newest ones on eight distributions: [matrix](COMPATIBILITY_MATRIX.md) |
| Upgrade from an older version | – | there is none |
| By hand on a real desktop | ✘ | [MANUAL_TESTING.md](MANUAL_TESTING.md) |
| GNOME, KDE, Wayland, ARM | ✘ | |
| Workflows have run on GitHub | ✘ | checked here only |
| Licence, address, ID, contact | ✘ | the owner decides |

## Packages

**There are three sets with the number 0.1.0. None of them may be published or passed on.** The version was not changed, so only the folder and the checksums tell them apart:

| Folder | Program | State |
|---|---|---|
| `dist/` in the project | before all corrections | **obsolete.** Has all faults. One click on "Empty Trash" can delete the open folder (B01) |
| `Platter-corrected-packages`, beside the project | after the first corrections | **obsolete.** N01 to N10 are in it, so it can lose files too |
| `Platter-remediation-2/packages`, beside the project | the present code | **only for the independent check.** Example ID, no licence |

The ones to publish are made after the decisions below, with the commands in [RELEASING.md](RELEASING.md), into an empty `dist/`.

There is no Snap: it would need rights that the store has to approve first.

## Decisions needed

1. **Licence.** All libraries fit to each of these:

   | | Others may | They must |
   |---|---|---|
   | **MIT** | do anything, also sell closed versions | name you |
   | **Apache-2.0** | the same | name you and their changes; includes a permission for patents |
   | **GPL-3.0-or-later** | do anything | publish the source of what they pass on, under the same licence |

   **Recommended: GPL-3.0-or-later**, as most file managers for Linux have it, and nobody can make a closed one from your work. Take MIT or Apache-2.0 if you want as many as possible to use the code, also in closed programs. This is advice about usual practice, not by a lawyer.
2. **Address of the repository**, for example `github.com/NAME/platter`.
3. **Application ID**: from the same name, `io.github.NAME.Platter`. It can never change afterwards.
4. **Contact**: a name and address for the packages, which everybody will see. For security, GitHub's private reports are enough.

## Then

1. Put these four in, as [RELEASING.md](RELEASING.md) says. `scripts/check-version.sh v0.1.0` tells what is missing.
2. Go through [MANUAL_TESTING.md](MANUAL_TESTING.md).
3. Make the repository, push, and wait for the workflow "CI".
4. Date the part in [CHANGELOG.md](../CHANGELOG.md), tag `v0.1.0`, push the tag. The workflow makes a **draft**.
5. Try a package from the draft, mark it as a pre-release, publish.
