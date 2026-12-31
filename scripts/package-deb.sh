#!/bin/sh
# dist/platter_VERSION_ARCH.deb for Debian, Ubuntu, Linux Mint and the like.
set -eu
. "$(dirname "$0")/lib.sh"
need dpkg-deb gzip
case $arch in x86_64) a=amd64 ;; aarch64) a=arm64 ;; *) die "no Debian name for $arch" ;; esac
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
"$root/scripts/stage.sh" --system "$t/p"
doc=$t/p/usr/share/doc/platter
# Debian wants these two under names of its own.
{
    echo "Format: https://www.debian.org/doc/packaging-manuals/copyright-format/1.0/"
    echo "Upstream-Name: Platter"
    [ -z "$repository" ] || echo "Source: $repository"
    echo
    echo "Files: *"
    echo "Copyright: 2026 Ravi Mahdan and the contributors to Platter"
    case $license in
        GPL-3.0-or-later)
            echo "License: GPL-3+"
            echo " This program is free software: you can redistribute it and/or modify it under"
            echo " the terms of the GNU General Public License as published by the Free Software"
            echo " Foundation, either version 3 of the License, or (at your option) any later"
            echo " version. It comes without any warranty."
            echo " ."
            echo " On Debian systems, the whole text is in /usr/share/common-licenses/GPL-3." ;;
        ?*) echo "License: $license" ;;
        *) printf 'License: undecided\n No licence has been chosen yet. All rights reserved.\n' ;;
    esac
    printf '\nComment: The libraries that are part of the program and their licences are in\n'
    echo " /usr/share/doc/platter/THIRD-PARTY-LICENSES.txt.gz, that of the font Inter is in"
    echo " /usr/share/doc/platter/Inter-LICENSE.txt."
} > "$doc/copyright"
printf 'platter (%s) stable; urgency=medium\n\n  * See CHANGELOG.md of this version.\n\n -- %s  %s\n' \
    "$version" "$(cat "$root/packaging/deb/maintainer")" "$(LC_ALL=C date -u -R -d "@$SOURCE_DATE_EPOCH")" |
    gzip -9n > "$doc/changelog.gz"
gzip -9n "$doc/THIRD-PARTY-LICENSES.txt"
rm -f "$doc/LICENSE" "$doc/CHANGELOG.md" # there under the names that Debian wants
mkdir -p "$t/p/DEBIAN"
# What the program needs, and not what it should need: one that was built on a new
# system must not be let onto an old one, where it could not start.
glibc=$(glibc_of "$binary")
[ -n "$glibc" ] || die "$binary does not say which glibc it needs"
glibc=$(newest "$glibc" "$promised")
# Libraries that are only opened while it runs cannot be found by looking at
# the program, so they are written down here.
cat > "$t/p/DEBIAN/control" <<C
Package: platter
Version: $version
Section: utils
Priority: optional
Architecture: $a
Maintainer: $(cat "$root/packaging/deb/maintainer")
Installed-Size: $(du -k -s --exclude=DEBIAN "$t/p" | cut -f1)
Depends: libc6 (>= $glibc), libgcc-s1, libegl1, libgl1, libx11-6, libx11-xcb1, libxcb1, libxcursor1, libxi6, libxkbcommon0, libxkbcommon-x11-0, libwayland-client0, libwayland-egl1, udisks2
Recommends: xdg-utils, libglib2.0-bin, poppler-utils, ffmpeg
Suggests: ffmpegthumbnailer, libreoffice, 7zip | p7zip-full, gvfs-backends, gvfs-fuse
$([ -z "$repository" ] || echo "Homepage: $repository")
Description: fast, drive-first file manager
 Platter opens on your drives and shows how full each one is, and what is
 using the space on it. It has a list, icons with thumbnails and columns,
 tabs, two folders side by side, and a quick look at most kinds of files.
 .
 Copying and moving can be paused and stopped, asks before it replaces
 anything, and can be undone. Archives are made and unpacked without other
 programs.
C
sed -i '/^$/d' "$t/p/DEBIAN/control"
(cd "$t/p" && find usr -type f -exec md5sum {} + | LC_ALL=C sort -k2) > "$t/p/DEBIAN/md5sums"
find "$t/p" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
mkdir -p "$dist"
out=$dist/platter_${version}_$a.deb
dpkg-deb --root-owner-group -Zxz --build "$t/p" "$out" >/dev/null
echo "$out"
