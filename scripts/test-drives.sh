#!/bin/sh
# Try the work on files on drives with other file systems, on one that is pulled
# out, and with the power cut in the middle: in virtual machines that are thrown
# away, on disk images in a temporary folder. No drive of this computer is
# touched, and no root is needed.
#
# Usage: scripts/test-drives.sh [all | drives | pull | slow | power]
#
# Needs QEMU with KVM, a static busybox, cpio, zstd, the programs that make the
# file systems, and a kernel that you may read: KERNEL=FILE, by default the one
# that runs. Its modules have to be in /lib/modules. On Ubuntu, only root may
# read /boot/vmlinuz-*; `apt-get download linux-image-$(uname -r)` gets a copy.
set -eu
cd "$(dirname "$0")/.."
what=${1:-all}
kernel=${KERNEL:-/boot/vmlinuz-$(uname -r)}
PATH=$PATH:/usr/sbin:/sbin
for p in qemu-system-x86_64 busybox cpio zstd modprobe mkfs.vfat mkfs.exfat mkntfs mkfs.btrfs mkfs.xfs mke2fs strip; do
    command -v "$p" >/dev/null || { echo "$p is needed" >&2; exit 1; }
done
[ -r "$kernel" ] || { echo "$kernel cannot be read. Say which kernel with KERNEL=FILE" >&2; exit 1; }
[ -w /dev/kvm ] || { echo "/dev/kvm is needed" >&2; exit 1; }
version=$(basename "$kernel" | sed 's/^vmlinuz-//')
built=$(cargo test --no-run --test drives --message-format=short 2>&1) || { echo "$built" >&2; exit 1; }
bin=$(echo "$built" | sed -n 's/.*(\(.*\/drives-[^)]*\)).*/\1/p')
[ -x "$bin" ] || { echo "the test was not found" >&2; exit 1; }

t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
# ---------------------------------------------- a system with only this in it
r=$t/root
mkdir -p "$r/bin" "$r/lib64" "$r/modules" "$r/etc" "$r/proc" "$r/sys" "$r/dev" "$r/tmp" "$r/mnt" "$r/run"
cp "$(command -v busybox)" "$r/bin/busybox"
strip -o "$r/bin/drives" "$bin"
ldd "$bin" | grep -o '/[^ ]*' | sort -u | while read -r l; do mkdir -p "$r$(dirname "$l")"; cp -L "$l" "$r$l"; done
echo 'root:x:0:0::/:/bin/sh
me:x:1000:1000::/tmp:/bin/sh' > "$r/etc/passwd"
n=100
for m in nls_utf8 nls_iso8859-1 exfat ntfs3 btrfs xfs usb-storage uas; do
    modprobe -S "$version" --show-depends "$m" 2>/dev/null | sed -n 's/^insmod \([^ ]*\).*/\1/p' | while read -r f; do
        b=$(basename "$f" | sed 's/\.ko.*//')
        ls "$r/modules/"*"-$b.ko" >/dev/null 2>&1 && continue
        c=$(find "$r/modules" -type f | wc -l)
        case $f in *.zst) zstd -dcq "$f" ;; *) cat "$f" ;; esac > "$r/modules/$((n + c))-$b.ko"
    done
done
cat > "$r/init" <<'I'
#!/bin/busybox sh
/bin/busybox --install -s /bin
export PATH=/bin
mount -t proc p /proc; mount -t sysfs s /sys; mount -t devtmpfs d /dev
mkdir -p /dev/shm; mount -t tmpfs -o mode=1777 s /dev/shm; mount -t tmpfs -o mode=1777,size=70% t /tmp
for m in /modules/*.ko; do insmod "$m" 2>/dev/null; done
sleep 1
all=
for d in $(sed -n 's/.*drives=\([^ ]*\).*/\1/p' /proc/cmdline | tr , ' '); do
    dev=${d%:*} fs=${d#*:} at=/mnt/${d%:*}
    mkdir -p "$at"
    # A stick takes a moment to be found.
    for _ in $(seq 100); do [ ! -b "/dev/$dev" ] || break; usleep 100000; done
    case $fs in
        vfat) o=uid=1000,gid=1000,utf8=1 ;;
        exfat | ntfs3) o=uid=1000,gid=1000 ;;
        *) o=noatime ;;
    esac
    # And another one, on a busy computer, until it can be read.
    for _ in $(seq 50); do ! mount -t "$fs" -o "$o" "/dev/$dev" "$at" || break; usleep 100000; done
    grep -q " $at " /proc/mounts || echo "FAILED: mounting $fs"
    case $fs in vfat | exfat | ntfs3) ;; *) chown 1000:1000 "$at" ;; esac
    all=$all${all:+:}$at
done
export HOME=/tmp TMPDIR=/tmp RUST_BACKTRACE=0
case $(cat /proc/cmdline) in
*do=drives*)
    # Forget everything about files, again and again.
    (while :; do echo 3 > /proc/sys/vm/drop_caches; usleep 20000; done) 2>/dev/null &
    export PLATTER_DRIVES=$all
    su me -s /bin/sh -c "exec drives --test-threads=1 --nocapture ";;
*do=pull*)
    export PLATTER_STICK=$all PLATTER_PULL=/tmp/pull
    (while [ ! -e /tmp/pull ]; do usleep 1000; done; echo 1 > /sys/block/sda/device/delete) &
    su me -s /bin/sh -c "exec drives --test-threads=1 --nocapture pulled_out" ;;
*do=slow*)
    # As the desktop does with sticks: everything is written when a file is closed.
    mount -o remount,flush "$all"
    export PLATTER_SLOW=$all
    su me -s /bin/sh -c "exec drives --test-threads=1 --nocapture slow_stick" ;;
