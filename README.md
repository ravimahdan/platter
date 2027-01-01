<p align="center">
  <img src="assets/platter.svg" width="96" alt="">
</p>

<h1 align="center">Platter</h1>

<p align="center">A fast file manager for Linux that opens on your drives.</p>

<p align="center">
  <img src="docs/images/overview.png" width="820" alt="The overview: every drive with its size, used and free space as a bar">
</p>

Platter shows every drive with its size, used and free space, and what is taking up the room. It is written in Rust, draws on the graphics card, and stays quick in folders with 100,000 files.

> **Status: 0.1.0-rc.3, a test version. 0.1.0 is not approved for release yet.** Two independent checks found ways to lose files, the second one also in the corrected program. Those have been corrected too, but nobody else has checked that yet, and a small risk is known to remain. Until then, use it only on files that you have a second copy of. More is in [Is it ready to be released?](docs/RELEASE_READINESS.md) and [Known issues](docs/KNOWN_ISSUES.md).

| | |
|---|---|
| ![Pictures as large icons](docs/images/icons.png) | ![A list in dark colours with a preview beside it](docs/images/list.png) |
| ![Tiles, with the tree of folders in the sidebar](docs/images/tiles.png) | ![Columns, in the colours of Nord](docs/images/columns.png) |
| ![What is using the space, as a map](docs/images/space.png) | ![Two folders side by side](docs/images/two-sides.png) |

By default Platter looks like your desktop. It also has light and dark colours, 14 themes, and colours of your own, all in the settings (Ctrl+,).

<details>
<summary><b>See all 14 themes</b></summary>

<table>
<tr><td><img src="docs/images/theme-snow.png" alt="Platter in the colours of the theme Snow"><br>Snow</td><td><img src="docs/images/theme-graphite.png" alt="Platter in the colours of the theme Graphite"><br>Graphite</td></tr>
<tr><td><img src="docs/images/theme-midnight.png" alt="Platter in the colours of the theme Midnight"><br>Midnight</td><td><img src="docs/images/theme-sepia.png" alt="Platter in the colours of the theme Sepia"><br>Sepia</td></tr>
<tr><td><img src="docs/images/theme-nord.png" alt="Platter in the colours of the theme Nord"><br>Nord</td><td><img src="docs/images/theme-dracula.png" alt="Platter in the colours of the theme Dracula"><br>Dracula</td></tr>
<tr><td><img src="docs/images/theme-solarized-light.png" alt="Platter in the colours of the theme Solarized Light"><br>Solarized Light</td><td><img src="docs/images/theme-solarized-dark.png" alt="Platter in the colours of the theme Solarized Dark"><br>Solarized Dark</td></tr>
<tr><td><img src="docs/images/theme-gruvbox.png" alt="Platter in the colours of the theme Gruvbox"><br>Gruvbox</td><td><img src="docs/images/theme-latte.png" alt="Platter in the colours of the theme Catppuccin Latte"><br>Catppuccin Latte</td></tr>
<tr><td><img src="docs/images/theme-mocha.png" alt="Platter in the colours of the theme Catppuccin Mocha"><br>Catppuccin Mocha</td><td><img src="docs/images/theme-tokyo.png" alt="Platter in the colours of the theme Tokyo Night"><br>Tokyo Night</td></tr>
<tr><td><img src="docs/images/theme-rose.png" alt="Platter in the colours of the theme Rosé Pine"><br>Rosé Pine</td><td><img src="docs/images/theme-forest.png" alt="Platter in the colours of the theme Forest"><br>Forest</td></tr>
</table>

</details>

## What it does

- **Drives first.** The overview shows internal, external and network drives, USB sticks and memory cards. The bar turns amber at 85 % and red at 95 %. Mount, unmount and eject from there.
- **What is using the space.** Ctrl+U on any drive or folder shows a map, a ranked list and a split by type.
- **Five views.** List, icons with thumbnails, columns, compact, and tiles with the kind and size. With a tree of folders in the sidebar if you want one, tabs, two folders side by side, and columns of your choice such as owner or permissions. Each folder remembers its view, order and size of icons.
- **Quick look** with the space bar: PDF and Office documents, pictures, video, sound, text files of any length, archives and fonts.
- **Archives** without other programs: makes and unpacks ZIP, 7z and TAR (gz, xz, zst, bz2), also with a password. RAR and others are unpacked if a program for them is installed. To take out only some files, look into the archive with the space bar, choose them and press "Extract here".
- **Rename many files at once**, new files from templates, properties and permissions in plain words.
- **Your own entries in the right-click menu**, without code. Actions made for Nemo work too.
- **Looks like your desktop.** It follows its colours, icon theme, bookmarks and Trash, or has colours of its own.

