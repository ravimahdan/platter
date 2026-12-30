#!/bin/sh
# dist/platter-VERSION-ARCH.flatpak: a bundle for people who want to try the
# Flatpak without a store. It puts in the program that is built already, so it
# needs `flatpak` only. A store builds from the source instead, with
# packaging/flatpak/manifest.yml.in.
#
# Nothing is installed, and the Flatpaks of this computer are not touched.
set -eu
. "$(dirname "$0")/lib.sh"
need flatpak
runtime=$(tr -d '[:space:]' < "$root/packaging/flatpak/runtime")
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
# What `flatpak build-init` would write, which wants the SDK of 1.5 GB for it.
mkdir -p "$t/build/files" "$t/build/var"
cat > "$t/build/metadata" <<END
[Application]
name=$id
runtime=org.freedesktop.Platform/$arch/$runtime
sdk=org.freedesktop.Sdk/$arch/$runtime
END
"$root/scripts/stage.sh" "$t/build/files" ""
rm -rf "$t/build/files/share/man"
grep -v '^#' "$root/packaging/flatpak/permissions" | grep . | xargs flatpak build-finish "$t/build" --command=platter
flatpak build-export --arch="$arch" --timestamp="$(date -u -d "@$SOURCE_DATE_EPOCH" +%FT%TZ)" "$t/repo" "$t/build" stable >/dev/null
mkdir -p "$dist"
flatpak build-bundle --arch="$arch" --runtime-repo=https://dl.flathub.org/repo/flathub.flatpakrepo \
    "$t/repo" "$dist/platter-$version-$arch.flatpak" "$id" stable
echo "$dist/platter-$version-$arch.flatpak"
