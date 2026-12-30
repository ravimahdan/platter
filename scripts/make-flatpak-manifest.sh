#!/bin/sh
# The manifest for flatpak-builder and the list of libraries it needs, from
# Cargo.lock.
#
# Usage: scripts/make-flatpak-manifest.sh [ADDRESS OF THE SOURCE ARCHIVE]
#
# With the address of a release, for a store such as Flathub: dist/flatpak. What
# is there has to be the same as the archive in dist/.
# Without one, to try it out: dist/flatpak-local, with the archive next to it.
set -eu
. "$(dirname "$0")/lib.sh"
need python3 sha256sum
src=$dist/platter-$version.tar.gz
[ -f "$src" ] || "$root/scripts/package-source.sh" >&2
checksum=$(sha256sum < "$src" | cut -d' ' -f1)
if [ $# -gt 0 ]; then
    case $1 in https://?*.?*/?*) ;; *) die "an address that everybody can reach begins with https://" ;; esac
    need curl
    t=$(mktemp -d); trap 'rm -rf "$t"' EXIT
    curl --proto '=https' --tlsv1.2 -fsSL -o "$t/there" -- "$1" || die "nothing could be loaded from $1"
    [ "$(sha256sum < "$t/there" | cut -d' ' -f1)" = "$checksum" ] || die "what is at $1 is not the same as $src"
    out=$dist/flatpak source="url: $1"
    mkdir -p "$out"
else
    # Never the path of this computer, which has the name of its user in it.
    out=$dist/flatpak-local source="path: platter-$version.tar.gz"
    mkdir -p "$out"
    cp "$src" "$out/"
fi
python3 - "$root" "$out" "$id" "$source" "$checksum" <<'P'
import json, pathlib, sys, tomllib

root, out, app, source, checksum = pathlib.Path(sys.argv[1]), pathlib.Path(sys.argv[2]), *sys.argv[3:]
here = root / "packaging/flatpak"
options = [l.strip() for l in (here / "permissions").read_text().splitlines() if l.strip() and l[0] != "#"]
text = (here / "manifest.yml.in").read_text()
for k, v in {
    "@ID@": app,
    "@RUNTIME@": (here / "runtime").read_text().strip(),
    "@PERMISSIONS@": "\n".join("  - " + o for o in options),
    "@SOURCE@": source,
    "@SHA256@": checksum,
}.items():
    text = text.replace(k, v)
(out / f"{app}.yml").write_text(text)

vendor = "cargo/vendor"
sources = []
for p in tomllib.loads((root / "Cargo.lock").read_text())["package"]:
    if "source" not in p:
        continue
    if not p["source"].startswith("registry+"):
        sys.exit(f"{p['name']} does not come from crates.io")
    name = f"{p['name']}-{p['version']}"
    sources.append({
        "type": "archive", "archive-type": "tar-gzip", "sha256": p["checksum"], "dest": f"{vendor}/{name}",
        "url": f"https://static.crates.io/crates/{p['name']}/{name}.crate",
    })
    sources.append({
        "type": "inline", "dest": f"{vendor}/{name}", "dest-filename": ".cargo-checksum.json",
        "contents": json.dumps({"package": p["checksum"], "files": {}}),
    })
sources.append({
    "type": "inline", "dest": "cargo", "dest-filename": "config.toml",
    "contents": f'[source.crates-io]\nreplace-with = "vendored"\n[source.vendored]\ndirectory = "/run/build/platter/{vendor}"\n',
})
(out / "cargo-sources.json").write_text(json.dumps(sources, indent=1) + "\n")
P
echo "$out/$id.yml"
