#!/bin/sh
# Run the tests that need a drive which no longer answers, such as a server that
# is gone: a FUSE file system that nobody serves. Only the tests can see it, and
# it is gone with them. Needs bubblewrap ("bwrap") and Python, no root.
set -eu
cd "$(dirname "$0")/.."
command -v bwrap >/dev/null || { echo "Install bubblewrap first." >&2; exit 1; }
[ -w /dev/fuse ] || { echo "/dev/fuse is needed." >&2; exit 1; }
built=$(cargo test --no-run --test hung --message-format=short 2>&1) || { echo "$built" >&2; exit 1; }
bin=$(echo "$built" | sed -n 's/.*(\(.*\/deps\/hung-[^)]*\)).*/\1/p')
[ -x "$bin" ] || { echo "the test was not found" >&2; exit 1; }
# Only the mounting has the right to mount. The tests run as you.
exec bwrap --unshare-user --cap-add CAP_SYS_ADMIN --bind / / --dev-bind /dev /dev --tmpfs /mnt \
    python3 -I -c '
import ctypes, os, sys
libc = ctypes.CDLL(None, use_errno=True)
os.mkdir("/mnt/hung")
fd = os.open("/dev/fuse", os.O_RDWR)
o = f"fd={fd},rootmode=40000,user_id={os.getuid()},group_id={os.getgid()}"
if libc.mount(b"nobody", b"/mnt/hung", b"fuse", 0, o.encode()):
    sys.exit("mount: " + os.strerror(ctypes.get_errno()))
libc.prctl(47, 4, 0, 0, 0)  # PR_CAP_AMBIENT_CLEAR_ALL: no more rights from here on
os.set_inheritable(fd, True)  # as soon as it is closed, the drive answers with errors
os.environ["PLATTER_HUNG"] = "/mnt/hung"
os.execv(sys.argv[1], sys.argv[1:])
' "$bin" --test-threads=1 "$@"
