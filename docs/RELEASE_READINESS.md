# Is it ready to be released?

**NO, NOT YET.** State: 2 January 2027. 0.1.0-rc.4 is a test version for those who check it and try it out. It is not the release that this page is about.

This page has been wrong twice. It said "ready for beta testing", and then an independent check found 25 faults (B01 to B25), 11 of which could destroy files. It said that all but one had been corrected, and then a second check found 15 more (N01 to N15) in the corrected program, 7 of which could destroy files. 13 of these have been corrected, each with a test that fails on the old program. The other two were N05, of which a small part is left, and N11, the decisions of the owner, which have been made. Two things are missing:

1. **An independent check of these corrections.** So far only the one who made them has tested them. There will be no release before it.
2. **A person who goes through it by hand** on a real desktop: [MANUAL_TESTING.md](MANUAL_TESTING.md).

A file can still be lost if another program, or a power cut, does the wrong thing at the wrong moment. On the usual drives of Linux this moment lasts millionths of a second, on FAT, exFAT, NTFS and servers longer: [what can still cost a file](KNOWN_ISSUES.md#what-can-still-cost-a-file). The one who checks should say whether that is small enough.

After these, a beta makes sense, and not more: nearly everything was tested by machines, on one computer, on virtual screens. Nobody has yet gone through it by hand on a real desktop, pulled out a real USB stick, or used it every day on Wayland, GNOME, KDE or a computer with ARM.

## What was done

| | |
|---|---|
| Found and corrected | 43 findings of the first audit; 24 of 25 of the first independent check, and 8 more on the way; 13 of 15 of the second one: the [changelog](../CHANGELOG.md) says what they were |
| Added | archives, a list of jobs with pausing and stopping, a question for every name that is taken, merging, protection of system folders, a log, names for screen readers |
| Tested | [TEST_REPORT.md](TEST_REPORT.md), and in detail [data safety](DATA_SAFETY_REPORT.md), [crashes](CRASH_TEST_REPORT.md), [load](STRESS_TEST_REPORT.md) |
| Speed | [PERFORMANCE.md](PERFORMANCE.md); moving to another drive and unpacking take up to three times as long as before with many small files: [table](PERFORMANCE.md#after-the-second-corrections) |
| Where it runs | [COMPATIBILITY_MATRIX.md](COMPATIBILITY_MATRIX.md) |

## The list for a release

| | | |
|---|---|---|
| No known way to lose files | ✘ | what is known needs another program at the same moment, or a power cut: [K40, K42, K44, K47](KNOWN_ISSUES.md#what-can-still-cost-a-file) |
| No known crash | ✔ | 128,637 random actions on the present code; that is no proof |
| All P0 features there and tested | ✔ | [FEATURE_INVENTORY.md](FEATURE_INVENTORY.md), [TEST_CASES.md](TEST_CASES.md) |
| Full drive, missing rights, damaged and hostile files, hanging programs | ✔ | |
| Stopping leaves nothing half done | ✔ | |
| The corrections have been checked by somebody else | ✘ | |
| Starts again cleanly after it was killed | ✔ | |
| No warnings of the compiler, `clippy`, `rustfmt`, `cargo doc` | ✔ | |
| Coverage: 85 % of everything | ✔ | 86.20 % |
| Coverage: 95 % of the work on files | ✘ | 91.90 %; the rest are errors that are hard to bring about |
| No known holes in libraries, licences fit | ✔ | `cargo deny` on GitHub, for every version. It kept back 0.1.0-rc.3, for a fault in `zbus` that has been corrected since |
| Packages can be installed, used, installed again, removed | ✔ | the newest ones on eight distributions: [matrix](COMPATIBILITY_MATRIX.md) |
| Upgrade from an older version | – | there is none |
| By hand on a real desktop | ✘ | [MANUAL_TESTING.md](MANUAL_TESTING.md) |
| GNOME, KDE, Wayland | ✘ | GNOME Shell, KWin and Sway on virtual screens only, there with files dragged and pasted in both directions: [matrix](COMPATIBILITY_MATRIX.md#desktops) |
| ARM | ✘ | all tests pass on GitHub; nobody has used it there, and the packages have not been tried |
| Workflows have run on GitHub | ✔ | "CI" has passed, on x86_64 and ARM. "Packages" has made all packages for both. What failed when it tried them for the first time was the script that tries them |
| Licence, address, ID, contact | ✔ | [decided](#decided) |

## Packages

Packages with the number 0.1.0 that were made before the release, by hand or for a check, must not be published or passed on. Older ones have faults that can lose files. A system takes them for newer than the test version 0.1.0-rc.1, so remove them before you install that.

The ones to publish are made by GitHub from the tag, as [RELEASING.md](RELEASING.md) says. For the independent check, the workflow "Packages" can be started by hand; it publishes nothing.

There is no Snap: it would need rights that the store has to approve first.

## Decided

On 30 December 2026, by the owner:

| | |
|---|---|
| Licence | GPL-3.0-or-later |
| Address of the repository | `github.com/ravimahdan/platter` |
| Application ID | `io.github.ravimahdan.Platter`. It can never change after the first release |
| Name and address in the packages | in `packaging/deb/maintainer`. The address takes no mail; for security there are GitHub's private reports |
| The last ways to lose a file (N05) | make them smaller, which was done: [what is left](KNOWN_ISSUES.md#what-can-still-cost-a-file) |
| Independent check | before any release |

## Then

1. Have it checked by somebody else, and correct what they find.
2. Go through [MANUAL_TESTING.md](MANUAL_TESTING.md).
3. Push, and wait until the workflow "CI" has passed on GitHub.
4. Set the version to 0.1.0, date the part in [CHANGELOG.md](../CHANGELOG.md), tag `v0.1.0`, push the tag. The workflow makes a **draft**.
5. Try a package from the draft, publish.