### What it does to keep your files safe

- Nothing is overwritten. If a name is taken, Platter asks. "Replace" moves the old item to the Trash.
- A copy has a temporary name until it is complete. If another program changes a file while it is copied, the copy is kept as "… (incomplete)", and that is said. What a crash leaves behind is removed at the next start, but only what Platter has written down as its own and nobody has changed. Anything else in it is kept, with “(left over)” in its name.
- Moving to another drive deletes an original only after the drive has confirmed the copy, and both have been read again and are the same, byte for byte. Otherwise all of the original stays. This takes time with large files.
- Deleting for good and emptying the Trash apply to exactly the items you were asked about, not to whatever has their names by then. A Trash folder that is a link to somewhere else is not emptied.
- Copying and moving can be paused, stopped, and undone with Ctrl+Z, unless somebody has changed the items since. "Delete for good" and emptying the Trash cannot be undone, and both ask first.
- It collects nothing, and never uses the network by itself. Only if you choose "Connect to a server…", it asks the desktop (GVfs) to connect.

None of this replaces a backup. [How it is tested, and what it cannot promise](docs/DATA_SAFETY_REPORT.md)

## Download and install

Nothing has to be built. Download the file for your system, and run the command in the folder it is in:

| System | Download | Then |
|---|---|---|
| Ubuntu, Linux Mint, Debian, Pop!_OS, Zorin OS | [`platter_0.1.0-rc.3_amd64.deb`](https://github.com/ravimahdan/platter/releases/download/v0.1.0-rc.3/platter_0.1.0-rc.3_amd64.deb) | `sudo apt install ./platter_0.1.0-rc.3_amd64.deb` |
| Fedora, Rocky Linux, AlmaLinux | [`platter-0.1.0-rc.3-1.x86_64.rpm`](https://github.com/ravimahdan/platter/releases/download/v0.1.0-rc.3/platter-0.1.0-rc.3-1.x86_64.rpm) | `sudo dnf install ./platter-0.1.0-rc.3-1.x86_64.rpm` |
| Any other, without installing | [`Platter-0.1.0-rc.3-x86_64.AppImage`](https://github.com/ravimahdan/platter/releases/download/v0.1.0-rc.3/Platter-0.1.0-rc.3-x86_64.AppImage) | `chmod +x Platter-0.1.0-rc.3-x86_64.AppImage`, then open it |

After that, Platter is in the applications menu. Only the AppImage does not add itself there.

**[All files](https://github.com/ravimahdan/platter/releases)**, also for computers with ARM. **[INSTALL.md](INSTALL.md)** has openSUSE, Arch and the others, and how to check a download, upgrade and uninstall. If you would rather build it yourself: [BUILDING.md](BUILDING.md).

### System requirements

| | Minimum | Recommended |
|---|---|---|
| System | Linux with glibc 2.28 or later: Debian 10, Ubuntu 20.04, RHEL 8 and anything newer. Not Alpine or others with musl | A distribution of the last few years that was [tried](docs/COMPATIBILITY_MATRIX.md) |
| Processor | 64-bit Intel or AMD (x86_64), one core | Two cores or more: thumbnails, search and archives use all of them |
| Memory | 2 GB in the computer. Platter itself takes about 150 MB, also with 100,000 files in a folder | 4 GB or more, for large pictures and for packing archives as small as possible |
| Graphics | OpenGL 2.1 or OpenGL ES 2. Without a graphics card, Mesa draws on the processor | Any graphics card or chip with its driver |
| Desktop | X11 or Wayland | X11, where it was tried most; with a compositor for round corners and a shadow |
| Screen | 800 x 600 | 1280 x 800 or larger |
| Room on the drive | 30 MB | 500 MB more for thumbnails, which are shared with other programs |

The minimum was measured on one core without a graphics card: the window is there in 0.2 seconds, and at rest it takes next to no processor time. Nobody has tried it on a computer that is really this small or old. The recommended column is an estimate. ARM computers (aarch64) are [not tried](docs/KNOWN_ISSUES.md#not-tried) either; there you have to build it yourself.

### Programs it works with

**These programs are used if they are there.** Without them, only that one thing is missing:

| Program | For |
|---|---|
| `udisks2` | mounting, ejecting and unlocking drives. The `.deb`, the `.rpm` and the Arch package bring it along |
| `xdg-utils`, `glib2` (`gio`) | opening files, choosing the usual app, icons of your own |
| `poppler-utils` | pages of PDF files |
| `ffmpeg`, `pacat` (PulseAudio tools) | video and sound in quick look |
| `ffmpegthumbnailer` | thumbnails of videos |
| LibreOffice | pages of Office documents |
| `gvfs-backends`, `gvfs-fuse` | connecting to servers (SSH, Windows shares and others) |
| `7z`, `unrar` | RAR and other rare archives |

## Use

```
platter                 open on the drives
platter ~/Pictures      open a folder; a file is shown in its folder
platter --home          open the home folder
platter sftp://me@box   connect to a server
platter --new-window    a window of its own, even if one shows this place already
platter --light         light colours, this time only (or --dark)
```

These are the keys worth knowing first. **F1** shows all of them.

| Key | Does |
|---|---|
| Ctrl+1 to 5 | list, icons, columns, compact, tiles |
| Just type | filter this folder; Enter searches the folders inside |
| Space | quick look |
| Ctrl+wheel | larger or smaller icons; with Alt, the whole app |
| F2 | rename one or many |
| F3 | two folders side by side |
| Ctrl+L | type a path |
| Ctrl+H | show hidden files |
| Ctrl+U | what is using the space |
| Ctrl+J | file jobs that are running or done |
| Ctrl+Z | undo |
| Alt+Enter | properties |

### Your own entries in the right-click menu

Right-click, choose "Add to this menu…", pick an app and save. That is all "Open in VS Code" takes. With "Run a command" you can also write a command. It runs in the folder you are in:

| Write | For |
|---|---|
| `%F` | everything selected, with full paths |
| `%f` | the name of the first file |
| `%e` | that name without its ending |
| `%P` | the path of the folder you are in |

### Settings

Ctrl+, opens them. They are kept in `~/.config/platter/settings`, one per line. Delete the file to start again. `~/.config/platter/actions` holds your entries of the right-click menu.

### Make it the usual file manager

Platter never does this by itself. [INSTALL.md](INSTALL.md#make-it-the-usual-file-manager) shows how, and how to go back.

## When something does not work

| What you see | What to do |
|---|---|
| No window, or an error about OpenGL | Try `LIBGL_ALWAYS_SOFTWARE=1 platter`. If that works, the graphics driver is the reason |
| A drive cannot be mounted | Install `udisks2`. An encrypted one asks for its password or a key file |
| No thumbnails or pages | Install the program from the table above |
| Something else | [SUPPORT.md](SUPPORT.md) says what to send. The log is `~/.local/state/platter/log`, without names of your files |

## Take part

[ROADMAP.md](ROADMAP.md) says what may come next, and [Known issues](docs/KNOWN_ISSUES.md) what does not work yet. [CONTRIBUTING.md](CONTRIBUTING.md) explains how, [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) how the code is built. Please report security problems as described in [SECURITY.md](SECURITY.md), not in public.

## How it was made

Platter was built entirely with Claude Opus, an AI model by Anthropic: the code, the tests and the documents. Ravi Mahdan directed the project, made the decisions and tried it on a real desktop. The libraries, the icons and the font are the work of others, named in [AUTHORS.md](AUTHORS.md).

## Licence

Copyright © 2026 Ravi Mahdan and the contributors to Platter.

Platter is free software: you can redistribute it and/or modify it under the terms of the GNU General Public License as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. It comes **without any warranty**. The whole text is in [LICENSE](LICENSE).

The font is [Inter](https://rsms.me/inter/), under the SIL Open Font License ([assets/Inter-LICENSE.txt](assets/Inter-LICENSE.txt)). The licences of the libraries come with every package in `THIRD-PARTY-LICENSES.txt`.
