# What was missing

Compared with what people expect of a file manager on Linux (Nautilus, Nemo, Dolphin, Thunar) and with the list in the request for this work. State: 30 December 2026.

**All P0 features are there now.** What is still missing is on the [roadmap](../ROADMAP.md).

## Added

| Feature | Why | How | Files | New libraries | Tests | Limits |
|---|---|---|---|---|---|---|
| Making and unpacking archives (P0) | The most missed basic; people had to install another program | In the program, as a job like any other. Into a private new folder first, then one rename. Asks before it fills the drive | `core/archive/*` | `zip`, `sevenz-rust2`, `tar`, `flate2`, `zstd`, `bzip2`, `lzma-rust2` | `archives.rs`, `edges.rs`, `properties.rs` | [K02–K05](KNOWN_ISSUES.md) |
| List of jobs: queue, pause, stop, skip, try again (P0) | Two copies at once could not be told apart or stopped | Up to three at once; two in the same folder one after the other | `core/jobs.rs`, `ui/jobs.rs` | none | `jobs.rs`, `ui::work_can_be_paused_and_stopped` | |
| A question for each name that is taken (P0) | One answer counted for everything | Shows both files; "for all" counts for the same sort only | `core/ops/transfer.rs`, `ui/dialogs.rs` | none | `safety::every_answer_does_what_it_says` | |
| Merging folders (P0) | "Replace" was the only way | File by file, each with its own question | `core/ops/transfer.rs` | none | `safety::an_answer_for_all_counts_only_for_the_same_sort` | |
| Stopping a deletion, with progress (P0) | A wrong large one could not be stopped | As a job | `core/ops/erase.rs` | none | `edges::stopped_before_it_begins` | What is gone is gone |
| Protection of home and system folders (P0) | One wrong key could cost everything | Refused before it starts | `core/ops/guard.rs` | none | `safety::f05_home_and_system_folders_stay` | |
| Log (P0) | Nobody could say what had gone wrong | A file of at most 1 MB, without names of files | `core/log.rs` | none | `log::stamps` | |
| Copy to…, Move to… (P1) | Without a second tab | A window to choose a folder | `ui/chooser.rs` | none | `ui::copies_to_a_chosen_folder_and_by_dragging` | |
| Duplicate, make a link (P1) | Usual in others | Free name, never replaces | `core/ops/mod.rs` | none | `ui::duplicates_links_and_bookmarks` | |
| New window, full screen, Alt+Home (P1) | Usual keys | | `ui/run.rs` | none | `apps::a_new_window_starts_the_appimage` | |
| Warning when the ending of a name changes (P1) | An easy mistake | Only for endings that mean something | `ui/dialogs.rs` | none | `dialogs::asks_only_about_real_endings` | |
| Screen readers (P1) | The app was silent for them | Names and roles through AccessKit | `ui/theme.rs` | none | `ui::everything_has_a_name_for_screen_readers` | Not yet tried with Orca |
| Following folders without inotify (P1) | Stopped without a word when the system had none left, and on network drives | Looks every 2 seconds | `core/watch.rs` | none | `watch::reports_changes` | [K06](KNOWN_ISSUES.md) |

## Still missing

| Feature | Priority | Why not yet |
|---|---|---|
| Copying files so that other programs get files | P1 | The window library offers only text for the clipboard. It needs own code for X11 and Wayland |
| Taking single files out of an archive | P1 | Needs a view into archives like into folders |
| Translations | P1 | Touches every view; see [TRANSLATING.md](TRANSLATING.md) |
| Recent folders | P2 | |
| Unlocking encrypted drives | P2 | A password for a drive needs great care; `udisks2` can do it |
| Network addresses such as `smb://` | P2 | Through GVfs or KIO, two different ways |
| Being called by "Show in folder" (`org.freedesktop.FileManager1`) | P2 | Would take the place of the usual file manager |
| Changing the owner | P2 | Needs the rights of root |
| Searching by contents, date, size; tags; comparing folders | P2 | |
| Archives in several volumes | P2 | |
| Plugins | none | Decided against, see the [roadmap](../ROADMAP.md) |
