#!/usr/bin/env python3
"""Collect the licences of everything that is compiled into Platter.

Their authors ask for this text to go along with the program. The same text is
written once, with the names of all the crates it is for.

Usage: scripts/third-party.py OUTPUT
"""
import json
import pathlib
import subprocess
import sys

root = pathlib.Path(__file__).resolve().parent.parent
arch = subprocess.run(["uname", "-m"], capture_output=True, text=True, check=True).stdout.strip()
meta = json.loads(
    subprocess.run(
        ["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", f"{arch}-unknown-linux-gnu"],
        cwd=root, capture_output=True, text=True, check=True,
    ).stdout
)
packages = {p["id"]: p for p in meta["packages"]}
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}

# What is only needed for tests does not end up in the program.
seen, todo = set(), [meta["resolve"]["root"]]
while todo:
    i = todo.pop()
    if i in seen:
        continue
    seen.add(i)
    todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]
seen.discard(meta["resolve"]["root"])

texts, silent = {}, []
for p in sorted((packages[i] for i in seen), key=lambda p: (p["name"], p["version"])):
    name = f"{p['name']} {p['version']} ({p['license'] or 'see its licence file'})"
    here = pathlib.Path(p["manifest_path"]).parent
    files = [f for f in sorted(here.iterdir()) if f.is_file() and f.name.upper().startswith(("LICEN", "COPYING", "NOTICE", "UNLICENSE"))]
    if not files:
        silent.append(f"{name}  {p['repository'] or ''}".rstrip())
    for f in files:
        texts.setdefault(f.read_text(errors="replace").strip(), []).append(name)

out = pathlib.Path(sys.argv[1])
out.parent.mkdir(parents=True, exist_ok=True)
line = "=" * 78
with out.open("w") as o:
    o.write(f"Platter contains the work of others. These {len(seen)} libraries are part of it.\n")
    for text, names in sorted(texts.items(), key=lambda t: (-len(t[1]), t[1])):
        o.write(f"\n{line}\n" + "\n".join(dict.fromkeys(names)) + f"\n{line}\n\n{text}\n")
    if silent:
        o.write(f"\n{line}\nThese name their licence but bring no text of it:\n{line}\n\n" + "\n".join(silent) + "\n")
print(f"{out}: {len(seen)} libraries, {len(texts)} different texts, {len(silent)} without one")
