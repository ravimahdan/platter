#!/bin/sh
# The part of scripts/test-wayland.sh that runs in the container. $D is the desktop.
# shellcheck disable=SC2016,SC2034 # Commands in quotes are run again and again.
export HOME=/tmp/alex XDG_RUNTIME_DIR=/tmp/run LANG=C.UTF-8 LIBGL_ALWAYS_SOFTWARE=1 DISPLAY=:5
if [ "${1:-}" != in ]; then
    mkdir -p $HOME/Documents/box $HOME/other $HOME/.config/platter /tmp/.X11-unix
    mkdir -m 700 $XDG_RUNTIME_DIR
    echo hello > $HOME/Documents/letter.txt; echo two > $HOME/Documents/second.txt; echo peer > $HOME/other/given.txt
    printf 'window = 620x500\nicons = platter\ntips = false\nlook = nord\n' > $HOME/.config/platter/settings
    # What the desktops want of a system. It has none of it.
    DBUS_SYSTEM_BUS_ADDRESS=$(dbus-daemon --session --fork --print-address)
    export DBUS_SYSTEM_BUS_ADDRESS
    Xvfb :5 -screen 0 1200x800x24 -noreset >/dev/null 2>&1 &
    sleep 1
    exec dbus-run-session -- sh "$0" in
fi

until_so() { # SECONDS COMMAND...: until it is true
    n=$(($1 * 10)); shift
    while ! eval "$*"; do n=$((n - 1)); [ $n -gt 0 ] || return 1; sleep .1; done
}
kwin() { # What a script in KWin says shows nowhere, so this is only told.
    echo "$1" > /tmp/k.js; k=$((${k:-0} + 1))
    for m in "loadScript string:/tmp/k.js string:k$k" start; do
        # shellcheck disable=SC2086 # several words
        dbus-send --session --print-reply --dest=org.kde.KWin /Scripting org.kde.kwin.Scripting.$m >/dev/null
    done
}
ask_gnome() {
    gdbus call --session --dest org.gnome.Shell --object-path /org/gnome/Shell --method org.gnome.Shell.Eval "$1"
}
place() { # TITLE X Y WIDTH HEIGHT
    case $D in
    gnome)
        w="global.get_window_actors().map(a => a.meta_window).find(w => (w.title || '').includes('$1'))"
        until_so 15 "ask_gnome \"let w = $w; w && w.get_frame_rect().width > 0 ? 'there' : ''\" | grep -q there"
        # Until it is so: a window that has only just come is still being placed.
        until_so 10 "ask_gnome \"let w = $w; w.move_resize_frame(true, $2, $3, $4, $5); w.activate(0);
            let r = w.get_frame_rect(); [r.x, r.y].join(' ')\" | grep -q '\"$2 $3\"'" ;;
    kde)
        # The names are others since Plasma 6.
        kwin "for (const w of workspace.windowList ? workspace.windowList() : workspace.clientList())
            if (w.caption.includes('$1')) { w.frameGeometry = {x: $2, y: $3, width: $4, height: $5};
            if (workspace.windowList) workspace.activeWindow = w; else workspace.activeClient = w; }"
        sleep .5 ;;
    sway) ;; # In its settings.
    esac
}
case $D in
gnome)
    gsettings set org.gnome.desktop.interface enable-animations false
    gsettings set org.gnome.shell welcome-dialog-last-shown-version 999
    MUTTER_DEBUG_DUMMY_MODE_SPECS=1180x760 \
        gnome-shell --nested --wayland --unsafe-mode --wayland-display=wayland-t >/tmp/shell.log 2>&1 & ;;
kde)
    # A copy has no right to a high priority, with which it would not start here.
    # The name has to stay.
    cp "$(command -v kwin_wayland)" /tmp/kwin_wayland
    QT_QPA_PLATFORM='' KWIN_COMPOSE=Q /tmp/kwin_wayland --x11-display :5 --width 1180 --height 760 --socket wayland-t \
        --no-lockscreen >/tmp/shell.log 2>&1 & ;;
sway)
    cat > /tmp/sway <<'C'
output X11-1 mode 1180x760 position 0 0
xwayland disable
default_border none
# Its usual answer to a program that wants to come to the front is only a red mark.
focus_on_window_activation focus
for_window [app_id="io.github.ravimahdan.Platter"] floating enable, resize set 660 540, move absolute position 40 60
for_window [app_id="x.Peer"] floating enable, resize set 320 420, move absolute position 780 60
C
    WLR_BACKENDS=x11 WLR_RENDERER=pixman sway --unsupported-gpu -c /tmp/sway >/tmp/shell.log 2>&1 & ;;
