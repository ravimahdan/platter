#!/bin/sh
# Connect to an SSH server and to a Windows share, and copy there and back. The
# servers, the service of the desktop and the test run together in a container
# that is thrown away, so no key and no password of yours is in reach.
#
# Usage: scripts/test-servers.sh        needs Docker, and the network the first time
set -eu
cd "$(dirname "$0")/.."
built=$(cargo test --no-run --test servers --message-format=short 2>&1) || { echo "$built" >&2; exit 1; }
bin=$(echo "$built" | sed -n 's/.*(\(.*\/servers-[^)]*\)).*/\1/p')
[ -x "$bin" ] || { echo "the test was not found" >&2; exit 1; }
image=${IMAGE:-ubuntu:24.04}
docker build -q -t platter-servers - >/dev/null <<D
FROM $image
RUN apt-get update -qq && DEBIAN_FRONTEND=noninteractive apt-get install -y -qq --no-install-recommends \
    openssh-server openssh-client samba gvfs gvfs-backends gvfs-fuse gvfs-daemons fuse3 dbus libglib2.0-bin >/dev/null
RUN mkdir -p /run/sshd /srv/share && useradd -m tester && chown tester /srv/share && echo tester:made-up-7 | chpasswd && \
    printf 'made-up-7\nmade-up-7\n' | smbpasswd -s -a tester && useradd -m me && \
    printf '[share]\npath = /srv/share\nread only = no\n' >> /etc/samba/smb.conf
D
bin=$(readlink -f "$bin")
# Not by 127.0.0.1: the key of this computer itself is not asked about.
exec docker run --rm --device /dev/fuse --cap-add SYS_ADMIN --security-opt apparmor=unconfined \
    -v "$bin:/servers:ro" platter-servers sh -c '
    /usr/sbin/sshd; smbd -D; me=$(hostname -i); mkdir -m 700 /run/me; chown me /run/me; sleep 1
    exec su me -c "XDG_RUNTIME_DIR=/run/me TMPDIR=/tmp LC_ALL=C.UTF-8 PLATTER_SERVER_PASSWORD=made-up-7 \
        PLATTER_SERVERS=\"sftp://tester@$me/home/tester smb://tester@$me/share\" \
        dbus-run-session -- /servers --nocapture --test-threads=1"'
