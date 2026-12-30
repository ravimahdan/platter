# Security

## Report a problem

Please do not open a public issue. Use **Security → Report a vulnerability** on the page of this repository, which only the maintainers can read. Describe what an attacker can do, how to repeat it, and the version (`platter --version`).

You get an answer as soon as the maintainers have seen it. This is a project of volunteers, so no fixed time is promised. You will be named in the notes of the fixed version, if you like.

## Which versions get fixes

Only the newest one.

## What counts

Platter opens files that others have made. It is a problem if one of these can do more than be shown wrongly:

* an archive that writes outside the folder it is unpacked into, or fills the drive without asking,
* a picture, document, font, icon theme or `.desktop` file that makes Platter crash or run something,
* the name of a file that ends up as a command,
* a drive whose Trash folder leads somewhere else, or a program without special rights that makes Platter delete what it was not told to,
* a password for an archive that others on the computer can read, or that is stored or logged.

## What it relies on

* **It runs with the rights of the user** and has no part that runs as root by itself. "Open as root" starts a second Platter through `pkexec`, which asks for the password of an administrator first. All of that window then runs as root, also the reading of pictures and archives, so use it only for what needs it.
* **The question for the password** comes with the `.deb`, the `.rpm` and the package for Arch, as a policy for polkit in `/usr/share/polkit-1/actions`. It is for `/usr/bin/platter` only, and the password is asked for every time: it is never kept for some minutes (`auth_admin`, not `auth_admin_keep`), because any other program could use that time to start a file manager with all rights. The policy lets that window onto your screen (`allow_gui`). Without it, `pkexec` asks with its own words and shows the whole command line.
* **It never uses the network by itself.** If you connect to a server, the desktop (GVfs) does that. The password is handed to `gio` through a pipe, is not kept, and does not appear in the log or in the list of processes. A server that is not known yet is trusted only after you have said so.
* **Other programs** are started without a shell, with file names as separate arguments. The exception are commands you write yourself for the right-click menu: file names are put into them as quoted words.
* **PDF, Office documents, video and RAR** are read by other programs (`pdftoppm`, LibreOffice, `ffmpeg`, `7z`, `unrar`). Faults in those are faults of those programs. Keep them up to date.
* **Deleted for good is not wiped.** The contents may still be found on the drive with special tools.

[docs/DATA_SAFETY_REPORT.md](docs/DATA_SAFETY_REPORT.md) shows what has been tested.
