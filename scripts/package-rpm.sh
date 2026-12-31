#!/bin/sh
# dist/platter-VERSION-1.ARCH.rpm for Fedora, openSUSE, Rocky, Alma and the like.
set -eu
. "$(dirname "$0")/lib.sh"
need rpmbuild
t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
"$root/scripts/stage.sh" --system "$t/p"
mkdir -p "$dist"
rpmbuild -bb --quiet --target "$arch" \
    --define "_topdir $t/rpm" --define "_rpmdir $t/out" --define "_buildhost localhost" \
    --define "_binary_payload w9.xzdio" --define "use_source_date_epoch_as_buildtime 1" \
    --define "clamp_mtime_to_source_date_epoch 1" \
    --define "ver $tilde" --define "lic ${license:-LicenseRef-Undecided}" --define "staged $t/p" \
    --define "day $(LC_ALL=C date -u -d "@$SOURCE_DATE_EPOCH" '+%a %b %d %Y')" \
    --define "packager_line $(cat "$root/packaging/deb/maintainer")" \
    ${repository:+--define "home $repository"} "$root/packaging/rpm/platter.spec" >&2
cp "$t/out/$arch/platter-$tilde-1.$arch.rpm" "$dist/platter-$version-1.$arch.rpm"
echo "$dist/platter-$version-1.$arch.rpm"
