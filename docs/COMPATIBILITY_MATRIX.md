# Where it runs

State: version 0.1.0, 30 December 2026. **✔ tried** means that somebody or a script has done it. **Open** means that nobody has. That something builds is not counted.

## Distributions

> **The big table is about the first packages of 0.1.0**, which had the faults of the [register](../remediation/DEFECT_RESOLUTION_REGISTER.md). Which of these systems were tried again after the first corrections is in the [report](../remediation/COMPATIBILITY_TEST_REPORT.md). What was tried with the present program is here:

| System | Its own `dpkg` or `rpm`: over the previous package, again, check, remove | Program starts | `install.sh` of the `.tar.gz` |
|---|---|---|---|
| Debian 12, Debian 13, Ubuntu 22.04, Ubuntu 24.04 | ✔ | ✔ | ✔ install, start, remove |
| AlmaLinux 8.10, Rocky Linux 9.9, Fedora 45 | ✔ | ✔ | ✔ install, start, remove |
| openSUSE Leap 16.0 | ✔ | ✔ | refused before anything was written, as the image has no `find`; that is right (N13) |
| Alpine 3.25 | – | does not run (musl), as expected | refused, nothing written |

This was done in containers and private copies of their file systems, **without network**. So the packages a system has to fetch for Platter were not fetched again: the declared dependencies are the same as those of the package before, which was installed with them. The window of the program from the `.deb`, the `.rpm`, the `.tar.gz` and the AppImage was used on a virtual screen on Linux Mint. The Flatpak was only opened and its program compared; it was not installed.


Each package was installed in a fresh container, started on a virtual screen (Xvfb, Mesa without a graphics card), a folder was made with the keyboard, the log was looked through, the package was installed over itself, and removed. The settings had to stay. `scripts/test-package.sh` does it.

| Distribution | glibc | Package | Install | Window and keyboard | Install again | Remove |
|---|---|---|---|---|---|---|
| Debian 12 | 2.36 | .deb | ✔ | ✔ | ✔ | ✔ |
| Debian 13 | 2.41 | .deb | ✔ | ✔ | ✔ | ✔ |
| Ubuntu 22.04 | 2.35 | .deb | ✔ | ✔ | ✔ | ✔ |
| Ubuntu 24.04 | 2.39 | .deb | ✔ | ✔ | ✔ | ✔ |
| Ubuntu 26.04 | 2.43 | .deb | ✔ | ✔ | ✔ | ✔ |
| Fedora 45 | 2.44 | .rpm | ✔ | ✔ | ✔ | ✔ |
| AlmaLinux 8.10 | 2.28 | .rpm | ✔ | ✔ | ✔ | ✔ |
| AlmaLinux 9.9 | 2.34 | .rpm | ✔ | ✔ | ✔ | ✔ |
| Rocky Linux 10.3 | 2.39 | .rpm | ✔ | open: no virtual screen to be had there | ✔ | ✔ |
| openSUSE Leap 16.1 | 2.40 | .rpm | ✔ | ✔ | ✔ | ✔ |
| openSUSE Tumbleweed | 2.44 | .rpm | ✔ | ✔ | ✔ | ✔ |
| Arch Linux | 2.44 | PKGBUILD, built there | ✔ | ✔ | – | ✔ |
| Debian 12 | 2.36 | AppImage | not needed | ✔ | not needed | delete the file |
| Debian 12 | 2.36 | .tar.gz with `install.sh` | ✔ | ✔ | ✔ | ✔ |
| Linux Mint, kernel 7.0 | 2.39 | Flatpak bundle (runtime 25.08) | ✔ | ✔, Trash too | ✔ | ✔ |
| Linux Mint, kernel 7.0 | 2.39 | Flatpak built from its manifest | ✔ | ✔ | – | ✔ |
| Nix (nixos-unstable), in its container | | `packaging/nix/package.nix` | ✔ builds, its tests pass | only `--version` | – | – |

A container has no desktop, no real drives and the kernel of the computer it runs on. So this shows that the package fits and the program runs, not that everything works on that system.

**Should work, but open:** Linux Mint, Pop!_OS, Zorin and elementary OS with the `.deb` of the Ubuntu they are made from; Manjaro and EndeavourOS with the PKGBUILD; RHEL like AlmaLinux. **Will not work:** Alpine and other systems with musl instead of glibc, and anything older than glibc 2.28, such as Ubuntu 18.04 or CentOS 7. There the Flatpak may.

## Desktops

| Desktop | X11 | Wayland |
|---|---|---|
| Cinnamon | ✔ by the owner, during development | open |
| GNOME | open | open |
| KDE Plasma | open | open |
| XFCE, MATE, LXQt | open | does not apply |
| Window manager alone (muffin, metacity) | ✔ on a virtual screen | does not apply |

Wayland is built in, through the same library (`winit`) that many other programs use.

## Processors

| | Builds | Runs |
|---|---|---|
| x86_64 | ✔ | ✔ |
| aarch64 (ARM) | open; the workflow is set up to build and test it | open |

## File systems

| | |
|---|---|
| ext4, tmpfs | ✔ all tests |
| FAT32, exFAT, NTFS (`ntfs3`), Btrfs, XFS, ext4 | ✔ `scripts/test-drives.sh`: work on files, archives, a full drive, and power cuts, on images in virtual machines; FAT32, exFAT and ext4 also pulled out |
| NTFS through FUSE (`ntfs-3g`), ZFS, F2FS, bcachefs | open |
| NFS, SMB, SSHFS | open; folders there are looked at every 2 seconds, as `inotify` does not see changes by others. That a drive no longer answers has been tried with FUSE |

FAT and exFAT know no rights, no links and fewer signs in names. What cannot be written is said for each item.

## What it needs

| | |
|---|---|
| Rust to build | 1.95 (✔ checked) or later |
| glibc | 2.28 or later |
| OpenGL | 2.1, or OpenGL ES 2.0 |
| systemd | not needed |
| Other programs | none; [README.md](../README.md#install) lists what more they bring |
