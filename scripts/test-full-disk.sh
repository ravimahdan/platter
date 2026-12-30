#!/bin/sh
# Run the tests that need a drive which is full, on a file system of 4 MB in
# memory that only they can see. Needs bubblewrap ("bwrap"), no root.
set -eu
cd "$(dirname "$0")/.."
command -v bwrap >/dev/null || { echo "Install bubblewrap first." >&2; exit 1; }
built=$(cargo test --no-run --test full_disk --message-format=short 2>&1) || { echo "$built" >&2; exit 1; }
bin=$(echo "$built" | sed -n 's/.*(\(.*\/deps\/full_disk-[^)]*\)).*/\1/p')
[ -x "$bin" ] || { echo "the test was not found" >&2; exit 1; }
exec bwrap --bind / / --dev-bind /dev /dev --size 4194304 --tmpfs /mnt \
    --setenv PLATTER_SMALL /mnt "$bin" "$@"
