#!/bin/sh
# Let the tools of the desktops check the menu entry and the description of
# Platter as they are in the packages, and see whether the question for the
# password can be read. An error or a warning ends this with an error. One thing
# may be missing as long as nobody has decided on it: the address of the project
# (docs/RELEASING.md). For a release it may not.
#
# Usage: scripts/check-metadata.sh [vX.Y.Z]     a tag stands for a release
set -eu
. "$(dirname "$0")/lib.sh"
need appstreamcli desktop-file-validate python3
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
"$root/scripts/stage.sh" --system "$t"
desktop-file-validate "$t"/usr/share/applications/*.desktop
# polkit passes over a file that it cannot read, and names with other characters.
python3 - "$t"/usr/share/polkit-1/actions/*.policy <<'P'
import re, sys, xml.etree.ElementTree as xml

actions = xml.parse(sys.argv[1]).getroot().findall("action")
if not actions or not all(re.fullmatch(r"[A-Za-z0-9.-]+", a.get("id", "")) for a in actions):
    sys.exit("the policy has no action, or one with a name that polkit does not take")
P
later=
if [ $# = 0 ] && [ -z "$repository" ]; then
    later=--override=url-homepage-missing=info
    echo "note: there is no address of the project yet. A release will be refused without it" >&2
fi
appstreamcli validate --no-net ${later:+"$later"} "$t"/usr/share/metainfo/*.xml
