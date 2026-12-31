# What the packaging scripts share. Not to be run by itself.
# shellcheck shell=sh disable=SC2034 # used by the scripts that read this
root=$(cd "$(dirname "$0")/.." && pwd)
field() { sed -n "s/^$1 = \"\(.*\)\"\$/\1/p" "$root/Cargo.toml" | head -n 1; }
version=$(field version)
# A test version such as 0.1.0-rc.1 comes before 0.1.0. Debian would take it for a
# later one, and rpm refuses the hyphen; both know "~" as "before". Arch wants the
# letters without anything in front. This is for what is written in the packages.
# The names of the files keep the hyphen: GitHub changes a "~" in them.
case $version in *-*) early=yes ;; *) early= ;; esac
tilde=$(echo "$version" | sed 's/-/~/')
plain=$(echo "$version" | sed 's/-//')
license=$(field license)
repository=$(field repository)
id=$(tr -d '[:space:]' < "$root/packaging/app-id")
arch=${ARCH:-$(uname -m)}
dist=${DIST:-$root/dist}
case $dist in /*) ;; *) dist=$PWD/$dist ;; esac
# Where cargo has just put it. An older one in target/ must never be packed instead.
binary=${BINARY:-${CARGO_TARGET_DIR:-$root/target}/release/platter}
case $binary in /*) ;; *) binary=$PWD/$binary ;; esac
export BINARY="$binary" DIST="$dist"
# The day of the release, or today as long as there is none.
day=$(sed -n "s/^## \[$version\] - \([0-9-]*\)\$/\1/p" "$root/CHANGELOG.md" 2>/dev/null | head -n 1)
day=${day:-$(date -u +%F)}
SOURCE_DATE_EPOCH=${SOURCE_DATE_EPOCH:-$(date -u -d "$day" +%s)}
export SOURCE_DATE_EPOCH
umask 022

die() { echo "$(basename "$0"): $*" >&2; exit 1; }
# The glibc that a program needs at least, from the versions named in it, and the
# one that the documents promise. `newest` gives back the higher of two.
glibc_of() { LC_ALL=C grep -ao 'GLIBC_2\.[0-9.]*[0-9]' "$1" | cut -d_ -f2 | LC_ALL=C sort -Vu | tail -n 1; }
newest() { printf '%s\n' "$@" | LC_ALL=C sort -V | tail -n 1; }
promised=$(tr -d '[:space:]' < "$root/packaging/glibc")
need() { for p; do command -v "$p" >/dev/null || die "$p is needed"; done; }
