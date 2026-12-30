# Roadmap

What may come, roughly in this order. There are no dates. Safety of files comes before everything here.

## Before version 1.0

* More people using it, on more desktops. See the open fields in the [compatibility matrix](docs/COMPATIBILITY_MATRIX.md): Wayland on GNOME and KDE Plasma, ARM computers, very large drives.
* Texts that can be translated, see [docs/TRANSLATING.md](docs/TRANSLATING.md).
* Copying files so that other programs can paste them as files, and dragging them there.
* Taking single files out of an archive.

## Later

* A list of folders that were used lately.
* Unlocking encrypted drives.
* Addresses such as `smb://` and `sftp://`, through the desktop's own services.
* Being found as `org.freedesktop.FileManager1`, so that "Show in folder" in other apps opens Platter. Only if the user asks for it, as only one program can have that name.
* Changing the owner of files.
* Tags, and searching by contents, size and date.
* Comparing two folders.
* Volumes of archives that are split into several files.

## Decided against

* **Plugins.** They would run with all rights on all files. The right-click menu can start any program instead.
* **Collecting usage data.** Not even if asked for.
* **Replacing the usual file manager by itself.** [INSTALL.md](INSTALL.md) shows how you can.
* **An updater of its own.** That is what packages are for.
