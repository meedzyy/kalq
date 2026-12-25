#!/usr/bin/env python3
"""Write THIRD-PARTY.md: every Rust library in the three programs, with its licence texts.

Run from the repository root after `cargo fetch --locked`. Reads local files only.
With `--check` it writes nothing and exits 1 when THIRD-PARTY.md differs from what it would write.
"""
import collections
import json
import pathlib
import re
import subprocess
import sys

PROGRAMS = ["-p", "kalq-cli", "-p", "kalq-mcp", "-p", "kalq-server"]
NAMES = re.compile(r"^(licen[cs]e|copying|notice|unlicense|copyright)", re.I)


def cargo(*args):
    return subprocess.run(["cargo", *args, "--offline", "--locked"],
                          check=True, capture_output=True, text=True).stdout


tree = cargo("tree", *PROGRAMS, "--features", "kalq-engine/bundled", "-e", "normal,build",
             "--target", "all", "--prefix", "none", "--format", "{p}")
used = set()
for line in tree.splitlines():
    parts = line.split()
    if len(parts) > 1:
        used.add((parts[0], parts[1].removeprefix("v")))

rows, texts, missing = [], collections.defaultdict(list), []
for p in json.loads(cargo("metadata", "--format-version", "1"))["packages"]:
    if p["source"] is None or (p["name"], p["version"]) not in used:
        continue
    label = f'{p["name"]} {p["version"]}'
    rows.append((label, p["license"] or "see its licence file", p["repository"] or ""))
    folder = pathlib.Path(p["manifest_path"]).parent
    found = [f for f in sorted(folder.iterdir()) if f.is_file() and NAMES.match(f.name)]
    for f in found:
        text = "\n".join(l.rstrip() for l in f.read_text(errors="replace").strip().splitlines())
        texts[text].append(label)
    if not found:
        missing.append(label)

out = ["# Third-party software in Kalq", "",
       f"The Kalq programs include these {len(rows)} Rust libraries. The licence texts follow the table.",
       "Charts, maps and the DuckDB engine are covered in NOTICE.", "",
       "| Library | Licence | Source |", "|---|---|---|"]
out += [f"| {a} | {b} | {c} |" for a, b, c in sorted(rows)]
if missing:
    out += ["", "These packages ship no licence file of their own, so only the licence they declare is listed: "
            + ", ".join(sorted(missing)) + "."]
for text, who in sorted(texts.items(), key=lambda t: sorted(t[1])):
    fence = "`" * max(3, 1 + max((len(m) for m in re.findall(r"`+", text)), default=0))
    out += ["", "## " + ", ".join(sorted(set(who))), "", fence + "text", text, fence]
text_out = "\n".join(out) + "\n"
target = pathlib.Path("THIRD-PARTY.md")
if "--check" in sys.argv[1:]:
    if not target.exists() or target.read_text() != text_out:
        print("THIRD-PARTY.md is out of date: run scripts/third-party.py")
        sys.exit(1)
    print("THIRD-PARTY.md is up to date:", len(rows), "libraries")
else:
    target.write_text(text_out)
    print(len(rows), "libraries,", len(texts), "texts,", len(missing), "without a file")
