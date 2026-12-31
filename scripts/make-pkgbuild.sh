#!/bin/sh
# dist/arch/PKGBUILD for Arch, Manjaro and EndeavourOS, from a source archive.
# Usage: scripts/make-pkgbuild.sh [ADDRESS OF THE ARCHIVE]
set -eu
. "$(dirname "$0")/lib.sh"
src=$dist/platter-$version.tar.gz
[ -f "$src" ] || "$root/scripts/package-source.sh" >&2
mkdir -p "$dist/arch"
[ $# -gt 0 ] || cp "$src" "$dist/arch/"
sed -e "s|@PLAIN@|$plain|" -e "s|@VERSION@|$version|" -e "s|@URL@|$repository|" -e "s|@LICENSE@|${license:-LicenseRef-undecided}|" \
    -e "s|@SOURCE@|${1:-platter-$version.tar.gz}|" -e "s|@SHA256@|$(sha256sum < "$src" | cut -d' ' -f1)|" \
    "$root/packaging/arch/PKGBUILD.in" > "$dist/arch/PKGBUILD"
echo "$dist/arch/PKGBUILD"
