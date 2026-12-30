# Getting help

* **How do I …?** Press F1 in the app for all keys. [README.md](README.md) and [INSTALL.md](INSTALL.md) cover the rest.
* **It does not work.** Look into [docs/KNOWN_ISSUES.md](docs/KNOWN_ISSUES.md) first, then open a bug report.

## What to send

1. The version: `platter --version`
2. Your distribution and desktop, and whether it runs on X11 or Wayland: `echo $XDG_CURRENT_DESKTOP $XDG_SESSION_TYPE`
3. How you installed it (`.deb`, `.rpm`, AppImage, …)
4. What you did, what you expected, and what happened
5. The end of the log: `tail -n 50 ~/.local/state/platter/log`

The log holds no names of your files. Only if you start it with `PLATTER_LOG=debug`, it does. Look through it before you send such a one.

## If files are missing

1. Look into the Trash: replaced files are there, too.
2. Press Ctrl+Z if Platter is still open.
3. Look for names that end in `(incomplete)`, or start with `.platter-` and end with `.part`. These are parts of a copy that was cut short.
4. Then report it, and say in the title that files were lost.

This is a project of volunteers. There is no guaranteed answer.
