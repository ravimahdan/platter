#!/bin/sh
# dist/platter-VERSION.tar.gz: the source, without what is built or private.
set -eu
. "$(dirname "$0")/lib.sh"
need tar gzip
mkdir -p "$dist"
out=$dist/platter-$version.tar.gz
tar -C "$root" --sort=name --owner=0 --group=0 --numeric-owner --mtime="@$SOURCE_DATE_EPOCH" \
    --exclude=./target --exclude=./dist --exclude=./.git --exclude='*.orig' --exclude='*~' \
    --transform "s|^\.|platter-$version|" -cf - . | gzip -9n > "$out"
echo "$out"
