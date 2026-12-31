#!/bin/sh
# Install a package in a container that is thrown away, use it on a virtual
# screen, install it again, and remove it. Nothing happens on this computer.
#
# Usage: scripts/test-package.sh IMAGE FILE [PICTURE]
#   scripts/test-package.sh ubuntu:24.04 dist/platter_0.1.0_amd64.deb
#   scripts/test-package.sh fedora:latest dist/platter-0.1.0-1.x86_64.rpm
#   scripts/test-package.sh archlinux:latest dist/arch            (builds it first)
# FILE may also be the AppImage or the archive with install.sh, on Debian or
# Ubuntu. PICTURE is where a picture of the screen goes.
set -eu
if [ "${1:-}" != --inside ]; then
    if [ $# -lt 2 ] || [ ! -e "$2" ]; then sed -n '5,11s/^# \{0,1\}//p' "$0"; exit 2; fi
    tool=${CONTAINER:-$(command -v docker || command -v podman)} || { echo "Docker or Podman is needed" >&2; exit 1; }
    here=$(cd "$(dirname "$0")" && pwd)
    file=$(cd "$(dirname "$2")" && pwd)/$(basename "$2")
    name=platter-test-$$
    status=0
    "$tool" run --name "$name" --memory 6g --memory-swap 6g -v "$here/test-package.sh:/test.sh:ro" \
        -v "$file:/in/$(basename "$2"):ro" "$1" sh /test.sh --inside "/in/$(basename "$2")" || status=$?
    [ -z "${3:-}" ] || "$tool" cp "$name:/tmp/screen.png" "$3" >/dev/null || :
    "$tool" rm -f "$name" >/dev/null
    exit $status
fi

# ---------------------------------------------- from here on in the container
file=$2
export LC_ALL=C.UTF-8 DEBIAN_FRONTEND=noninteractive
quiet() { "$@" >/tmp/log.txt 2>&1 || { echo "FAILED: $*"; tail -n 25 /tmp/log.txt; exit 1; }; }
wrong() { echo "FAILED: $*"; exit 1; }
# shellcheck source=/dev/null
. /etc/os-release
echo "== $PRETTY_NAME: $(basename "$file")"

# Start it, make a folder with the keyboard, see whether it is there.
use() {
    command -v Xvfb >/dev/null || { echo "no virtual screen here, only: $("$1" --version)"; mkdir -p ~/.config/platter; return; }
    rm -rf ~/try; mkdir -p ~/try; echo hello > ~/try/a.txt
    Xvfb :9 -screen 0 1200x800x24 >/dev/null 2>&1 & screen=$!
    export DISPLAY=:9 LIBGL_ALWAYS_SOFTWARE=1
    # On a busy computer the screen takes a while.
    for _ in $(seq 60); do ! xdotool getdisplaygeometry >/dev/null 2>&1 || break; sleep 0.5; done
    "$1" ~/try >/tmp/out.txt 2>&1 & app=$!
    window=
    for _ in $(seq 30); do
        sleep 0.5
        window=$(xdotool search --onlyvisible --class Platter 2>/dev/null | head -n 1) || :
        [ -z "$window" ] || break
    done
    [ -n "$window" ] || { cat /tmp/out.txt; wrong "no window"; }
    sleep 2
    xdotool windowfocus "$window"; xdotool key ctrl+shift+n; sleep 1.5; xdotool type made; xdotool key Return; sleep 1.5
    if command -v import >/dev/null; then import -window root /tmp/screen.png 2>/dev/null || :; fi
    [ -d ~/try/made ] || wrong "no folder was made with the keyboard: $(ls ~/try)"
    kill -0 $app || { cat /tmp/out.txt; wrong "it has ended by itself"; }
    ! grep -iE 'panic|error' ~/.local/state/platter/log || wrong "the log has errors"
    kill $app; wait $app 2>/dev/null || :; kill $screen; wait $screen 2>/dev/null || :
    echo "window, keyboard, log: good"
}
# A file among the settings, which has to survive.
mine() { mkdir -p ~/.config/platter; echo keep > ~/.config/platter/mine; }
gone() {
    hash -r # some shells remember where a program was
    ! command -v platter >/dev/null || wrong "the program is still there"
    [ -z "$(find /usr -iname '*platter*' 2>/dev/null)" ] || wrong "left: $(find /usr -iname '*platter*')"
    [ "$(cat ~/.config/platter/mine)" = keep ] || wrong "the settings are gone"
    echo "removed, settings kept: good"
}
libraries() {
    ! ldd /usr/bin/platter | grep "not found" || wrong "libraries are missing"
    [ -n "$(find /usr/share/polkit-1/actions -name '*.Platter.policy' 2>/dev/null)" ] ||
        wrong "the question for the password of \"Open as root\" is missing"
    echo "installed: $(platter --version)"
}

case $file in
*.deb)
    quiet apt-get update -qq
    quiet apt-get install -y -qq --no-install-recommends xvfb xdotool x11-utils imagemagick libgl1-mesa-dri
    quiet apt-get install -y -qq --no-install-recommends "$file"
    libraries; use platter
    quiet apt-get install -y -qq --reinstall "$file"; platter --version >/dev/null; echo "installed again: good"
    mine
    quiet apt-get purge -y -qq platter; gone ;;
