#!/bin/sh
# Random use of the real window, in a sandbox without your files and drives.
# Usage: scripts/test-monkey.sh [seconds] [seed]     needs bubblewrap and systemd
#
# The sandbox keeps its files in memory. Pasting folders into themselves makes
# them grow without end, so there are three limits: the test stops when it has
# too many files, its disks are small, and more than 3 GB ends it.
set -eu
cd "$(dirname "$0")/.."
# Not optimised: only then every sum is checked for overflow.
built=$(cargo test --no-run --test monkey --message-format=short 2>&1) || { echo "$built" >&2; exit 1; }
bin=$(echo "$built" | sed -n 's/.*(\(.*\/deps\/monkey-[^)]*\)).*/\1/p')
[ -x "$bin" ] || { echo "the test was not found" >&2; exit 1; }
small="--size 268435456"
# shellcheck disable=SC2086 # the options are meant to be split
exec systemd-run --user --scope --quiet -p MemoryMax=3G -p MemorySwapMax=0 -p TasksMax=1000 \
    bwrap --unshare-all --die-with-parent --new-session \
    --ro-bind / / --dev /dev --proc /proc \
    $small --tmpfs /home $small --tmpfs /root $small --tmpfs /media $small --tmpfs /mnt \
    $small --tmpfs /run $small --tmpfs /tmp $small --tmpfs /var $small --tmpfs /srv $small --tmpfs /dev/shm \
    --ro-bind "$bin" /tmp/monkey \
    --clearenv --setenv PLATTER_SANDBOX 1 --setenv PLATTER_SECONDS "${1:-30}" ${2:+--setenv PLATTER_SEED "$2"} \
    --chdir /tmp /tmp/monkey --nocapture random_use
