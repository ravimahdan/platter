<p align="center">
  <img src="assets/platter.svg" width="96" alt="">
</p>

<h1 align="center">Platter</h1>

<p align="center">A fast file manager for Linux that opens on your drives.</p>

<p align="center">
  <img src="docs/images/overview.png" width="820" alt="The overview: every drive with its size, used and free space as a bar">
</p>

Platter shows every drive with its size, used and free space, and what is taking up the room. It is written in Rust, draws on the graphics card, and stays quick in folders with 100,000 files.

> **Status: version 0.1.0, not approved for release.** Two independent checks found ways to lose files, the second one also in the corrected program. Those have been corrected too, but nobody else has checked that yet, and a small risk is known to remain. Until then, use it only on files that you have a second copy of. More is in [Is it ready to be released?](docs/RELEASE_READINESS.md) and [Known issues](docs/KNOWN_ISSUES.md).

| | |
|---|---|
| ![Pictures as large icons](docs/images/icons.png) | ![A list in dark colours with a preview beside it](docs/images/list.png) |
| ![What is using the space, as a map](docs/images/space.png) | ![Two folders side by side](docs/images/two-sides.png) |

## What it does

- **Drives first.** The overview shows internal, external and network drives, USB sticks and memory cards. The bar turns amber at 85 % and red at 95 %. Mount, unmount and eject from there.
- **What is using the space.** Ctrl+U on any drive or folder shows a map, a ranked list and a split by type.
- **Three views.** List, icons with thumbnails, and columns. With tabs, two folders side by side, and columns of your choice such as owner or permissions.
- **Quick look** with the space bar: PDF and Office documents, pictures, video, sound, text files of any length, archives and fonts.
- **Archives** without other programs: makes and unpacks ZIP, 7z and TAR (gz, xz, zst, bz2), also with a password. RAR and others are unpacked if a program for them is installed.
- **Rename many files at once**, new files from templates, properties and permissions in plain words.
- **Your own entries in the right-click menu**, without code. Actions made for Nemo work too.
- **Looks like your desktop.** It follows its colours, icon theme, bookmarks and Trash, or has colours of its own.

### What it does to keep your files safe

- Nothing is overwritten. If a name is taken, Platter asks. "Replace" moves the old item to the Trash.
- A copy has a temporary name until it is complete. If another program changes a file while it is copied, the copy is kept as "… (incomplete)", and that is said. What a crash leaves behind is removed at the next start, but only what Platter has written down as its own and nobody has changed. Anything else in it is kept, with “(left over)” in its name.
- Moving to another drive deletes an original only after the drive has confirmed the copy, and both have been read again and are the same, byte for byte. Otherwise all of the original stays. This takes time with large files.
- Deleting for good and emptying the Trash apply to exactly the items you were asked about, not to whatever has their names by then. A Trash folder that is a link to somewhere else is not emptied.
- Copying and moving can be paused, stopped, and undone with Ctrl+Z, unless somebody has changed the items since. "Delete for good" and emptying the Trash cannot be undone, and both ask first.
- It never uses the network, and collects nothing.

None of this replaces a backup. [How it is tested, and what it cannot promise](docs/DATA_SAFETY_REPORT.md)

## Install

Packages for Debian, Ubuntu, Linux Mint, Fedora, openSUSE and others, an AppImage and a `.tar.gz` are described in **[INSTALL.md](INSTALL.md)**, with upgrading and uninstalling. No package has been published yet; until then, build it yourself:

```sh
cargo build --release
./target/release/platter
```

That needs Rust 1.95 or later and a C compiler. [BUILDING.md](BUILDING.md) has the details.

**It is made for** x86_64 with glibc 2.28 or later (as in Debian 10, Ubuntu 20.04, RHEL 8 and anything newer) and OpenGL 2.1 or OpenGL ES 2. It has been tried on the distributions in the [compatibility matrix](docs/COMPATIBILITY_MATRIX.md), which also says what has *not* been tried, such as ARM computers.

**These programs are used if they are there.** Without them, only that one thing is missing:

| Program | For |
|---|---|
| `udisks2` | mounting and ejecting |
| `xdg-utils`, `glib2` (`gio`) | opening files, choosing the usual app, icons of your own |
| `poppler-utils` | pages of PDF files |
| `ffmpeg`, `pacat` (PulseAudio tools) | video and sound in quick look |
| `ffmpegthumbnailer` | thumbnails of videos |
| LibreOffice | pages of Office documents |
| `7z`, `unrar` | RAR and other rare archives |

## Use

```
platter                 open on the drives
platter ~/Pictures      open a folder; a file is shown in its folder
platter --home          open the home folder
platter --light         light colours, this time only (or --dark)
```

These are the keys worth knowing first. **F1** shows all of them.

| Key | Does |
|---|---|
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
| A drive cannot be mounted | Install `udisks2`. Encrypted drives have to be unlocked in the desktop's disk tool first |
| No thumbnails or pages | Install the program from the table above |
| Something else | [SUPPORT.md](SUPPORT.md) says what to send. The log is `~/.local/state/platter/log`, without names of your files |

## Not there yet

- Addresses such as `smb://`. Shares that are already mounted do show up.
- Unlocking encrypted drives, and changing the owner of a file.
- Taking single files out of an archive.
- Handing files to other apps by copying: they only get the path as text.
- Other languages than English.

[ROADMAP.md](ROADMAP.md) says what may come next.

## Take part

[CONTRIBUTING.md](CONTRIBUTING.md) explains how, [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) how the code is built. Please report security problems as described in [SECURITY.md](SECURITY.md), not in public.

## Licence

No licence has been chosen yet. Until there is a `LICENSE` file, all rights are reserved.

The font is [Inter](https://rsms.me/inter/), under the SIL Open Font License ([assets/Inter-LICENSE.txt](assets/Inter-LICENSE.txt)). The licences of the libraries come with every package in `THIRD-PARTY-LICENSES.txt`.
