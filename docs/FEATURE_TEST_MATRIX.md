# Which feature is tested how

The numbers count the cases in [TEST_CASES.md](TEST_CASES.md) and [NEGATIVE_TEST_CASES.md](NEGATIVE_TEST_CASES.md); their IDs begin with the ID here. State: 30 December 2026, version 0.1.0.

**By hand** means the list in [MANUAL_TESTING.md](MANUAL_TESTING.md), which nobody has gone through yet. **Systems** are those in the [compatibility matrix](COMPATIBILITY_MATRIX.md): there each package was started and a folder made with the keyboard, not every feature tried.

**This table is from before the independent check**, which found faults in features that say "passed" here. It shows which cases there are, not that a feature is free of faults. What was tested after the corrections is in the [regression matrix](../remediation/FEATURE_REGRESSION_MATRIX.md).

| ID | Feature | Priority | Status | Should do | Wrong use, failures | Limits | Stopping | Recovering | Load | Automatic | By hand | Systems | Result | Known issues |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| COPY | Copy and paste | P0 | done | 5 | 12 | 5 | 2 | 1 | 1 | yes | M05, M06, M12 open | Linux Mint | 26 of 26 passed | [K01](KNOWN_ISSUES.md) |
| MOVE | Cut and move | P0 | done | 2 | 6 | 2 | 1 | – | – | yes | M05 open | Linux Mint | 11 of 11 passed | none |
| CONF | A name that is taken | P0 | done | 3 | 4 | 1 | – | – | – | yes | M07 open | Linux Mint | 8 of 8 passed | none |
| NEW | New folders and files | P0 | done | 4 | 2 | 1 | – | – | – | yes | – | Linux Mint | 7 of 7 passed | none |
| NAME | Rename one or many | P0 | done | 3 | 4 | 3 | – | – | 1 | yes | – | Linux Mint | 11 of 11 passed | [K21](KNOWN_ISSUES.md) |
| TRASH | Trash and restore | P0 | done | 3 | 6 | 2 | – | – | – | yes | M08 open | Linux Mint | 11 of 11 passed | none |
| DEL | Delete for good | P0 | done | 2 | 3 | 2 | 1 | – | 1 | yes | – | Linux Mint | 9 of 9 passed | none |
| UNDO | Undo | P0 | done | 1 | – | 2 | – | – | – | yes | – | Linux Mint | 3 of 3 passed | none |
| PACK | Make archives | P0 | done | 4 | 3 | 4 | 1 | – | 1 | yes | M09 open | Linux Mint | 13 of 13 passed | [K04](KNOWN_ISSUES.md), [K05](KNOWN_ISSUES.md) |
| UNPACK | Unpack archives | P0 | done | 3 | 10 | 2 | 2 | – | – | yes | M09 open | Linux Mint | 17 of 17 passed | [K02](KNOWN_ISSUES.md), [K03](KNOWN_ISSUES.md) |
| JOBS | Progress, pause, stop, queue | P0 | done | 3 | 2 | 2 | 3 | – | 1 | yes | – | Linux Mint | 11 of 11 passed | none |
| SAFE | Crashes, own files, log | P0 | done | 2 | 6 | – | – | – | 2 | yes | M15, M17 open | Linux Mint | 10 of 10 passed | none |
| LIST | Reading and watching folders | P1 | done | 2 | 2 | 2 | – | – | 1 | yes | – | Linux Mint | 7 of 7 passed | [K06](KNOWN_ISSUES.md) |
| WIN | Views, tabs, windows, keyboard | P1 | done | 4 | – | 2 | – | – | – | yes | M01, M02, M14 open | Linux Mint | 6 of 6 passed | [K22](KNOWN_ISSUES.md), [K23](KNOWN_ISSUES.md) |
| FIND | Filter, search, sort | P1 | done | 3 | – | 1 | – | – | – | yes | – | Linux Mint | 4 of 4 passed | none |
| OPEN | Open files, programs, terminal, as root | P1 | done | 5 | 6 | – | – | – | – | yes | M11, M18 open | Linux Mint | 11 of 11 passed | [K30](KNOWN_ISSUES.md) |
| LOOK | Quick look, preview, thumbnails | P1 | done | 4 | 5 | 1 | – | – | – | yes | M10 open | Linux Mint | 10 of 10 passed | none |
| DRIVE | Drives | P1 | done | 3 | 2 | 1 | – | – | – | yes | M03, M04, M05 open | Linux Mint | 5 of 6 passed, 1 not run | [K10](KNOWN_ISSUES.md), [K11](KNOWN_ISSUES.md), [K12](KNOWN_ISSUES.md) |
| SPACE | What is using the space | P1 | done | 2 | – | – | – | – | – | yes | – | Linux Mint | 2 of 2 passed | [K23](KNOWN_ISSUES.md) |
| PROPS | Properties and permissions | P1 | done | 2 | 1 | – | – | – | – | yes | – | Linux Mint | 3 of 3 passed | [K07](KNOWN_ISSUES.md) |
| SIDE | Sidebar and bookmarks | P1 | done | 1 | – | 1 | – | – | – | yes | – | Linux Mint | 2 of 2 passed | none |
| SET | Settings, themes, dates | P1 | done | 4 | 1 | 1 | – | – | – | yes | M13 open | Linux Mint | 6 of 6 passed | [K20](KNOWN_ISSUES.md) |
| MENU | Own entries in the right-click menu | P2 | done | 2 | 2 | 1 | – | – | – | yes | – | Linux Mint | 5 of 5 passed | none |
| ICON | Icons and colours of folders | P2 | done | 1 | – | 1 | – | – | – | yes | – | Linux Mint | 2 of 2 passed | none |
| READ | Screen readers and keyboard only | P1 | done | 2 | – | – | – | – | – | yes | M16 open | Linux Mint | 2 of 2 passed | [K21](KNOWN_ISSUES.md), [K22](KNOWN_ISSUES.md) |
| PKG | Packages | P1 | done | 17 packages and systems | – | – | – | – | – | `scripts/test-package.sh` | M01 open | all | see the matrix | K30, K31, K32 |
| | **Sum** | | | **70** | **77** | **37** | **10** | **1** | **8** | | | | **202 of 203 passed** | |

What does not exist yet is not in this list, but in [FEATURE_GAP_ANALYSIS.md](FEATURE_GAP_ANALYSIS.md).
