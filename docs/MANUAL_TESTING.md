# Testing by hand

What automatic tests cannot judge. For somebody with a real desktop and half an hour. Write the version, distribution, desktop, and X11 or Wayland beside the results.

**Use files you can lose.** This makes a folder with some:

```sh
mkdir -p ~/platter-try && cd ~/platter-try
cp -r /usr/share/doc/bash docs; cp /usr/share/pixmaps/*.png . 2>/dev/null; seq 1000000 > long.txt
```

| ID | Do | It should |
|---|---|---|
| M01 | Start it from the applications menu | appear in under a second, with the icon in the panel |
| M02 | Move it, resize it at each edge, maximise, half of the screen, full screen (F11) | behave like other windows; round corners without dark edges |
| M03 | Look at the overview | show each drive once, with sizes as in the desktop's disk tool |
| M04 | Put in a USB stick, open it, copy something to it, eject | show up by itself; eject says when it can be pulled out |
| M05 | Pull out a stick while copying to it (one without anything important) | say what failed, and stay usable |
| M06 | Copy a file of 1 GB or more, pause, go on, stop | show a believable time; leave nothing after stopping |
| M07 | Copy something onto itself, and answer each choice once | do what the choice says |
| M08 | Delete, look in the Trash of the usual file manager, restore there | show the same in both |
| M09 | Compress with a password; open it with the usual archive program | open with that password |
| M10 | Space on a picture, a PDF, a film, a song | show or play it, without a delay you notice |
| M11 | Double-click a document, "Open with", "Open terminal here", "Open as root" | start the right program; the password question looks like the system's |
| M12 | Drag a file from Platter to the desktop, and from the desktop into Platter | the second copies it; the first is not possible yet ([K01](KNOWN_ISSUES.md)) |
| M13 | Change the colours, the icon theme, and light or dark in the desktop | follow within a moment |
| M14 | Move the window to a screen with another scale | stay sharp, with the right size |
| M15 | Suspend the computer while a network folder is open, wake it up | stay usable |
| M16 | Turn on Orca, go through the toolbar and a list with the keyboard | say every control and file name |
| M17 | Leave it open for a day | use no processor time at rest, and no more memory than before |
| M18 | "Open as root" with Platter from the `.deb` or `.rpm`, once on X11 and once on Wayland. Close the window, and do it again at once | ask with "Administrator rights are needed to open this folder in Platter", without a command line; open the folder; ask for the password again the second time |

Remove the folder afterwards, and empty only its items from the Trash.

## Done so far

Nobody has gone through this list yet, so **every item is open**. The owner has used the app during development, on Linux Mint with Cinnamon and X11, and five rounds of their remarks are built in. That is not the same as this list.
