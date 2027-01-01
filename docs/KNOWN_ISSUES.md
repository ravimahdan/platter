# Known issues

Most of this page is not a list of faults. It has four parts:

* [What can still cost a file](#what-can-still-cost-a-file): read this one.
* [Not done yet](#not-done-yet): what is missing and can be added.
* [Limits and how it behaves](#limits-and-how-it-behaves): what no file manager can change, and what Platter does on purpose.
* [Not tried](#not-tried): what may work, but nobody has looked.

If something else goes wrong, [SUPPORT.md](../SUPPORT.md) says how to report it. What is planned is in the [roadmap](../ROADMAP.md). Numbers that are missing here have been solved.

Two independent checks found faults that could lose files: 25 findings in the first, and 15 more in the program that had been corrected after it. These have been corrected in turn. Nobody else has checked that yet. **What can still cost a file is [below](#what-can-still-cost-a-file).** Keep backups.

## What can still cost a file

Each of these needs another program, or a power cut, at the wrong moment. K40 and K47 are reasons not to release it before somebody else has looked at them.

| ID | What | What you can do |
|---|---|---|
| K40 | Before something is deleted for good, it gets a hidden name that nobody else knows, and is looked at once more there. So what another program puts in its place stays. What a program puts into a folder or changes in it while the folder is being deleted stays too. Two small gaps are left: a program that goes for the hidden name itself, and one that puts another file in the place of an old one in the few millionths of a second between the last look at it and its removal. On FAT, exFAT, NTFS and servers, whose dates are not exact enough, what comes into a folder meanwhile can still be deleted with it | Do not delete a folder in which something is still being written |
| K47 | When a file is moved to another drive, and another program changes the copy in the very moment in which the original goes, Platter writes the original again from what it still has open. If Platter is killed or the power fails in just this moment, only the changed copy is left. It takes both at once, and is then as if the other program had changed the moved file a moment later. Closing it would mean to keep all originals for a while, and so to free no space | |
| K44 | Servers, and some drives made by programs (FUSE), cannot keep others from writing to a file while it is compared. There the contents are compared too, and once more if the server says that the copy was touched since. If it does not say so, a change with the same size and date is not noticed | Do not move files to or from a server while others work on them |
| K42 | After a power cut while files are moved to another drive, a file can be there twice, or a copy of the last one can be damaged beside its original. The original stays until the drive has confirmed the copy | Move it once more |

## Not done yet

These are gaps. Nothing but work stands in the way.

| ID | What | What you can do |
|---|---|---|
| K20 | English only. Dates and times follow your language | [TRANSLATING.md](TRANSLATING.md) |
| K30 | The Flatpak cannot mount or eject, does not see other programs for "Open with" and "Open terminal", and shows the main drive as "usr" | Use another package |
| K31 | The packages are not signed with a key of the project. GitHub writes down that they come from its workflow | `gh attestation verify FILE --repo ravimahdan/platter`, or compare `SHA256SUMS` |
| K11 | Servers in the network are not found by themselves, and their passwords are not kept | Type the address; keep the folder as a bookmark |
| K60 | "Recent" cannot be emptied, nor can one file be taken out of it. A file that is renamed or moved is no longer in it until it is opened again | The privacy settings of the desktop can turn it off |
| K61 | A folder that is renamed or moved is shown in the usual way again, as its view is remembered under its path. The columns of the list and their widths are the same for all folders | Choose the view again |
| K10 | Of encrypted drives, those with LUKS or BitLocker can be unlocked, but not those of VeraCrypt | Open them with VeraCrypt |
| K01 | On Wayland, files can be dragged into other programs with a mouse or a touchpad, but not with a finger on a touch screen | Copy and paste, or "Open with" |

## Limits and how it behaves

### Set by formats, drives and desktops

A file manager cannot change these.

| ID | What | What you can do |
|---|---|---|
| K04 | ZIP and 7z cannot hold names that are not valid UTF-8, nor pipes and sockets. These are left out, and that is said | Use TAR for such files |
| K05 | A ZIP with a password hides the contents, but not the names. This is part of the format | Use 7z, where the names can be hidden too |
| K02 | Without a 7-Zip that knows RAR, `unrar` unpacks the whole archive out of sight if a chosen name has one of `*?\` in it or begins with `@`, as it knows no way to say that these are only letters. Then it takes as long, and needs as much room, as all of it. Links to something that was not chosen are left out, and that is said | Install 7-Zip with RAR (`7zip`, on some systems also `7zip-rar`) |
| K52 | Files with several names (hard links) keep them if all of these are copied or moved in one go, to a drive that can hold them and says exactly what has changed (not FAT, exFAT or servers). Otherwise each becomes a file of its own. Platter says how many when it is done | |
| K55 | On exFAT, a folder that has not been used for a while and in which something was renamed since cannot be told from another one. Then nothing is done, and that is said | Do it again |
| K53 | On drives that can neither rename without replacing nor give a file a second name, renaming copies the file. If Platter is killed meanwhile, there is an incomplete one under the new name beside the whole one under the old name | Delete the new one |
| K06 | On network drives, and while the system has no change notifications left, folders are looked at every 2 seconds. A new size of a file in them shows up then too, but later on slow servers, and not in folders with more than 200,000 items or where looking at all of them takes longer than 5 seconds | F5 |
| K48 | After a power cut, an item that was just being deleted can still be there, with a hidden name such as `.platter-….part`. The same goes for the original of something that was moved to another drive; its copy is whole. If Platter itself was killed, the next start gives it its name back | Show hidden files with Ctrl+H, and delete it |
| K54 | If Platter is killed while something goes to the Trash or comes back, a small `.trashinfo` file can stay there without its item. The next start removes it if it is older than an hour. On other drives that waits until the Trash is emptied | Harmless |
| K58 | After a power cut or pulling it out, an NTFS drive sometimes cannot be opened by Linux any more ("Invalid argument"). That comes from the driver, not from Platter; in the tests, the files that had been moved to it were whole after a repair | `chkdsk /f` on Windows, or `sudo ntfsfix -d /dev/…` |
| K12 | Drives are mounted and ejected by `udisks2`, a service of the system. The `.deb`, the `.rpm` and the Arch package bring it along. An AppImage or a `.tar.gz` cannot install anything, and on NixOS it is a setting of the system | If it is missing, install `udisks2`, or set `services.udisks2.enable` |
| K59 | Servers need `gvfs-backends` and `gvfs-fuse`, which the desktop uses for them too | Install them |
| K57 | On Wayland, only the desktop can bring a window to the front. From a menu, or from another program that passes on the word of the desktop, the window that already shows a place comes up. From a terminal, and on Sway as it is set at first, a second window opens instead | On Sway: `focus_on_window_activation focus` |
| K24 | OpenGL 2.1 or OpenGL ES 2 is needed | `LIBGL_ALWAYS_SOFTWARE=1 platter` draws without the graphics card |
| K33 | `cargo audit` says that three libraries behind the connection to screen readers (`zvariant`, `zvariant_derive`, `zbus_names`) get no more updates, as they have become a part of another one. No fault in them is known | Goes away with a newer egui |

### On purpose

Here the other way would be less safe, or would hide something.

| ID | What | What you can do |
|---|---|---|
| K49 | A file that another program has open for writing is not moved to another drive. The copy is made, the original stays, and that is said | Close it there, and try again |
| K50 | "Stop" while a move compares the copy at its end takes the copy away again. Both stay if the copy has replaced something, or if anything was done to either of them since | Delete the one you do not want |
| K51 | Something in an unfinished copy that Platter has not made, or that was changed, is kept with "(left over)" in its name. With RAR and other archives that another program unpacks, that is everything that was unpacked, if the program could not say before what is in it | Look at it, then delete it |
| K46 | Taking back a move to another drive, in which many items had got other names because theirs were taken, waits for the drive after each of these (6 to 9 ms on the test computer). All others go back together | |
| K43 | Items that another program put into the Trash through a link in the path go back through links that belong to you or to the system. Those that Platter puts there have their real path | |
| K03 | A `.tar` file that is not compressed and has no mark at its end is unpacked, but called "… (incomplete)", as it cannot be told whether something is missing. A few programs leave the mark out on purpose. A compressed one has an end of its own, which is enough | Compare it with the source |
| K45 | A program that unpacks RAR and other rare archives has no time limit, as nobody can know how long it takes | "Stop" ends it |
| K32 | The address of the maintainer in the packages is one of GitHub that takes no mail. Reports go to the page of the project instead | |

## Not tried

These may work. Nobody has looked:

* a computer with an ARM processor. The tests pass on one of GitHub's, but nobody has used the window or the packages there,
* a Wayland session on a real desktop. GNOME Shell, KWin and Sway were tried on virtual screens, with a mouse, keys and another program,
* dragging files out of the window and into it in Cinnamon's Wayland session. On a virtual screen it tells all programs wrong places of the mouse, so nothing could be dragged there at all,
* servers in the Flatpak (K56). They probably do not work there,
* the question for the password when an owner is changed. In the tests, something else answered in its place,
* desktops other than Cinnamon. Under Xvfb, without a desktop, it has been tried on eleven distributions; see the [compatibility matrix](COMPATIBILITY_MATRIX.md),
* pulling out a real USB stick, except once by accident, and a real server. A stick in a virtual computer was pulled out, a drive that no longer answers was made with FUSE, and SSH and a Windows share were tried in a container,
* drives larger than 8 TB, and folders with more than a million files.