esac
find_it() {
    for f in "$XDG_RUNTIME_DIR"/wayland-?; do [ ! -S "$f" ] || { WAYLAND_DISPLAY=${f##*/}; return 0; }; done
    return 1
}
until_so 20 find_it || { echo "FAILED: $D did not start"; cat /tmp/shell.log; exit 1; }
export WAYLAND_DISPLAY; sleep 3
[ "$D" != gnome ] || ask_gnome 'Main.overview.hide()' >/dev/null

# A second one, started by the other program. It ends at once if the first came up.
cat > /tmp/second <<'C'
#!/bin/sh
env -u DISPLAY timeout 4 /platter $HOME/Documents; echo "second ended with $?" >> /tmp/second.log
C
chmod +x /tmp/second; : > /tmp/second.log
env -u DISPLAY /platter $HOME/Documents >/tmp/platter.log 2>&1 &
app=$!; sleep 2
env -u DISPLAY python3 /scripts/wayland-peer.py $HOME/other/given.txt /tmp/second >/tmp/peer.log 2>&1 &
until_so 15 'grep -q ready /tmp/peer.log'; sleep 1
place Platter 40 60 660 540; place Peer 780 60 320 420; sleep .5

to() { xdotool mousemove "$1" "$2"; sleep .15; }
drag() { # X Y, then where to
    to "$1" "$2"; shift 2; xdotool mousedown 1; sleep .15
    while [ $# -gt 1 ]; do to "$1" "$2"; shift 2; done; sleep .3
}
let_go() { xdotool mouseup 1; sleep .4; }
click() { to "$1" "$2"; xdotool click 1; sleep .4; }
key() { xdotool key "$1"; sleep .6; }
said() { grep -qx "$1" /tmp/peer.log; }
good() { # WHAT COMMAND: is it so within a moment?
    if until_so 4 "$2"; then echo "good: $1"; else echo "FAILED: $1"; ls -R $HOME/Documents; fi
}
docs=$HOME/Documents
undo() { # COMMAND: true once it is undone. The other program may have the keyboard.
    click 450 450; key ctrl+z
    until_so 4 "$1" || echo "FAILED: undo"
    sleep 1 # The list has to show it too, or the next click is on another line.
}
letter='300 181' box='296 154' empty='450 450' give='850 170' take='860 300' nowhere='900 520'
out='320 200 640 320 720 450'
# shellcheck disable=SC2086 # two numbers each
{
    drag $letter $out $take; let_go
    good "dragged into another program" 'said "dropped letter.txt"'

    drag $letter $out $nowhere 690 400 500 300 300 157 $box; let_go
    good "dragged out, back, and into a folder" '[ -e $docs/box/letter.txt ]'
    undo '[ -e $docs/letter.txt ]'

    drag $letter $out $nowhere; let_go
    drag $letter $out $nowhere; key Escape; let_go
    drag 300 208 320 200 310 170 $box; let_go
    good "let go outside, given up, and then dragged within" '[ -e $docs/box/second.txt ] && [ -e $docs/letter.txt ]'
    undo '[ -e $docs/second.txt ]'

    drag $give 840 180 760 250 690 300 560 350 550 360; let_go
    good "dragged in from another program" '[ -e $docs/given.txt ]'
    # The desktops tell only some of a program, by who had the keyboard when.
    for _ in 1 2 3; do click $take; click $empty; done
    undo '[ ! -e $docs/given.txt ]'
    click $take; drag $give 840 180 760 250 690 300 560 350 550 360; let_go
    good "the same after the focus has changed often" '[ -e $docs/given.txt ]'
    undo '[ ! -e $docs/given.txt ]'

    click 300 208; click $empty; click $letter; key ctrl+c; click $take; key p
    good "copied here, pasted there" 'said "pasted letter.txt"'
    key c; click $empty; key ctrl+v
    good "copied there, pasted here" '[ -e $docs/given.txt ]'
    undo '[ ! -e $docs/given.txt ]'

    click $letter; key ctrl+x; to $box; xdotool click --repeat 2 --delay 80 1; sleep 1; key ctrl+v
    good "cut and pasted" '[ -e $docs/box/letter.txt ] && [ ! -e $docs/letter.txt ]'
    key alt+Up

    click $take; key l; until_so 8 '[ -s /tmp/second.log ]'
    good "started again, the window comes to the front" 'grep -q "ended with 0" /tmp/second.log'
}
kill -0 $app 2>/dev/null || echo "FAILED: the window has gone"
click 450 450; key ctrl+q
until_so 5 '! kill -0 $app 2>/dev/null' || kill -KILL $app
wait $app; code=$?
if [ $code = 0 ]; then echo "good: closed"; else echo "FAILED: ended with $code"; fi
echo "ENDED. The windows said:"; cat /tmp/platter.log /tmp/peer.log /tmp/second.log | grep -v 'a11y\|^$' | tail -n 20
