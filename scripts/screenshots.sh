#!/bin/sh
# Take the pictures for the documentation, in a sandbox with made-up drives and
# files (examples/demo.rs). Nothing of this computer is in them.
#
# Usage: scripts/screenshots.sh [FOLDER]      docs/images by default
# Needs bubblewrap, Xvfb, xdotool, ffmpeg, and Python with Pillow.
set -eu
cd "$(dirname "$0")/.."
to=${1:-docs/images}
for p in bwrap Xvfb xdotool ffmpeg python3; do
    command -v "$p" >/dev/null || { echo "$p is needed" >&2; exit 1; }
done
cargo build --profile quick --example demo
t=$(mktemp -d)
trap 'rm -rf "$t"' EXIT
cp "${CARGO_TARGET_DIR:-target}/quick/examples/demo" "$t/demo"
# Every theme there is, as the program has them.
sed -n 's/^    theme("\([a-z-]*\)".*/\1/p' src/core/themes.rs > "$t/themes"
[ -s "$t/themes" ] || { echo "no themes were found in src/core/themes.rs" >&2; exit 1; }

cat > "$t/inside.sh" <<'INSIDE'
set -eu
export HOME=/home/alex DISPLAY=:5 LANG=C.UTF-8 PLATTER_SANDBOX=1 LIBGL_ALWAYS_SOFTWARE=1
export XDG_CONFIG_HOME=$HOME/.config XDG_DATA_HOME=$HOME/.local/share XDG_STATE_HOME=$HOME/.local/state XDG_CACHE_HOME=$HOME/.cache
# Mesa's software renderer, whatever graphics card there is.
export __GLX_VENDOR_LIBRARY_NAME=mesa __EGL_VENDOR_LIBRARY_FILENAMES=/usr/share/glvnd/egl_vendor.d/50_mesa.json
export XDG_DATA_DIRS=/nothing DBUS_SESSION_BUS_ADDRESS=disabled:
mkdir -p "$XDG_CONFIG_HOME/platter"
mkdir -m 1777 /tmp/.X11-unix
Xvfb :5 -screen 0 1240x800x24 -noreset >/dev/null 2>&1 &
sleep 1
# Name, folder, keys to press, then lines for the settings.
shot() {
    name=$1 folder=$2 keys=$3
    shift 3
    { echo "window = 1240x800"; echo "icons = platter"; echo "tips = false"; for l; do echo "$l"; done; } > "$XDG_CONFIG_HOME/platter/settings"
    # shellcheck disable=SC2086 # no folder is no argument
    /tmp/t/demo $folder &
    app=$!
    for _ in $(seq 100); do
        w=$(xdotool search --onlyvisible --name Platter | tail -n 1)
        [ -z "$w" ] || break
        sleep 0.1
    done
    sleep 1
    # The empty part of the toolbar, where nothing has a tip.
    xdotool windowmove "$w" 0 0 windowfocus "$w" mousemove 580 4
    for k in $keys; do xdotool key --clearmodifiers "$k"; sleep 0.4; done
    sleep 1.5
    ffmpeg -nostdin -v error -y -f x11grab -video_size 1240x800 -draw_mouse 0 -i :5 -frames:v 1 "/tmp/out/$name.png"
    kill "$app"
    wait "$app" || :
}
shot overview "" "" "look = light"
shot overview-dark "" "" "look = dark"
shot icons Pictures "" "look = light" "view = icons" "icon_size = 160"
shot list Documents "Home Down Down Down Down" "look = dark" "preview = true" "list_size = 24"
shot tiles Documents "" "look = light" "view = tiles" "tree = true" "closed = devices"
shot columns Documents/Travel "" "look = nord" "view = columns" "list_size = 24"
shot space Projects "ctrl+u" "look = light"
shot two-sides Documents "F3" "look = graphite"
while read -r theme; do
    shot "theme-$theme" Documents "Home Down Down Down Down" "look = $theme" "list_size = 24"
done < /tmp/t/themes
INSIDE

mkdir -p "$t/out" "$to"
# The name of whoever runs this is nobody's business either.
echo "alex:x:$(id -u):$(id -g)::/home/alex:/bin/sh" > "$t/passwd"
echo "alex:x:$(id -g):" > "$t/group"
bwrap --unshare-all --die-with-parent --new-session --ro-bind / / --dev /dev --proc /proc \
    --tmpfs /home --tmpfs /root --tmpfs /media --tmpfs /mnt --tmpfs /run --tmpfs /var --tmpfs /srv --tmpfs /tmp \
    --ro-bind "$t/passwd" /etc/passwd --ro-bind "$t/group" /etc/group --hostname example \
    --dir /home/alex --ro-bind "$t" /tmp/t --bind "$t/out" /tmp/out --clearenv --setenv PATH /usr/bin:/bin sh /tmp/t/inside.sh

# Round corners and a soft shadow, as the window has on a real desktop.
python3 - "$t/out" "$to" <<'PY'
import sys
from pathlib import Path
from PIL import Image, ImageDraw, ImageFilter

out, to = map(Path, sys.argv[1:])
for p in sorted(out.glob("*.png")):
    im = Image.open(p).convert("RGB")
    w, h = im.size
    big = Image.new("L", (w * 4, h * 4), 0)
    ImageDraw.Draw(big).rounded_rectangle((0, 0, w * 4 - 1, h * 4 - 1), 48, fill=255)
    mask, m = big.resize((w, h), Image.LANCZOS), 36
    page = Image.new("RGBA", (w + 2 * m, h + 2 * m), (0, 0, 0, 0))
    shade = Image.new("L", page.size, 0)
    shade.paste(mask.point(lambda v: v * 70 // 255), (m, m + 8))
    page.putalpha(shade.filter(ImageFilter.GaussianBlur(12)))
    window = im.convert("RGBA")
    window.putalpha(mask)
    page.alpha_composite(window, (m, m))
    if p.name.startswith("theme-"):
        # Many of them, shown small.
        page = page.resize((820, round(820 * page.height / page.width)), Image.LANCZOS)
    page.save(to / p.name, optimize=True)
    print(to / p.name, (to / p.name).stat().st_size // 1024, "kB")
PY
