# How Platter is built

For people who want to change the code. How to build, test and debug it is in [DEVELOPING.md](DEVELOPING.md).

Platter is one Rust crate with a library (`src/lib.rs`) and a small program (`src/main.rs`). The library has two halves:

| Folder | Holds | May use |
|---|---|---|
| `src/core` | Everything that touches the system: reading folders, copying, drives, archives, settings | No window code at all, so all of it can be tested without a screen |
| `src/ui` | The window, drawn with [egui](https://github.com/emilk/egui) through OpenGL | `core` |

Nothing in `core` may depend on `ui`.

## Three rules that hold everywhere

1. **The window's thread never waits for a drive.** Anything that can take long runs in a thread of its own and answers with a message. A drive that hangs costs that one thread.
2. **Nothing the user has is ever overwritten.** "Replace" moves the old item to the Trash. A copy has a temporary name until it is complete.
3. **A failure is said, in words.** What it concerns, why, and what it means for the files.

## Where things are

```
src/main.rs            reads the command line and the settings, opens the window
src/args.rs            the command line
src/core/
  listing.rs           reading and sorting a folder
  watch.rs             notices when a folder changes
  drives.rs            drives, partitions, mounting, ejecting
  ops/                 work on files
    mod.rs             the list of operations (Op), their result (Outcome), undo
    transfer.rs        copying and moving, and all that can get in the way
    copy.rs            one item with everything in it
    erase.rs           deleting for good
    names.rs           renaming, free names, new files and folders
    originals.rs       the end of a move to another drive: compare, then the originals go
    guard.rs           places that must not be moved or deleted
    progress.rs        how far it is, pausing, stopping, questions
  jobs.rs              which operations run, wait or have ended
  archive/             making (pack.rs), unpacking (unpack.rs), looking inside (list.rs)
  trash.rs             the Trash, as freedesktop.org describes it
  recent.rs            the recent files, in the list that the desktop's programs share
  identity.rs          which item a name stands for, to notice if it is another one
  aside.rs             taking away one certain item, and keeping others from writing to a file
  reach.rs             going to a folder step by step, never through a link
  unfinished.rs        notes about work in progress, to put right what a crash left
  files.rs, config.rs  our own files, written whole or not at all
  views.rs             how single folders are shown, if not in the usual way
  servers.rs           connecting to servers, through GVfs
  single.rs            asks an open window to come to the front
  proc.rs, apps.rs     other programs, always without a shell
  thumbs.rs, pages.rs, media.rs, textfile.rs      previews
  desktop.rs, icontheme.rs, tint.rs, themes.rs    how it looks
  looks.rs             tells a window as root how to look like the one it came from
  sync.rs              threads and locks that survive a failure
  log.rs               the log, without names of files
src/ui/
  mod.rs               the App, its messages (Msg) and actions (Action), each frame
  run.rs               carries out every Action
  messages.rs          takes in every Msg
  loading.rs           going somewhere and reading what is there
  jobs.rs, changes.rs  starting work on files, and how it ended
  dialogs.rs, chooser.rs, props.rs, settings.rs   windows inside the window
  files.rs, overview.rs, space.rs, sidebar.rs, chrome.rs   the parts of the main window
  quick.rs, preview.rs quick look and the preview beside the list
  connect.rs           the questions for a server
  unlock.rs            the password or key file for an encrypted drive
  clipboard.rs         files on the clipboard, to and from other programs
  dragout.rs           files dragged into other programs
  wayland.rs           what the window library cannot do on Wayland: files that are dragged, the clipboard, coming to the front
  keys.rs, menus.rs    keyboard and right mouse button
  frame.rs             our own title bar, round corners and shadow
  theme.rs             colours, fonts, small painting helpers
tests/                 see TEST_PLAN.md
examples/              a window with made-up drives, for the pictures in the documents
packaging/, scripts/   packages, see RELEASING.md
```

Every file starts with a comment that says what it is for. `cargo doc --open` shows them together.

## Starting

`main` does only what the window needs at once, so that it appears quickly:

1. `args::read` looks at the command line.
2. `log::start` opens the log, and also writes down where a panic happened.
3. `Config::load` reads the settings. A damaged file is kept under another name and said later.
4. `ui::App::new` starts the threads: drives, changes in folders, thumbnails, icons, the desktop's colours, and one that removes unfinished copies of an earlier crash. It waits at most 120 ms for the colours, so that the window does not flash in the wrong ones.
5. The first frame is drawn. Everything else arrives as messages.

`PLATTER_TIMING=1 platter` prints the time until the first frame.

## Each frame

egui draws the whole window again whenever something happened, and not at all when nothing did.

```
threads ──Msg──▶ App::receive        what they found out is stored in App
                      │
keys, pointer ──▶ painting           reads App, changes nothing,
                      │              adds an Action for what was clicked
                      ▼
                 App::run(Action)    the only place where things are started
                      │
                      ▼
                 threads, Jobs
```

* `Msg` (in `ui/mod.rs`) is what a thread sends. `Sender::send` also wakes the window.
* `Action` is what the user wants. Views only push them; `App::run` in `ui/run.rs` carries them out after painting. So a view cannot change the list it is just drawing.
* Answers that may come too late carry a number (`generation`, or an `id`). If it is no longer the current one, the answer is thrown away.

## Work on files

```
Action::Paste … ─▶ App::start ─▶ Jobs::add ─▶ a thread: ops::run(Op, &Progress)
                                     ▲                          │
              the window reads       │                          ├─ asks: Question / Reply
              Progress each frame    └──── Event::Ended ────────┴─ ends: Outcome { errors, undo, … }
```

* `Op` says what to do. `ops::run` does it and returns an `Outcome`: what was made, what went wrong with which item, and an `Undo`.
* `Progress` is shared with the window: counters, and flags to pause, to stop, or to leave out the current file. It is read without locks.
* A question (a name that is taken, a password) blocks only the thread of the job, until the dialog answers it.
* `Jobs` runs up to three at once. Two that touch the same folder run one after the other.
* `ops::run` never panics outward: if something does, the job ends as failed and the window goes on.

**A path is not an item.** Between a question and its answer, or between doing something and undoing it, another program can put something else under the same name. So whatever is about one certain item keeps its `Identity` (drive, number, sort, and when it was made), and looks again right before it deletes, replaces or moves it. If that is no longer the same item, it is left alone, and that is said. `FAT` and `exFAT` make up the numbers of files and forget them again; there the time when it was made counts too. A job that waits, and "Try again", are packed into `Op::Exactly` together with these identities.

**Taking something away** (`aside.rs`). Linux removes names, not items, so looking first and removing then leaves a gap. An item therefore first gets a hidden name in the same folder (`.platter-….part`), which is one step and can be undone. There it is looked at again, and removed only if it is the right one. Otherwise it gets its old name back, or the next free one. Meanwhile a note says what it was called. This closes the gap for everything that uses the old name, but not for somebody who goes for the hidden one ([K40](KNOWN_ISSUES.md#what-can-still-cost-a-file)).

A folder can have a program at work inside it. So before the first item goes, `Eraser` writes down which folders there are, and waits for the next step of the drive's clock. A folder that was not there, or a file that was touched since, is somebody else's, and stays with the folders around it. That needs exact dates, so it is not done on FAT, exFAT, NTFS and servers. A file with a second name in the same folder is touched by our own work; `ours` holds the date it got from that.

**The Trash** (`trash.rs`). `Bin` opens a Trash folder with its `files` and `info` step by step and never through a link, and holds them open. Listing, asking and emptying all go through the same open folders. Two paths to one Trash count once, but two names of one file are two items. `Record` is the note about an item. Only a `Bin` that holds this very item can give it out, so a path that merely ends in `Trash/files` never does.

**Copying one file:** make `.platter-PID-RANDOM.part` next to the goal, which fails if the name is taken, and write down that it is ours → share the data (`FICLONE`), else let the kernel copy it (`copy_file_range`), else read and write → look whether the original has changed meanwhile, and whether all of it arrived → rights, dates, extended attributes → rename without replacing (`RENAME_NOREPLACE`). Where a drive does not know that, the name is taken in another way that fails if it is taken: a second name (`link`), an empty folder, or a new file. If the original has changed, the copy is called "… (incomplete)".

**Moving to another drive:** copy everything → `syncfs`, on a folder that was opened before the first byte was written, as each error is told only once → look at every original and every copy again, and compare them byte for byte. If anything is different, all of it stays → delete exactly those originals that were copied (`originals::give_up`), one by one: hold both files with a lease, so that nobody can write to them unnoticed; put the original aside; look at both once more; remove it; look at the copy a last time. If somebody was at the copy just then, the original is written again from the file that is still open.

Why size and date are not enough: another program can write to the copy while it is made, before we have looked at it for the first time. A lease needs a drive that knows them, and is refused if somebody has the file open for writing. Then the original stays. A program that is being started holds all our open files for a moment, so `Hold::new` waits up to 0.3 s. Servers do not know leases; there only the comparison is left, and another one if the copy was touched since ([K44](KNOWN_ISSUES.md#what-can-still-cost-a-file)).

**Hard links:** the first name of a file is copied, and its other names in the same job become names of that copy, if the drive says exactly what has changed and the copy is still as it was left. Otherwise they are copied one by one.

**Unpacking:** into a new, private folder in the place it goes to. Names that lead out of it are refused. Links are made last, so nothing can be written through one, and only if they point to something inside. Then one rename. What grows far beyond the size of the archive stops and asks, whatever the archive claims. If only some files are wanted, the same happens with these alone, and each is then moved to its place by itself.

**After a crash:** while a copy runs, a note in `~/.local/state/platter/unfinished` says where it is and which item. It is locked as long as Platter is at it, and even before it gets its name (until then it is called `new-…`), so that a second Platter that starts at that moment does not take it for a left one. Next to it are all things that were made in there, each with its identity, size and dates (`unfinished::Copies`). "Stop", an error and the next start remove exactly those that are still like that. If anything else is in there, it stays, and the folder gets a name that can be seen, with "(left over)". Notes of older versions, without such a list, lead to nothing being removed from a folder. That a name looks like one of ours means nothing. When names change places, one item has to step aside under a hidden name; that is written down before, and either finished or taken back at the next start.

## Errors

* `core` returns `Result` with a sentence that can be shown (`ops::explain`, `ops::why`), not error numbers.
* Problems with single items do not stop the rest. They are collected in `Outcome::errors` and shown together.
* A panic ends its thread and not the app: a decoder that fails on a bad picture costs that picture (`sync::shielded`). A failed thread does not poison anything (`sync::lock`).
* The log never holds names of files unless `PLATTER_LOG=debug` was asked for, and never passwords.

## Settings and other files of our own

| Where | What |
|---|---|
| `~/.config/platter/settings` | `key = value` lines. Unknown lines are kept, so an older version does not lose what a newer one wrote |
| `~/.config/platter/actions/` | the user's entries of the right-click menu, in Nemo's format |
| `~/.config/gtk-3.0/bookmarks` | bookmarks, shared with other file managers |
| `~/.local/state/platter/` | the log, and notes about running copies |
| `~/.local/state/platter/views` | a line for each folder that is not shown in the usual way, up to 2000. Only its owner can read it. A window changes only the lines of the folders that were changed in it |
| `~/.cache/platter/office` | pages of Office documents, up to 200 MB |
| `~/.cache/thumbnails` | thumbnails, shared with other file managers |

The `XDG_*` variables are respected. `files::write` writes to a temporary file with a random name, then renames it. To add a setting, give `Config` a field with a default and add it to `parse` and `text`; the test `round_trip` checks both.

## Threads

| Thread | Lives | Does |
|---|---|---|
| main | always | the window |
| `drives` | always | looks at `/sys` and `/proc/self/mountinfo` every 4 seconds, and at once when `drive-events` hears of a change |
| `folder-events` | always | inotify for the folders on the screen |
| `folder-looks` | if needed | looks every 2 seconds where inotify is of no use |
| thumbnails, icons, previews | always, asleep | each takes from a queue; what is no longer visible is dropped |
| `file-job` | as long as the job | work on files, with a large stack for deep folders |
| `list`, `search`, `scan`, `sizes`, … | short | one answer each |

Use `ui::thread` or `sync::spawn` to start one. If the system has no room for another thread, they write it to the log and return `false` instead of panicking.

## Unsafe code

There is little of it, each place with a `SAFETY` comment: the C library for local time, for the clock of the user's language and for the names of owners; `pre_exec` for child processes; and OpenGL for the round corners and the shadow.
