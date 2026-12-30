#!/bin/sh
# Work on very many files, for a minute or two. No process of it may use more
# than 2 GB of memory. Files go to a temporary folder, about 1 GB at most.
# Usage: scripts/test-stress.sh [number of files, 100 to 100000] [filter]
#        needs systemd for the limit
set -eu
cd "$(dirname "$0")/.."
built=$(cargo test --profile quick --no-run --test stress --message-format=short 2>&1) || { echo "$built" >&2; exit 1; }
bin=$(echo "$built" | sed -n 's/.*(\(.*\/deps\/stress-[^)]*\)).*/\1/p')
[ -x "$bin" ] || { echo "the test was not found" >&2; exit 1; }
export PLATTER_STRESS="${1:-10000}"
exec systemd-run --user --scope --quiet -p MemoryMax=2G -p MemorySwapMax=0 -p TasksMax=1000 \
    "$bin" --ignored --nocapture --test-threads=1 ${2:+"$2"}
