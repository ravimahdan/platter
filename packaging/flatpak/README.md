# Flatpak

A file manager in a sandbox can do less. It sees the files of the user and of the drives, but:

* it cannot mount or eject drives. It shows them, but the main one is called "usr", after what the sandbox lets it see,
* it does not see other programs, so there is no "Open with", no "Open terminal" and no "Open as root". Files open with the usual app of the desktop, through the portal,
* PDF pages, video thumbnails and Office pages are missing, as their programs are not in the runtime,
* `/tmp` is its own, not that of the system.

The Trash and the bookmarks are the shared ones. For everyday use, take another package.

| File | For |
|---|---|
| `permissions` | what the sandbox lets through; the bundle and the manifest both use it |
| `runtime` | the version of `org.freedesktop.Platform` |
| `manifest.yml.in` | the manifest for `flatpak-builder` |

## A bundle to try out

```sh
make flatpak            # dist/platter-VERSION-ARCH.flatpak, needs only `flatpak`
flatpak install --user --bundle dist/platter-*.flatpak
```

It holds the program that has been built before, so use the portable one (`BINARY=target/portable/release/platter`).

## The manifest, for Flathub

```sh
scripts/make-flatpak-manifest.sh https://…/platter-X.Y.Z.tar.gz   # writes dist/flatpak
cd dist/flatpak && flatpak-builder --user --install-deps-from=flathub --force-clean build ./*.yml
```

`flatpak-builder` needs the package `appstream-compose` for its last step. The script loads the archive from that address and compares it with the one in `dist/`.

To try the manifest out before there is a release, leave the address away. Then the script writes `dist/flatpak-local`, with the archive from `dist/` next to it. That one is not for a store.

The store needs a public release first. Flathub looks closely at `--filesystem=host`; a file manager is one of the reasons it accepts. See <https://docs.flathub.org/docs/for-app-authors/submission>.
