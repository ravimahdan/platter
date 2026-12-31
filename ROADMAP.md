# Roadmap

What may come, roughly in this order. There are no dates. Safety of files comes before everything here.

## Before the first beta is passed on

* An independent check of the last corrections. They have only been tested by the one who made them.
  They should also say whether [what can still cost a file](docs/KNOWN_ISSUES.md#what-can-still-cost-a-file) is small enough.
* Moving and renaming on a real NFS and SMB share.
* [MANUAL_TESTING.md](docs/MANUAL_TESTING.md) on a real desktop, first of all real USB sticks, large copies and the Trash.

## Before version 1.0

* More people using it, on more desktops. See the open fields in the [compatibility matrix](docs/COMPATIBILITY_MATRIX.md): a real session with Wayland on GNOME and KDE Plasma, ARM computers, very large drives.
* A screen reader, with a person who uses one.
* 95 % coverage of the work on files.
* Texts that can be translated, see [docs/TRANSLATING.md](docs/TRANSLATING.md).

## Later

* A list of folders that were used lately.
* On Wayland: dragging files out of the window with a finger on a touch screen.
* Unlocking drives of VeraCrypt.
* Finding servers in the network by itself, so that nobody has to know the address.
* Being found as `org.freedesktop.FileManager1`, so that "Show in folder" in other apps opens Platter. Only if the user asks for it, as only one program can have that name.
* Tags, and searching by contents, size and date.
* Comparing two folders.
* Volumes of archives that are split into several files.

## Decided against

* **Plugins.** They would run with all rights on all files. The right-click menu can start any program instead.
* **Collecting usage data.** Not even if asked for.
* **Replacing the usual file manager by itself.** [INSTALL.md](INSTALL.md) shows how you can.
* **An updater of its own.** That is what packages are for.
