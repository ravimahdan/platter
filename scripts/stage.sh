#!/bin/sh
# Put everything that belongs to Platter into a folder, laid out like a system:
# the program, its menu entry, icons, manual page and licences.
# Every package is made from this, so that they all hold the same.
#
# Usage: scripts/stage.sh [--system] FOLDER [PREFIX]      PREFIX is /usr by default
#
# --system is for packages that put the program at /usr/bin/platter. They also get
# the short question for the password of "Open as root", which works only there. An
# AppImage has a folder usr too, but nothing in it ever reaches the system.
set -eu
. "$(dirname "$0")/lib.sh"
system=
[ "${1-}" != --system ] || { system=yes; shift; }
[ $# -ge 1 ] || die "say which folder"
[ -z "$system" ] || [ "${2-/usr}" = /usr ] || die "--system is for /usr only"
[ "$1" != / ] || die "not into the running system: it changes the rights of everything in that folder"
to=$1${2-/usr}
[ -x "$binary" ] || die "$binary is not there. Run: cargo build --release"
! grep -qF "${HOME:-/root}/" "$binary" ||
    echo "note: the program holds paths of this computer. To give it to others, make it with scripts/build-portable.sh" >&2
needs=$(glibc_of "$binary") || :
[ "$(newest "${needs:-0}" "$promised")" = "$promised" ] ||
    echo "note: the program needs glibc $needs, and not $promised as the documents say. scripts/build-portable.sh makes one for old systems too" >&2
[ -s "$dist/THIRD-PARTY-LICENSES.txt" ] || "$root/scripts/third-party.py" "$dist/THIRD-PARTY-LICENSES.txt"

links=
[ -z "$repository" ] || links="<url type=\"homepage\">$repository</url>\\n  <url type=\"bugtracker\">$repository/issues</url>\\n  <url type=\"vcs-browser\">$repository</url>"
own=
[ -z "$license" ] || own="<project_license>$license</project_license>"
# Shops of programs show a test version only to those who ask for them.
kind=stable
[ -z "$early" ] || kind=development
fill() {
    sed -e "s|@ID@|$id|g" -e "s|@VERSION@|$version|g" -e "s|@DATE@|$day|g" -e "s|@DEVELOPER@|${id%.*}|g" \
        -e "s|@LINKS@|$links|" -e "s|@LICENSE@|$own|" "$1"
}
put() { mkdir -p "$(dirname "$2")"; cat > "$2"; chmod "$1" "$2"; }

put 755 "$to/bin/platter" < "$binary"
fill "$root/packaging/linux/platter.desktop.in" | put 644 "$to/share/applications/$id.desktop"
fill "$root/packaging/linux/platter.metainfo.xml.in" | sed -e "s|@TILDE@|$tilde|" -e "s|@KIND@|$kind|" |
    put 644 "$to/share/metainfo/$id.metainfo.xml"
fill "$root/packaging/linux/platter.1.in" | gzip -9n | put 644 "$to/share/man/man1/platter.1.gz"
put 644 "$to/share/icons/hicolor/scalable/apps/$id.svg" < "$root/assets/platter.svg"
[ -z "$system" ] ||
    fill "$root/packaging/linux/platter.policy.in" | put 644 "$to/share/polkit-1/actions/$id.policy"
for s in 48 64 128 256 512; do
    put 644 "$to/share/icons/hicolor/${s}x$s/apps/$id.png" < "$root/packaging/icons/$s.png"
done
put 644 "$to/share/doc/platter/README.md" < "$root/README.md"
put 644 "$to/share/doc/platter/CHANGELOG.md" < "$root/CHANGELOG.md"
put 644 "$to/share/doc/platter/THIRD-PARTY-LICENSES.txt" < "$dist/THIRD-PARTY-LICENSES.txt"
put 644 "$to/share/doc/platter/Inter-LICENSE.txt" < "$root/assets/Inter-LICENSE.txt"
[ ! -f "$root/LICENSE" ] || put 644 "$to/share/doc/platter/LICENSE" < "$root/LICENSE"
find "$1" -type d -exec chmod 755 {} +
find "$1" -exec touch -h -d "@$SOURCE_DATE_EPOCH" {} +
