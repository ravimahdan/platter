# Known issues

What does not work, or not as you might expect. If something else goes wrong, [SUPPORT.md](../SUPPORT.md) says how to report it. What is planned is in the [roadmap](../ROADMAP.md).

Two independent checks found faults that could lose files: 25 findings in the first ([the list](../remediation/DEFECT_RESOLUTION_REGISTER.md)), and 15 more in the program that had been corrected after it. These have been corrected in turn, but for the decisions of the owner. Nobody else has checked that yet. **What can still cost a file is [below](#what-can-still-cost-a-file).** Keep backups.

## What can still cost a file

Each of these needs another program, or a power cut, at the wrong moment. K40 and K47 are reasons not to release it before somebody else has looked at them.

| ID | What | What you can do |
|---|---|---|
| K40 | Before something is deleted for good, it gets a hidden name that nobody else knows, and is looked at once more there. So what another program puts in its place stays. Two gaps are left: a program that goes for this hidden name itself, and one that is already working inside a folder which is just being deleted. What it puts there in the same moment can be deleted too | Do not delete a folder in which something is still being written |
| K47 | When a file is moved to another drive, and another program changes the copy in the very moment in which the original goes, Platter writes the original again from what it still has open. If Platter is killed or the power fails in just this moment, only the changed copy is left | |
| K44 | Servers, and some drives made by programs (FUSE), cannot keep others from writing to a file while it is compared. There the contents are compared too, but a change right after that is not noticed if size and date stay as they were | Do not move files to or from a server while others work on them |
| K42 | After a power cut while files are moved to another drive, a file can be there twice, or a copy of the last one can be damaged beside its original. The original stays until the drive has confirmed the copy | Move it once more |

## Files

| ID | What | What you can do |
|---|---|---|
| K01 | Files copied in Platter arrive in other programs as paths in text, not as files. The other way works, but files that were cut elsewhere are copied, not moved | Use "Open with", or copy in the other program |
| K02 | Single files cannot be taken out of an archive | Unpack all of it. "Extract here" makes one folder that is easy to remove |
| K03 | A `.tar` file without the mark at its end is unpacked, but called "… (incomplete)", as it cannot be told whether something is missing. A few programs leave the mark out on purpose | Compare it with the source |
| K04 | ZIP and 7z cannot hold names that are not valid UTF-8, nor pipes and sockets. These are left out, and that is said | Use TAR for such files |
| K05 | A ZIP with a password hides the contents, but not the names. This is part of the format | Use 7z, where the names can be hidden too |
| K06 | On network drives, and if the system has no change notifications left, folders are looked at every 2 seconds. New and removed items show up, but not a new size of the same file | F5 |
| K07 | The owner of a file cannot be changed | `sudo chown` |
| K41 | If Platter is killed in the moment between making a hidden `.platter-….part` file and writing it down, an empty one stays | Delete it |
| K43 | Items that another program put into the Trash through a link in the path go back through links that belong to you or to the system. Those that Platter puts there have their real path | |
| K45 | A program that unpacks RAR and other rare archives has no time limit, as nobody can know how long it takes | "Stop" ends it |
| K46 | Taking back a move to another drive waits for the drive after every single item. With thousands of separately selected items this takes minutes (6 to 9 ms each on the test computer). A folder counts as one item | Move them back by hand instead of using undo |
| K48 | After a power cut, an item that was just being deleted or renamed can still have a hidden name such as `.platter-….part`. If Platter itself was killed, the next start gives it its name back | Show hidden files with Ctrl+H, and rename it |
| K49 | A file that another program has open for writing is not moved to another drive. The copy is made, the original stays, and that is said | Close it there, and try again |
| K50 | "Stop" while more than 256 MB are being compared at the end of a move leaves both the copy and the original | Delete the one you do not want |
| K51 | Something in an unfinished copy that Platter has not made, or that was changed, is kept with "(left over)" in its name. With RAR and other archives that another program unpacks, that is everything that was unpacked, if the program could not say before what is in it | Look at it, then delete it |
| K52 | Files with several names (hard links) keep them if all of these are copied or moved in one go, to a drive that can hold them and says exactly what has changed (not FAT, exFAT or servers). Otherwise each becomes a file of its own. That is not said | |
| K53 | On drives that can neither rename without replacing nor give a file a second name, renaming copies the file. If Platter is killed meanwhile, there is an incomplete one under the new name beside the whole one under the old name | Delete the new one |
| K54 | If Platter is killed while something goes to the Trash or comes back, a small `.trashinfo` file can stay there without its item | Harmless. Emptying the Trash does not remove it |
| K55 | On exFAT, a folder that has not been used for a while and in which something was renamed since cannot be told from another one. Then nothing is done, and that is said | Do it again |

## Drives

| ID | What | What you can do |
|---|---|---|
| K10 | Encrypted drives cannot be unlocked | Unlock them in the desktop's disk tool; then they show up |
| K11 | Addresses such as `smb://` are not opened | Mount them in the usual file manager; then they show up |
| K12 | Without `udisks2`, drives are shown but cannot be mounted or ejected | Install it |

## Window

| ID | What | What you can do |
|---|---|---|
| K20 | English only. Dates and times follow your language | [TRANSLATING.md](TRANSLATING.md) |
| K21 | The table of new names in "Rename many" is painted only. A screen reader does not read it | The result can be undone |
| K22 | Entries of a menu that open another menu have a picture character in the name that a screen reader says | |
| K23 | The page about used space has an empty strip at the bottom in tall windows | |
| K24 | OpenGL 2.1 or OpenGL ES 2 is needed | `LIBGL_ALWAYS_SOFTWARE=1 platter` draws without the graphics card |

## Packages

| ID | What | What you can do |
|---|---|---|
| K30 | The Flatpak cannot mount or eject, does not see other programs for "Open with" and "Open terminal", and shows the main drive as "usr" | Use another package |
| K31 | The packages are not signed | Compare `SHA256SUMS` |
| K32 | `lintian` misses a copyright file, and `appstreamcli` a homepage. Both follow once a licence and an address are chosen. Until then `scripts/check-version.sh vX.Y.Z` refuses a release | |
| K34 | Two `install.sh` for the same folder at the same moment are not kept apart | One after the other |
| K35 | There are three sets of packages with the number 0.1.0. Only the newest has the last corrections, and none is approved: [which is which](RELEASE_READINESS.md#packages) | |
| K33 | `cargo audit` says that three libraries behind the connection to screen readers (`zvariant`, `zvariant_derive`, `zbus_names`) get no more updates, as they have become a part of another one. No fault in them is known | Goes away with a newer egui |

## Not tried

These may work. Nobody has looked:

* computers with ARM processors,
* a Wayland session on a real desktop,
* desktops other than Cinnamon. Under Xvfb, without a desktop, it has been tried on eleven distributions; see the [compatibility matrix](COMPATIBILITY_MATRIX.md),
* the real `unrar` with a password (a stand-in was used),
* a real USB stick and a real server. A stick in a virtual computer was pulled out, and a drive that no longer answers was made with FUSE,
* drives larger than 4 TB, and folders with more than 100,000 files.
