# Installing Platter

> **0.1.0-rc.2 is a test version, before 0.1.0.** It is not approved for daily use: try it only on files that you have a second copy of. If you have a Platter with the number 0.1.0 from before, remove it first; your system takes that one for the newer of the two. [Which packages are which](docs/RELEASE_READINESS.md#packages)

Nothing has to be built. Download the file for your system and `SHA256SUMS` from the [Releases page](https://github.com/ravimahdan/platter/releases). Then check that it arrived intact:

```sh
sha256sum --check --ignore-missing SHA256SUMS
```

| System | File |
|---|---|
| Debian 12+, Ubuntu 22.04+, Linux Mint 21+, Pop!_OS, Zorin OS | `platter_0.1.0-rc.2_amd64.deb` |
| Fedora, openSUSE, Rocky Linux, AlmaLinux, RHEL 8+ | `platter-0.1.0-rc.2-1.x86_64.rpm` |
| Arch Linux, Manjaro, EndeavourOS | build with the `PKGBUILD` |
| Any of them, without installing | `Platter-0.1.0-rc.2-x86_64.AppImage` |
| Any of them, for you only | `platter-0.1.0-rc.2-linux-x86_64.tar.gz` |

Which of these have really been tried is in the [compatibility matrix](docs/COMPATIBILITY_MATRIX.md). Platter is not in the package sources of any distribution, on Flathub or in the AUR.

## Debian, Ubuntu, Linux Mint, Pop!_OS, Zorin OS

```sh
sudo apt install ./platter_0.1.0-rc.2_amd64.deb
```

* **Upgrade:** the same command with the newer file.
* **Uninstall:** `sudo apt remove platter`

## Fedora, Rocky Linux, AlmaLinux

```sh
sudo dnf install ./platter-0.1.0-rc.2-1.x86_64.rpm
```

* **Upgrade:** the same command with the newer file.
* **Uninstall:** `sudo dnf remove platter`

The packages are not signed. Newer versions of `rpm` therefore refuse `rpm -U`; `dnf` accepts a local file.

## openSUSE

```sh
sudo zypper install --allow-unsigned-rpm ./platter-0.1.0-rc.2-1.x86_64.rpm
```

* **Upgrade:** the same command with the newer file.
* **Uninstall:** `sudo zypper remove platter`

## Arch Linux, Manjaro, EndeavourOS

Put `PKGBUILD` and `platter-0.1.0-rc.2.tar.gz` into an empty folder, then:

```sh
makepkg --syncdeps --install
```

* **Upgrade:** the same with the newer files.
* **Uninstall:** `sudo pacman -R platter`

## What these three add for "Open as root"

The `.deb`, the `.rpm` and the package for Arch put a small file into `/usr/share/polkit-1/actions`. With it, the question for the password is one sentence. It goes away with the package. "Open as root" needs `pkexec`, which most desktops have.

The AppImage, the `.tar.gz` and the Flatpak cannot bring such a file, as it only counts for a program in `/usr/bin`. There, the question shows the whole command line.

## AppImage

```sh
chmod +x Platter-0.1.0-rc.2-x86_64.AppImage
./Platter-0.1.0-rc.2-x86_64.AppImage
```

It needs nothing installed besides the graphics driver, and `udisks2` to mount and eject drives, which nearly every desktop has. Where FUSE is missing, start it with `--appimage-extract-and-run`. To upgrade, replace the file. To uninstall, delete it.

## For you only, without root

```sh
tar -xzf platter-0.1.0-rc.2-linux-x86_64.tar.gz
cd platter-0.1.0-rc.2-linux-x86_64
./install.sh
```

This copies it to `~/.local` and adds it to the applications menu. `./install.sh --help` shows how to choose another place.

It needs the usual small programs (`sh`, `sed`, `grep`, `find`, `sha256sum` and those of coreutils). If one is missing, it says which, and changes nothing.

It writes down what it has installed, in `share/doc/platter/installed-files`. A file with the same name that is not from Platter stops it before anything is changed. That holds for this list too: one that the script has not written itself is never replaced or removed. A file of Platter that you have changed is kept as `NAME.platter-saved` when you upgrade, and left where it is when you uninstall.

* **Upgrade:** the same with the newer file.
* **Uninstall:** `./install.sh --uninstall`

## Flatpak

```sh
flatpak install --user --bundle platter-0.1.0-rc.2-x86_64.flatpak
flatpak run io.github.ravimahdan.Platter
```

A file manager in a sandbox can do less: it cannot mount or eject drives, and does not find your other apps. Use one of the packages above if you can. [packaging/flatpak](packaging/flatpak/README.md) has the details.

* **Upgrade:** the same with the newer file.
* **Uninstall:** `flatpak uninstall --user io.github.ravimahdan.Platter`

## Your settings

No package touches them, neither when upgrading nor when uninstalling. To remove them as well, delete these folders:

```
~/.config/platter
~/.local/state/platter
~/.cache/platter
```

If you had turned on "App icon in the colours of the desktop", turn it off before you uninstall, or delete the files with the name of Platter in `~/.icons/hicolor`.

Your bookmarks (`~/.config/gtk-3.0/bookmarks`), your Trash and `~/.cache/thumbnails` belong to all file managers. Leave them alone.

## Make it the usual file manager

First note which one it is now, so that you can go back:

```sh
xdg-mime query default inode/directory
```

It answers with a name such as `nemo.desktop` or `org.gnome.Nautilus.desktop`. Then find the name of Platter's file and set it:

```sh
ls /usr/share/applications ~/.local/share/applications | grep Platter.desktop
xdg-mime default NAME.Platter.desktop inode/directory
```

To go back, run `xdg-mime default` again with the first name.

The icons on the desktop, and "Show in folder" in some apps, are done by your desktop's own file manager. That stays as it is.
