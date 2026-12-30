#!/bin/sh
# The version is written in Cargo.toml only. This checks what has to follow it.
#
# Usage: scripts/check-version.sh [vX.Y.Z]     a tag that has to fit as well
set -eu
. "$(dirname "$0")/lib.sh"
bad=
say() { echo "check-version: $*" >&2; bad=yes; }

echo "$version" | grep -Eq '^[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z.]+)?$' || say "\"$version\" in Cargo.toml is no version"
locked=$(awk '/^name = "platter"$/ { getline; gsub(/version = |"/, ""); print }' "$root/Cargo.lock")
[ "$locked" = "$version" ] || say "Cargo.lock has $locked, Cargo.toml has $version. Run: cargo check"
# shellcheck disable=SC2013 # versions have no spaces
for f in $(sed -n 's/.*platter[-_]\([0-9][0-9.]*[0-9]\).*/\1/p' "$root/INSTALL.md" | sort -u); do
    [ "$f" = "$version" ] || say "INSTALL.md names version $f"
done
[ "$(grep -c "$id" "$root/INSTALL.md")" -gt 0 ] || say "INSTALL.md does not name the application ID $id"
if [ $# -gt 0 ]; then
    [ "$1" = "v$version" ] || say "the tag is $1, but the version is $version"
    grep -Eq "^## \[$version\] - [0-9]{4}-[0-9]{2}-[0-9]{2}\$" "$root/CHANGELOG.md" ||
        say "CHANGELOG.md has no part \"## [$version] - YEAR-MONTH-DAY\""
    { [ -n "$license" ] && [ -s "$root/LICENSE" ]; } || say "there is no licence yet"
    case $repository in
        https://?*.?*/?*) ;;
        *) say "Cargo.toml has no address of the repository that begins with https://" ;;
    esac
    case $repository in *example*) say "the address of the repository in Cargo.toml is an example" ;; esac
    case $id in *example*) say "packaging/app-id is still the example" ;; esac
    ! grep -q invalid "$root/packaging/deb/maintainer" || say "packaging/deb/maintainer is still the example"
fi
[ -z "$bad" ] || exit 1
echo "version $version: all agree"
