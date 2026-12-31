#!/bin/sh
# Drag files out of the window, back and into it, copy and paste them, and bring
# the window to the front, on Wayland. With the real GNOME, KDE and Sway, a mouse
# and keys, and another program that gives and takes files. Each desktop runs on
# a screen that nobody sees, in a container that is thrown away.
#
# Usage: scripts/test-wayland.sh [gnome] [kde] [sway]
#
# Needs Docker, and the network the first time. LOGS=FOLDER keeps what was said.
# IMAGE=debian:trixie tries newer versions of the three than ubuntu:24.04 has.
set -eu
cd "$(dirname "$0")/.."
[ $# -gt 0 ] || set -- gnome kde sway
cargo build
image=${IMAGE:-ubuntu:24.04}
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
name=platter-wayland:$(echo "$image" | tr -c '[:alnum:]\n' -)
docker build -q -t "$name" - >"$t/build" 2>&1 <<D || { cat "$t/build" >&2; exit 1; }
FROM $image
RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
    gnome-shell sway kwin-wayland \$(apt-cache pkgnames kwin-wayland-backend-x11) xvfb xdotool dbus \
    dbus-user-session libglib2.0-bin python3-gi gir1.2-gtk-4.0 libgl1-mesa-dri libegl1 libgl1 libgles2 fonts-dejavu-core >/dev/null
RUN id 1000 >/dev/null 2>&1 || useradd -u 1000 me
D
for d in "$@"; do
    timeout 100 docker run --rm --init --network none --user 1000 --tmpfs /tmp:exec -e "D=$d" \
        -v "$PWD/target/debug/platter:/platter:ro" -v "$PWD/scripts:/scripts:ro" \
        "$name" sh /scripts/wayland-inside.sh > "$t/$d.log" 2>&1 &
done
wait
[ -z "${LOGS:-}" ] || { mkdir -p "$LOGS"; cp "$t"/*.log "$LOGS/"; }
bad=0
for d in "$@"; do
    sed -n "s/^\(good\|FAILED\): /\1: $d: /p" "$t/$d.log"
    if grep -q '^FAILED' "$t/$d.log" || ! grep -q '^ENDED' "$t/$d.log"; then
        bad=1
        echo "FAILED: $d. The end of what was said:"; tail -n 25 "$t/$d.log"
    fi
done
exit $bad
