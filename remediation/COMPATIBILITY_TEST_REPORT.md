# Compatibility tests

Where the **corrected** program was tried. A system that is not named here was not tried again. The older table in [docs/COMPATIBILITY_MATRIX.md](../docs/COMPATIBILITY_MATRIX.md) is about the packages with the faults.

## Packages

Made with `scripts/build-portable.sh`, in a container with glibc 2.28, from a copy of this source. `cargo build --release --locked` on the computer itself passes too, but that program needs glibc 2.39 and is not for others.

All packages hold the same program. It needs glibc 2.28; the `.deb` says so (B22).

| Package | Size in bytes |
|---|---|
| `platter_0.1.0_amd64.deb` | 8,099,648 |
| `platter-0.1.0-1.x86_64.rpm` | 7,971,612 |
| `Platter-0.1.0-x86_64.AppImage` | 11,790,840 |
| `platter-0.1.0-linux-x86_64.tar.gz` | 11,863,576 |
| `platter-0.1.0-x86_64.flatpak` | 7,962,696 |
| SHA-256 of the program in them | `9b9ded8ce0971850460cd53e70bdafc8c33633e7c90524a831564d6e583a5059` |

**They must not be published.** They have the example ID, no licence and no address (B21). They are for the re-verification only, and are not in `dist/`, where the old ones still are.

## Systems

`scripts/test-package.sh`, each in a fresh container: install, start on a virtual screen, make a folder with the keyboard, look through the log, install once more, remove. The settings have to stay, and nothing else may.

| System | Package | Result |
|---|---|---|
| Debian 12 | `.deb` | ✔ |
| Debian 13 | `.deb` | ✔ |
| Ubuntu 22.04.5 | `.deb` | ✔ |
| Ubuntu 24.04.5 | `.deb` | ✔ |
| AlmaLinux 8.10 | `.rpm` | ✔ in the second try; in the first one a download of the test's own tools stood still until the time was up |
| Rocky Linux 9.9 | `.rpm` | ✔ |
| Fedora 45 | `.rpm` | ✔ |
| openSUSE Leap 16.0 | `.rpm` | ✔ |
| Debian 12 | AppImage | ✔, used only; there is nothing to install |
| Debian 12 | `.tar.gz` with `install.sh` | ✔ |
| Alpine (BusyBox, musl) | `.tar.gz` | refused before anything is changed, as the program cannot run there |
| Alpine, with a stand-in for the program | `install.sh` alone | ✔ refuses files of others, installs, installs again, keeps what was changed, removes |

A container has no desktop, no drives of its own, and the kernel of this computer. This shows that a package fits and that the program runs. It does not show that everything works on that system.

**Not tried again:** Ubuntu 26.04, AlmaLinux 9, Rocky Linux 10, openSUSE Tumbleweed, Arch, Nix, and the Flatpak in use. The contents of the Flatpak were looked at, nothing more.

## What is in the packages

* No name, path or other trace of the computer they were made on: every file of every package was searched for them (B24).
* `lintian` for the `.deb`: one warning, that there is no copyright notice yet (B21).
* `desktop-file-validate`: nothing. `appstreamcli validate`: no address of the project yet (B21).
* `rpmlint` was not run again.

## The gate for a release

| | Without a version | With `v0.1.0` |
|---|---|---|
| `scripts/check-version.sh` | passes | **refuses**: licence, address, ID, contact and the date of the changelog are missing |
| `scripts/check-metadata.sh` | passes, with notes | **refuses** |

That is what they should do until the owner has decided. That a complete release would pass is shown by `packaging::an_incomplete_release_is_refused`, on a copy with made-up values.

## File systems

FAT32, exFAT, NTFS (`ntfs3`), Btrfs, XFS and ext4: see [DATA_SAFETY_TEST_REPORT.md](DATA_SAFETY_TEST_REPORT.md#other-file-systems). Not tried: `ntfs-3g`, ZFS, F2FS, bcachefs, and real NFS, SMB or SSHFS.

## Settings and data of the audited version

| | Result |
|---|---|
| Settings and bookmarks | same files, same format; the code that reads and writes them is unchanged |
| Items in the Trash | same format; restored as before |
| Notes about unfinished copies | dropped. They do not say which files were meant (B06) |
| An installation made by the old `install.sh` | its list has no checksums. Everything on it that looks different from the new files is kept as `NAME.platter-saved` |

## Build

| | |
|---|---|
| Rust 1.96.0 | all checks and tests |
| Rust 1.95, the oldest that is promised | `cargo check --all-targets --locked` passes |
| x86_64 | built and used |
| ARM, 32 bit | not tried |
| X11 | on virtual screens |
| Wayland, a real desktop | not tried |
