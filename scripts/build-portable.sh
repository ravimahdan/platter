#!/bin/sh
# Build the program for the packages in a container with an old system, so that
# it runs on all that are newer. The result is target/portable/release/platter:
#
#   scripts/build-portable.sh
#   BINARY=target/portable/release/platter scripts/package-deb.sh
#
# Needs Docker or Podman, and the network the first time.
# With a command, that is run in the container instead of the build:
#   scripts/build-portable.sh env BINARY=target/portable/release/platter scripts/package-rpm.sh
#
# In the container this folder is /src: the program holds the paths of the files
# it was made from, and yours, with your name in them, are nobody's business.
set -eu
. "$(dirname "$0")/lib.sh"
tool=${CONTAINER:-$(command -v docker || command -v podman)} || die "Docker or Podman is needed"
out=$root/target/portable
mkdir -p "$out" "$dist"
"$tool" build -q -t platter-portable "$root/packaging/portable" >/dev/null
[ $# -gt 0 ] || set -- cargo build --release --locked --bin platter
"$tool" run --rm --user "$(id -u):$(id -g)" -v "$root:/src" -v "$dist:/dist" -w /src -e DIST=/dist \
    -e HOME=/src/target/portable -e CARGO_HOME=/src/target/portable/cargo -e CARGO_TARGET_DIR=/src/target/portable \
    platter-portable "$@"

# Newer than promised in the packages?
f=$out/release/platter
if [ -f "$f" ]; then
    most=$(glibc_of "$f")
    [ -n "$most" ] || die "$f does not say which glibc it needs"
    [ "$(newest "$most" "$promised")" = "$promised" ] ||
        die "it needs glibc $most, but packaging/glibc promises $promised"
    echo "$f (needs glibc $most)"
fi
