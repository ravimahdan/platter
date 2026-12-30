# Changelog

What changed for users. The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and versions follow [Semantic Versioning](https://semver.org).

## [Unreleased]

The first version, 0.1.0, is being prepared.

### Added

- Overview of all drives with size, used and free space; mounting, unmounting, ejecting
- Map and list of what is using the space
- List, icons and columns; tabs; two folders side by side; preview and quick look
- Making and unpacking archives, also with a password
- File jobs in a list, with progress, time left, pausing, stopping, skipping and trying again
- Questions when a name is taken: merge, replace, keep both, rename, skip, for one or all
- Copy to, move to, duplicate, make a link, new window, full screen
- Undo for copying, moving, renaming, new items, permissions and the Trash
- Names and roles for screen readers
- A log for bug reports, without names of files

### Fixed

Found and fixed while preparing this version:

- "Replace" could move the folder that held the moved item into the Trash
- Moving to another drive could delete files that were added to the folder meanwhile
- A read error could leave a cut-off file under its real name
- Names that are not valid UTF-8 were damaged by renaming
- A damaged picture could end the whole app
- Escape while renaming kept the new name
- The view stopped updating when the system had no change notifications left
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

### Changed

- Moving to another drive reads everything again and compares it before an original goes. The list of jobs shows this as "Comparing the copies with the originals". With large files it takes noticeably longer than before
- A file that another program has open for writing is not moved to another drive any more: the copy is made, and the original stays
- What somebody else has put into an unfinished copy is kept with "(left over)" in its name
- Files with several names (hard links) keep them when they are copied or moved together, where the drive can do that
- The copy of a file that another program was writing to is called "… (incomplete)". So is what comes out of a `.tar` file that was cut off
- If anything has changed while a folder is moved to another drive, all of the original stays, and you can try again
- "Empty the Trash?" shows the names, and Undo leaves alone what is no longer the same item
- "Open as root" asks for the password with one sentence instead of a long command line. This needs the `.deb`, the `.rpm` or the package for Arch; everywhere else the question stays as it was
