# Tasks

What has to be done before version 0.1.0 can be released. What may come later is on the [roadmap](ROADMAP.md), what is known not to work in [KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md).

## Decisions by the owner

Nothing can be released without the first four. [docs/RELEASING.md](docs/RELEASING.md) says where each one goes.

- [ ] Licence
- [ ] Address of the repository
- [ ] Application ID (`packaging/app-id`); it must never change after the first release
- [ ] Name and address for the packages (`packaging/deb/maintainer`), and private security reports switched on
- [ ] Is the wording of [AUTHORS.md](AUTHORS.md) as you want it?

## Before the first beta

- [ ] An independent check of the second corrections (N01 to N15). They have only been tested by the one who made them
- [ ] Decide about [K40 and K47](docs/KNOWN_ISSUES.md#what-can-still-cost-a-file), the last known ways to lose a file: accept them, or keep originals and deleted items in a private folder for a while
- [ ] Make new packages. Those in `dist/` are from before all corrections, and none of the [others](docs/RELEASE_READINESS.md#packages) may be passed on either
- [ ] Try moving and renaming on a real NFS and SMB share
- [ ] Go through [MANUAL_TESTING.md](docs/MANUAL_TESTING.md) on a real desktop, first of all M04 to M08: real USB sticks, large copies, the Trash
- [ ] Run the workflows once on GitHub; they have only been checked here

## Before version 1.0

- [ ] GNOME and KDE Plasma, on Wayland
- [ ] An ARM computer
- [ ] A screen reader, with a person who uses one
- [ ] 95 % coverage of the work on files (now 91.39 %)

## Done on 30 December 2026

- [x] Audit, 43 findings; an independent check found 19 of the corrections incomplete, and 25 findings in all
- [x] These corrected, but for the decisions above (B21): [remediation/](remediation/REMEDIATION_SUMMARY.md). A second independent check then found 15 more, 7 of which could destroy files
- [x] These 15 corrected as well, but for the decisions above (N11) and a remaining gap (N05)
- [x] Safety of files, crashes, missing basics such as archives and the list of jobs
- [x] Tests: 422 automatic ones, damaged files, a full drive, load, random use, other file systems, power cuts
- [x] Speed measured before and after
- [x] Names for screen readers, contrast, keyboard
- [x] Packages: `.deb`, `.rpm`, AppImage, `.tar.gz`, Flatpak, PKGBUILD, Nix; the first ones tried on twelve systems, the newest on eight distributions
- [x] Documents, workflows for GitHub
