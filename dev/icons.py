#!/usr/bin/python3
"""Makes crates/kit/fonts/app-icons.ttf and crates/kit/src/icons.rs from crates/kit/icons.txt.

Needs python3-fonttools, and the font of https://github.com/microsoft/fluentui-system-icons (MIT), which it fetches once.
"""
import json, os, pathlib, subprocess, sys, urllib.request
from fontTools import subset
from fontTools.ttLib import TTFont

root = pathlib.Path(__file__).resolve().parent.parent
cache = pathlib.Path.home() / ".cache/smooth-icons"
cache.mkdir(parents=True, exist_ok=True)
base = "https://raw.githubusercontent.com/microsoft/fluentui-system-icons/main/fonts/"
for name in ("FluentSystemIcons-Regular.ttf", "FluentSystemIcons-Regular.json"):
    if not (cache / name).exists():
        urllib.request.urlretrieve(base + name, cache / name)
codes = json.loads((cache / "FluentSystemIcons-Regular.json").read_text())
icons, missing = [], []
for line in (root / "crates/kit/icons.txt").read_text().splitlines():
    if not line.strip() or line.startswith("#"):
        continue
    name, *segoe = line.split()
    found = next((codes[k] for s in (20, 24, 16, 28, 32) if (k := f"ic_fluent_{name}_{s}_regular") in codes), None)
    (icons.append((name, found, segoe)) if found else missing.append(name))
if missing:
    print("not in Fluent UI System Icons:", *missing, file=sys.stderr)
options = subset.Options(layout_features=[], name_IDs=[], notdef_outline=True, glyph_names=False)
font = TTFont(cache / "FluentSystemIcons-Regular.ttf")
cutter = subset.Subsetter(options)
cutter.populate(unicodes=[c for _, c, _ in icons])
cutter.subset(font)
names = font["name"]
names.names = []
whose = "Copyright (c) 2020 Microsoft Corporation. A subset of Fluent UI System Icons, MIT License."
for i, text in ((0, whose), (1, "Smooth App Icons"), (2, "Regular"), (4, "Smooth App Icons"), (6, "SmoothAppIcons")):
    names.setName(text, i, 3, 1, 0x409)
font.save(root / "crates/kit/fonts/app-icons.ttf")
icons.sort()
out = ["//! Made by `dev/icons.py` from `icons.txt`. Do not change it by hand.\n", f"pub(crate) const SIGNS: [(&str, char); {len(icons)}] = ["]
out += [f"    (\"{n}\", '\\u{{{c:X}}}')," for n, c, _ in icons]
out += ["];", ""]
(root / "crates/kit/src/icons.rs").write_text("\n".join(out))
print(len(icons), "signs,", os.path.getsize(root / "crates/kit/fonts/app-icons.ttf"), "bytes")
