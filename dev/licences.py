#!/usr/bin/python3
"""Prints the licences of everything that is inside the programs: our own, and those of the libraries, as they ask for it."""
import json, pathlib, re, subprocess

root = pathlib.Path(__file__).resolve().parent.parent
TARGET = "x86_64-unknown-linux-gnu"
meta = json.loads(subprocess.check_output(["cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", TARGET], cwd=root))
named = re.compile(r"licen[cs]e|copying|copyright|notice|unlicense", re.I)
# What only builds or tests is not in the programs.
nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
seen, todo = set(), list(meta["workspace_members"])
while todo:
    if (i := todo.pop()) not in seen:
        seen.add(i)
        todo += [d["pkg"] for d in nodes[i]["deps"] if any(k["kind"] is None for k in d["dep_kinds"])]

told = {}
def part(title, files):
    print("=" * 100, title, "=" * 100, sep="\n")
    for f in files:
        text = f.read_text(errors="replace").strip()
        # Many have the same one, word for word.
        first = told.setdefault(" ".join(text.split()), title.split(":")[0])
        print(f"\n--- {f.name}\n\n" + (text if first == title.split(":")[0] else f"The same text as under {first}.") + "\n")

part("Smooth Desktop for Ubuntu: GPL-3.0", [root / "LICENSE"])
part("The explorer and the task manager follow WinRust: MIT OR Apache-2.0", sorted((root / "licenses/winrust").iterdir()))
part("Typefaces and icons", sorted(root.glob("crates/*/fonts/LICENSE*")))
for p in sorted((p for p in meta["packages"] if p["id"] in seen and p["source"]), key=lambda p: (p["name"], p["version"])):
    at = pathlib.Path(p["manifest_path"]).parent
    by = ", ".join(re.sub(r"\s*<[^>]*>", "", a) for a in p["authors"])
    title = f'{p["name"]} {p["version"]}: {p["license"]}' + (f"\n{by}" if by else "") + (f'\n{p["repository"]}' if p["repository"] else "")
    part(title, sorted(f for f in at.iterdir() if f.is_file() and named.match(f.name)))
