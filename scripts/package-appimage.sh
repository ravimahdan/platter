#!/bin/sh
# dist/Platter-VERSION-ARCH.AppImage: one file that runs without installing.
#
# An AppImage is a small program (the "runtime") with a compressed file system
# behind it. The runtime is downloaded once, and only used if it is exactly the
# one written down in packaging/appimage/runtime.
set -eu
. "$(dirname "$0")/lib.sh"
need mksquashfs sha256sum
line=$(grep "^$arch " "$root/packaging/appimage/runtime") || die "no runtime for $arch"
# shellcheck disable=SC2086 # three words: architecture, checksum, address
set -- $line
runtime=${APPIMAGE_RUNTIME:-$dist/cache/runtime-$arch-$(echo "$2" | cut -c1-12)}
if [ ! -f "$runtime" ]; then
    need curl
    mkdir -p "$(dirname "$runtime")"
    curl --proto '=https' --tlsv1.2 -fsSL -o "$runtime.part" "$3"
    mv "$runtime.part" "$runtime"
fi
echo "$2  $runtime" | sha256sum -c --quiet - >&2 || die "the runtime is not the expected one: $runtime"

t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
a=$t/Platter.AppDir
"$root/scripts/stage.sh" "$a"
ln -s usr/bin/platter "$a/AppRun"
ln -s "usr/share/applications/$id.desktop" "$a/$id.desktop"
ln -s "usr/share/icons/hicolor/256x256/apps/$id.png" "$a/$id.png"
ln -s "$id.png" "$a/.DirIcon"
mksquashfs "$a" "$t/fs" -quiet -no-progress -root-owned -noappend -comp zstd -Xcompression-level 19 \
    -b 128K -no-xattrs >&2
mkdir -p "$dist"
out=$dist/Platter-$version-$arch.AppImage
cat "$runtime" "$t/fs" > "$out"
chmod 755 "$out"
echo "$out"