*do=cut* | *do=look*)
    export PLATTER_POWER=$(sed -n 's/.*do=\([a-z]*\).*/\1/p' /proc/cmdline):$all
    export PLATTER_DONE=$(sed -n 's/.*done=\([0-9]*\).*/\1/p' /proc/cmdline)
    su me -s /bin/sh -c "exec drives --test-threads=1 --nocapture power_cut" ;;
esac
echo "ENDED $?"
sync; poweroff -f
I
chmod +x "$r/init"
(cd "$r" && find . | cpio -o -H newc --quiet) | zstd -1 -q -T0 > "$t/initrd"

make() { # FILE KIND MB
    truncate -s "$3M" "$1"
    case $2 in
        vfat) mkfs.vfat -F 32 "$1" ;;
        exfat) mkfs.exfat "$1" ;;
        ntfs3) mkntfs -F -Q "$1" ;;
        btrfs) mkfs.btrfs "$1" ;;
        xfs) mkfs.xfs "$1" ;;
        ext4) mke2fs -t ext4 "$1" ;;
    esac >/dev/null 2>&1
}
boot() { # COMMAND-LINE, then more for QEMU
    a=$1; shift
    qemu-system-x86_64 -enable-kvm -cpu host -smp 4 -m 2048 -nographic -no-reboot -net none \
        -kernel "$kernel" -initrd "$t/initrd" -append "console=ttyS0 quiet loglevel=0 panic=-1 $a" "$@" </dev/null 2>&1 | stdbuf -o0 tr -d '\r'
}
ended() { grep -q '^ENDED 0' "$1" && ! grep -q '^FAILED' "$1"; }
disk() { echo "-drive file=$1,format=raw,if=virtio,cache=writeback"; }
kinds="vfat exfat ntfs3 btrfs xfs ext4"

drives() { # KIND
    make "$t/d-$1" "$1" 500
    # shellcheck disable=SC2046 # several words
    boot "do=drives drives=vda:$1" $(disk "$t/d-$1") > "$t/drives-$1.log"
    ended "$t/drives-$1.log"
}
pull() { # KIND: a stick in a virtual USB port
    make "$t/p-$1" "$1" 500
    boot "do=pull drives=sda:$1" -device qemu-xhci -drive "file=$t/p-$1,format=raw,if=none,id=s" \
        -device usb-storage,drive=s > "$t/pull-$1.log"
    ended "$t/pull-$1.log" && grep -q 'pulled out after' "$t/pull-$1.log"
}
slow() { # KIND: a stick that takes 12 MB in a second
    make "$t/s-$1" "$1" 500
    boot "do=slow drives=sda:$1" -device qemu-xhci -device usb-storage,drive=s \
        -drive "file=$t/s-$1,format=raw,if=none,id=s,cache=none,throttling.bps-write=12000000" > "$t/slow-$1.log"
    ended "$t/slow-$1.log" && grep -q 'half after' "$t/slow-$1.log"
}
power() { # KIND, and after how many files the power goes
    f=$t/w-$1-$2
    make "$f-here" ext4 700; make "$f-there" "$1" 500
    # shellcheck disable=SC2046
    boot "do=cut drives=vda:ext4,vdb:$1" $(disk "$f-here") $(disk "$f-there") -pidfile "$f.pid" > "$f-1.log" &
    for _ in $(seq 6000); do ! grep -q "^DONE $2\$\|ENDED" "$f-1.log" 2>/dev/null || break; sleep 0.01; done
    # Off at once: what the machine has not written to its drives is lost.
    kill -KILL "$(cat "$f.pid")" || :
    wait
    # shellcheck disable=SC2046
    boot "do=look done=$2 drives=vda:ext4,vdb:$1" $(disk "$f-here") $(disk "$f-there") > "$t/power-$1-$2.log"
    # The driver for NTFS cannot always open its own drive after that. Then it is
    # repaired, as its owner would have to, and everything has to be there.
    if [ "$1" = ntfs3 ] && grep -q "FAILED: mounting ntfs3" "$t/power-$1-$2.log"; then
        ntfsfix -d "$f-there" >/dev/null || return 1
        echo "note:   ntfs3 $2 had to be repaired first" >> "$t/result"
        # shellcheck disable=SC2046
        boot "do=look done=$2 drives=vda:ext4,vdb:$1" $(disk "$f-here") $(disk "$f-there") > "$t/power-$1-$2.log"
    fi
    grep -q "^DONE $2\$" "$f-1.log" && ! grep -q '^ALL DONE' "$f-1.log" && grep -q '^LOOKED' "$t/power-$1-$2.log" &&
        ended "$t/power-$1-$2.log" || return 1
    # After many files, some of the originals have to be gone for good, or this
    # has not tried much.
    [ "$2" -lt 100 ] || [ "$(sed -n 's/^LOOKED: \([0-9]*\).*/\1/p' "$t/power-$1-$2.log")" -ge 20 ]
}
: > "$t/result"
try() { if "$@"; then echo "good:   $*"; else echo "FAILED: $*"; fi >> "$t/result"; }
for k in $kinds; do case $what in all | drives) try drives "$k" & ;; esac; done; wait
for k in vfat exfat ext4; do case $what in all | pull) try pull "$k" & ;; esac; done; wait
case $what in all | slow) try slow vfat ;; esac
for n in 3 120; do
    for k in $kinds; do case $what in all | power) try power "$k" "$n" & ;; esac; done; wait
done
[ -z "${LOGS:-}" ] || { mkdir -p "$LOGS"; cp "$t"/*.log "$LOGS/"; }
sort "$t/result"
! grep -q FAILED "$t/result" || { grep -h 'panicked' -A2 "$t"/*.log | cut -c1-400 | head -40; exit 1; }
grep -q good "$t/result"
