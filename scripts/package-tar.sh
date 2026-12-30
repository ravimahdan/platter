#!/bin/sh
# dist/platter-VERSION-linux-ARCH.tar.gz: unpack it anywhere, or run install.sh.
set -eu
. "$(dirname "$0")/lib.sh"
need tar gzip
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
name=platter-$version-linux-$arch
"$root/scripts/stage.sh" "$t/$name" ""
cp "$root/scripts/install.sh" "$t/$name/install.sh"
cp "$root/README.md" "$t/$name/"
for f in INSTALL.md LICENSE; do [ ! -f "$root/$f" ] || cp "$root/$f" "$t/$name/"; done
mkdir -p "$dist"
tar -C "$t" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" -cf - "$name" |
    gzip -9n > "$dist/$name.tar.gz"
echo "$dist/$name.tar.gz"