*.rpm)
    tools="xorg-x11-server-Xvfb xdotool ImageMagick"
    if command -v zypper >/dev/null; then
        get="zypper -q --non-interactive install --no-recommends"; own="$get --allow-unsigned-rpm"
        again="$own --force"; remove="zypper -q --non-interactive remove"; tools="$tools Mesa-dri gawk findutils"
    else
        get="dnf -y -q install --setopt=install_weak_deps=False"; own=$get
        again="dnf -y -q reinstall"; remove="dnf -y -q remove"; tools="$tools mesa-dri-drivers findutils"
        case $ID in almalinux | rocky)
            $get epel-release >/dev/null 2>&1; dnf -y -q config-manager --set-enabled crb >/dev/null 2>&1 || : ;;
        esac
    fi
    # Every computer that starts has this, a container has not. It would come along
    # with udisks2, and the system does not let it go again with Platter.
    # shellcheck disable=SC2086 # a command with its options
    if ! command -v zypper >/dev/null; then quiet $get systemd-udev; fi
    for p in $tools; do $get "$p" >/dev/null 2>&1 || echo "not to be had here: $p"; done
    # shellcheck disable=SC2086 # commands with their options
    quiet $own "$file"
    libraries; use platter
    # shellcheck disable=SC2086
    quiet $again "$file"; platter --version >/dev/null; echo "installed again: good"
    mine
    # shellcheck disable=SC2086
    quiet $remove platter; gone ;;
*/arch)
    quiet pacman -Syu --noconfirm --needed base-devel cargo python namcap xorg-server-xvfb xdotool imagemagick mesa
    useradd -m me; cp -R "$file" /home/me/build; chown -R me /home/me/build; cd /home/me/build
    # shellcheck disable=SC2046 # several names
    quiet pacman -S --noconfirm --needed --asdeps $(su me -c 'makepkg --printsrcinfo' | sed -n 's/^\t\(make\)\{0,1\}depends = //p')
    quiet su me -c 'makepkg --noconfirm'
    quiet pacman -U --noconfirm --needed ./*.pkg.tar.*
    libraries; use platter
    mine
    quiet pacman -R --noconfirm platter; gone ;;
*.AppImage | *.tar.gz)
    quiet apt-get update -qq
    quiet apt-get install -y -qq --no-install-recommends xvfb xdotool x11-utils imagemagick libgl1-mesa-dri \
        libgl1 libegl1 libxkbcommon-x11-0 libxcursor1 libxi6 libx11-xcb1
    mkdir /tmp/x; cd /tmp/x
    case $file in
    *.AppImage)
        cp "$file" ./Platter.AppImage
        chmod +x ./Platter.AppImage # as INSTALL.md says; a download has lost it
        # A desktop that hooks into AppImages does so in containers too. It goes
        # by these three bytes, which nothing else needs.
        printf '\0\0\0' | dd of=Platter.AppImage bs=1 seek=8 conv=notrunc 2>/dev/null
        # There is no FUSE in a container.
        export APPIMAGE_EXTRACT_AND_RUN=1
        echo "runs: $(./Platter.AppImage --version)"; use ./Platter.AppImage ;;
    *)
        tar -xzf "$file"; cd platter-*; quiet ./install.sh
        use ~/.local/bin/platter
        quiet ./install.sh; echo "installed again: good"
        mine
        quiet ./install.sh --uninstall; [ ! -e ~/.local/bin/platter ] || wrong "the program is still there"; gone ;;
    esac ;;
*) wrong "this is none of the packages" ;;
esac
echo "all good"
