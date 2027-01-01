# Changelog

What changed for users. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org).

## [Unreleased]

## [0.1.0-rc.4] - 2027-01-02

The third test version, before 0.1.0. There is no 0.1.0-rc.3: it was made, but never published, because of a fault in a library. As with the others, **try it only on files that you have a second copy of**: see "What can still cost a file" in `docs/KNOWN_ISSUES.md`.

### Added

- Each folder remembers how it is shown: list, icons, compact or tiles, the size of the icons, and the order. The menu with the three dots and the one of the folder have "Make this the usual view" and "Back to the usual view". Columns go along from folder to folder and belong to the tab. The settings can turn this off under "Files", and forget all of it

### Security

- Enter on "Cancel" did what the question had asked about: a file was deleted for good, or a password sent to a server. In every question, Enter is now for the button that Tab has led to, and for the usual answer only if there is none
- Enter on a button or a place that Tab had led to opened the file that was selected, which could be a program, instead of using the button. Space did both
- A library for the connection to screen readers, `zbus`, could come to a stop and not answer them any more ([RUSTSEC-2026-0752](https://rustsec.org/advisories/RUSTSEC-2026-0752)). Platter has the corrected one now

### Fixed

- In the settings under "More", the buttons seemed to do nothing: the actions and the shortcuts came up only after "Done", and the folder opened behind the settings. They come to the front now, and the settings come back after the first two
- Ctrl+L and Ctrl+F during quick look put what was typed behind it. Quick look closes now

## [0.1.0-rc.2] - 2027-01-01

The second test version, before 0.1.0. As with the first one, **try it only on files that you have a second copy of**: see "What can still cost a file" in `docs/KNOWN_ISSUES.md`.

### Added

- "Recent" in the sidebar: the files you used last, here and in other programs, with the folder each one is in. Files that you open in Platter are added to the list of the desktop, unless its privacy settings say not to remember them

### Fixed

- A window that was maximised when it was closed is maximised again the next time. Its other size is kept too

### Changed

- With Platter's own icons, the Trash in the sidebar has the colour of the folders, if you gave them one

## [0.1.0-rc.1] - 2026-12-31

A test version, before 0.1.0. **Try it only on files that you have a second copy of.** Two independent checks found ways to lose files. Those have been corrected, but nobody else has checked the corrections yet, and a small risk is known to remain: see "What can still cost a file" in `docs/KNOWN_ISSUES.md`.

### Added

- Overview of all drives with size, used and free space; mounting, unmounting, ejecting
- Map and list of what is using the space
- Five views: list, icons, columns, compact and tiles (Ctrl+1 to 5); tabs; two folders side by side; preview and quick look
- Making and unpacking archives, also with a password
- Taking single files and folders out of an archive: look into it with the space bar, choose, "Extract here" or "Extract to…"
- A button in the toolbar for the file jobs that are running or have ended
- File jobs in a list, with progress, time left, pausing, stopping, skipping and trying again
- Questions when a name is taken: merge, replace, keep both, rename, skip, for one or all
- Copy to, move to, duplicate, make a link, new window, full screen
- Undo for copying, moving, renaming, new items, permissions and the Trash
- Names and roles for screen readers
- A log for bug reports, without names of files
- "Folders" in the sidebar: a tree of folders that follows the one you are in. It is folded away at first
- "Connect to a server…" in the sidebar, for `sftp://`, `smb://` and the other addresses that the desktop (GVfs) knows. Platter asks before it trusts a server it has not seen before
- Encrypted drives (LUKS, BitLocker): a click asks for the password or a key file. They are locked again when they are unmounted
- Files that are copied or cut in Platter can be pasted as files in other programs, and the other way round. What was cut elsewhere is moved
- Files can be dragged out of Platter into other programs, and from them into Platter. They only ever get a copy; the originals stay
- "Begin with" in the settings: a new window and a new tab show the overview or Home
- "App icon in the colours of the desktop" in the settings. It is off at first
- The owner of a file or folder can be changed, in its properties under "Permissions". The system asks for the password each time
- When files that were hard-linked to each other become separate copies, Platter says so
- Opening a place that a window already shows brings that window to the front. On Wayland the desktop has to allow it, which it does from a menu but not from a terminal. `--new-window` opens another one
- The `.deb`, the `.rpm` and the Arch package bring `udisks2` along, which mounts and ejects drives

### Fixed

- When the sidebar was scrolled, its lines went through the title bar and the round corner of the window. "Overview" stays at the top now, and the rest scrolls below it
- The scroll bar of the sidebar was under the edge that changes its width, so pulling one could move the other
- In a narrow or enlarged sidebar, the free space left no room for the names of the drives
- Files let go over another window that covered Platter went into the folder below it (X11)
- If other programs had used up the system's notices of changes when Platter started, it never asked for them again
- "Stop" at the end of a move to another drive, while the copy is compared, left both the copy and the original. The copy goes again now, unless something was done to it or it has replaced something
- If Platter was killed in the wrong moment, an empty hidden file could stay for ever
- Choosing a file named like `*` in a RAR archive unpacked all of it out of sight. A 7-Zip that knows RAR is asked first for such names
- New sizes of files on network drives did not show in folders with more than 5,000 items. The limit is 200,000 now
- Small notes in the Trash without an item, left when Platter was killed, are removed at the next start
- While RAR and other archives were unpacked with another program, large files that were written elsewhere on the same drive could make Platter say that the archive was suspiciously large
- A drag to another program that was given up with Escape could leave the mark for dropping in its window (X11)
- Files dragged from another program into the window did nothing (Wayland)
- After files had been copied in Platter and then others in another program, pasting in Platter could still give the first ones (Wayland)
- If no window can be opened, the message says where the reason is written down
- When a job ended, the new files were selected even if you had clicked on something else since. The next key was then for the wrong file. The same happened when a click on another file ended the typing of a name
- A click, or files let go on a folder, could be for the wrong item if the folder was read again at that very moment. In the sidebar too
- "Copy to…", "Move to…" and "Extract to…" did not notice a key that was pressed while the folder was still being read

Found and fixed while preparing this version:

- "Replace" could move the folder that held the moved item into the Trash
- Moving to another drive could delete files that were added to the folder meanwhile
- A read error could leave a cut-off file under its real name
- Names that are not valid UTF-8 were damaged by renaming
- A damaged picture could end the whole app
- Escape while renaming kept the new name
- The view stopped updating when the system had no change notifications left
- A window opened with "Open as root" looked like another program: it only knew light or dark. It has the theme, icons, sizes and dates of the window it was opened from now, and follows when they change
- When work ended or asked something while a name was typed in the list, half of the name was used, and the Enter after it answered the question, unread
- After "New folder" on a slow drive, the name could not be typed
- An archive that unpacks to far more than its own size could fill the drive without a question

Found by an independent check of the first state of 0.1.0, and fixed:

- "Empty Trash" in the sidebar deleted what was in the open folder instead
- Deleting for good, "Replace" and Undo could hit another item that had come to the same name in the meantime
- Moving to another drive could remove an original although its copy was gone or changed, or the original had been edited
- Cleaning up after errors and at the start could remove files of others with a name like that of an unfinished copy
- "Restore" could be led to another folder by a link
- On drives that cannot rename without replacing, a file made at the same moment could be replaced
- `install.sh` replaced and removed files that were not its own, and changed menu entries of others
- Write errors after unpacking, a merged folder that stayed, and permissions that could not be copied were not said
- When names were swapped and something went wrong, a file could stay hidden
- A folder that was merged into another one did not come back with Undo
- Properties, links and closing the window could wait for a drive that no longer answers
- On FAT and exFAT, changing only capital letters in a name did nothing

Found by a second independent check, in the program with the corrections above, and fixed:

- "Empty Trash" deleted the files in another folder if the Trash folder was a link to it
- Deleting a file in a folder that only looked like a Trash also deleted the note about another item
- Stopping a copy, or the next start after a crash, removed what another program had put into the unfinished folder
- Moving to another drive trusted the size and date of a copy. If another program had changed it while it was made, the good original was deleted
- Something that came to the place of an item at the very last moment before it was deleted for good was deleted instead
- On drives that can only rename by copying, a change made meanwhile was lost, and the new file could be opened to others for a moment or for good
- `install.sh` replaced and removed files of others that had the names of its own lists
- "Empty Trash" left one of two items behind if both were names of the same file
- After a question, in the list of jobs and with "Try again", another item with the same name could be moved
- `install.sh` stopped half-way if a program such as `find` was missing, and blamed a full drive

Found later by tests, and fixed:

- If a second Platter was started in the very moment in which a job began, it could throw away the note about that job. After a crash, an unfinished copy or an item with a hidden name could then stay behind
- While a file with rights for certain users (an access list) was copied, its own group could read the copy for a moment, although the list kept it out
- What another program put into a folder, or changed in it, while the folder was being deleted for good was deleted too. It is kept now, and that is said
- On servers, a change to a copy right after it was compared went unnoticed if size and date stayed the same, and the original was removed

Found when the owner tried it on a real desktop, and fixed:

- With a slow stick, the bar was full long before the copy was on it. It now goes along with what the drive has written
- The list of file jobs stayed in the way after a click on the files
- A right-click on the empty part of the sidebar opened the menu of the window
- When a drive was pulled out during a copy, the message was that the original no longer exists

### Changed

- Enter confirms "Delete for good" after Shift+Delete. Emptying the Trash still takes a click
- "Open with" shows the programs that are most likely wanted first: the usual one, those you have chosen before, then those made for this kind of file

- Moving to another drive reads everything again and compares it before an original goes. The list of jobs shows this as "Comparing the copies with the originals". With large files it takes noticeably longer than before
- A file that another program has open for writing is not moved to another drive any more: the copy is made, and the original stays
- What somebody else has put into an unfinished copy is kept with "(left over)" in its name
- Files with several names (hard links) keep them when they are copied or moved together, where the drive can do that
- The copy of a file that another program was writing to is called "… (incomplete)". So is what comes out of a `.tar` file that was cut off
- If anything has changed while a folder is moved to another drive, all of the original stays, and you can try again
- "Empty the Trash?" shows the names, and Undo leaves alone what is no longer the same item
- "Open as root" asks for the password with one sentence instead of a long command line. This needs the `.deb`, the `.rpm` or the package for Arch; everywhere else the question stays as it was

Known for a while, and fixed:

- Only one of two `install.sh` that run at the same time works on the files; the other one waits
- On network drives, a new size of a file was only shown after F5
- A compressed TAR archive without the empty blocks at its end was called incomplete
- Taking single files out of a RAR archive with `unrar` unpacked all of it first
- Undo of a move to another drive waited for the drive after every single item
- Old notes in the Trash without an item stayed for ever
- Screen readers read the picture in front of the names of menus, did not say which entries are ticked, and did not know the new names in "Rename many"
