# What Platter can do

Every feature, where it is in the code, and since when. It is the list to check against after a change: nothing on it may get lost. How they are tested is in [TEST_CASES.md](TEST_CASES.md).

**P0** must work, or files are in danger. **P1** is needed every day. **P2** is an extra. "Before" was there when the work for others began on 30 December 2026; "new" was added by it.

## P0: files

| Feature | How to reach it | Code | |
|---|---|---|---|
| Copy, cut, paste | Ctrl+C, Ctrl+X, Ctrl+V | `core/ops/transfer.rs` | before, made safe |
| Copy and paste files between programs | Ctrl+C, Ctrl+X, Ctrl+V | `ui/clipboard.rs` | new |
| Drag files into other programs, as a copy | pointer | `ui/dragout.rs`, `ui/wayland.rs` | new |
| Copy to…, Move to… | right-click | `ui/chooser.rs` | new |
| Drag onto a folder, a tab, the path or the sidebar | pointer | `ui/files.rs` | before |
| A name that is taken: merge, replace, keep both, rename, skip, for all | asked | `core/ops/transfer.rs` | before, now for each item |
| New folder | Ctrl+Shift+N | `core/ops/names.rs` | before |
| New file, from templates and blank Office files | right-click → New file | `core/newfile.rs` | before |
| Rename one, or many with a pattern | F2 | `core/rename.rs` | before |
| Trash, restore, empty | Delete, the Trash in the sidebar | `core/trash.rs` | before |
| Delete for good | Shift+Delete | `core/ops/erase.rs` | before, can now be stopped |
| Undo | Ctrl+Z | `core/ops/mod.rs` | before |
| Make archives: ZIP, 7z, TAR, TAR with gz, xz, zst, bz2, with password and strength | right-click → Compress | `core/archive/pack.rs` | new |
| Unpack them, and RAR and others with an installed program | right-click → Extract | `core/archive/unpack.rs` | new |
| Take single files and folders out of an archive | Space on the archive, choose, "Extract here"; or right-click → Extract → Only some files… | `core/archive/unpack.rs`, `ui/quick.rs` | new |
| List of jobs with progress, time left, pause, stop, skip, try again | Ctrl+J | `core/jobs.rs`, `ui/jobs.rs` | new |
| Clean up after a crash | at the start | `core/unfinished.rs` | before |

## P1: every day

| Feature | How to reach it | Code | |
|---|---|---|---|
| Overview of all drives, with size, used and free | at the start, "Overview" in the sidebar | `ui/overview.rs`, `core/drives.rs` | before |
| Mount, unmount, eject | on the drive | `core/drives.rs` | before |
| Unlock an encrypted drive with a password or a key file | a click on it | `core/drives.rs`, `ui/unlock.rs` | new |
| What is using the space: map, list, types | Ctrl+U | `core/scan.rs`, `ui/space.rs` | before |
| List, icons, columns | Ctrl+1, 2, 3 | `ui/files.rs` | before |
| Compact, tiles | Ctrl+4, 5 | `ui/files.rs` | new |
| A view, order and size of icons for each folder | by itself; "Make this the usual view" and "Back to the usual view" in the menus; Ctrl+, → Files | `core/views.rs`, `ui/loading.rs` | new |
| Tree of folders | "Folders" in the sidebar | `ui/sidebar.rs` | new |
| Connect to a server | "Network" in the sidebar, or its address | `core/servers.rs`, `ui/connect.rs` | new |
| One window for each place | by itself, on X11 | `core/single.rs` | new |
| Tabs, two sides, new window, full screen | Ctrl+T, F3, Ctrl+N, F11 | `ui/tab.rs` | before; the last two new |
| Columns of your choice | right-click on the headings | `ui/files.rs` | before |
| Folder zoom and app zoom | Ctrl+wheel, Ctrl+Alt+wheel | `ui/keys.rs` | before |
| Filter and search | type, Enter | `core/search.rs` | before |
| Recent files, shared with other programs | "Recent" in the sidebar | `core/recent.rs` | new |
| Quick look and preview | Space, Ctrl+I | `ui/quick.rs`, `ui/preview.rs` | before |
| Thumbnails, shared with other programs | by themselves | `core/thumbs.rs` | before |
| Open, Open with, usual app | Enter, right-click | `core/apps.rs` | before |
| Open terminal here, Open as root | right-click | `core/apps.rs` | before |
| Properties and permissions | Alt+Enter | `ui/props.rs`, `core/perms.rs` | before |
| Changing the owner, with the password | Properties, "Permissions" | `core/perms.rs`, `core/users.rs` | new |
| Duplicate, make a link | right-click | `core/ops` | new |
| Bookmarks and Pinned in the sidebar | drag, right-click | `core/bookmarks.rs` | before |
| Follows changes by other programs | by itself | `core/watch.rs` | before, now also without inotify |
| Settings, themes, accent colours, dates | Ctrl+, | `ui/settings.rs` | before |
| Begin with the overview or Home | Ctrl+, → Files | `ui/settings.rs` | new |
| App icon in the colours of the desktop | Ctrl+, → Appearance | `core/appicon.rs` | new |
| Names for screen readers, menu key | Tab, menu key | `ui/theme.rs` | new |
| Log for bug reports | `~/.local/state/platter/log` | `core/log.rs` | new |

## P2: extras

| Feature | How to reach it | Code | |
|---|---|---|---|
| Own entries in the right-click menu, and actions of Nemo | right-click → Add to this menu… | `core/actions.rs` | before |
| Icons and colours for single folders | Properties | `core/custom_icon.rs`, `core/tint.rs` | before |
| Own title bar with round corners | Settings | `ui/frame.rs` | before |
