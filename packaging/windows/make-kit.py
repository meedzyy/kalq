"""Assemble the Windows kit folder "Kalq" and its zip from three built programs.

    python packaging/windows/make-kit.py --bin target/x86_64-pc-windows-msvc/release --out dist-kit

The programs are only copied, never run. The output folder must not exist yet. Standard
library only, so it runs on any computer (the tests use fake programs on Linux).
"""
import argparse
import hashlib
from pathlib import Path
import shutil
import sys
import zipfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PROGRAMS = ("kalq.exe", "kalq-mcp.exe", "kalq-studio.exe")
# Files copied into "program" (path inside the source tree is kept).
NOTICES = ("LICENSE", "NOTICE", "THIRD-PARTY.md", "README.md",
           "crates/viz/assets/NOTICE", "crates/viz/assets/LICENSE",
           "crates/viz/assets/LICENSE-echarts-gl",
           "docs/what-is-kalq.html", "docs/known-limits.md", "docs/guide/how-to.html")
EXAMPLES = ("sales", "garden")
STAMP = (2026, 1, 1, 0, 0, 0)  # fixed, so the same input gives the same zip

MY_TABLES_README = """Your own tables
===============

This folder is a place for copies of your own files (for example CSV files).
Always work on copies, so your originals stay as they were.

Not tried yet: whether Kalq can open files from here. Until that has been tried
on a real Windows computer, treat this folder as a place to keep copies and
nothing more. The page "Start here" says what is known.
"""

MY_TABLES_PROJECT = "name: My tables\nversion: 1\ntables: []\nformulas: []\ncharts: []\n"


def crlf(text):
    return text.replace("\r\n", "\n").replace("\n", "\r\n").encode("utf-8")


def build(bin_dir, out, root=ROOT):
    bin_dir, out = Path(bin_dir), Path(out)
    for name in PROGRAMS:
        if not (bin_dir / name).is_file() or not (bin_dir / name).stat().st_size:
            raise SystemExit(f"missing or empty program: {bin_dir / name}")
    if out.exists():
        raise SystemExit(f"{out} already exists. Choose a new folder.")
    kit = out / "Kalq"
    program = kit / "program"
    program.mkdir(parents=True)
    for name in PROGRAMS:
        shutil.copy2(bin_dir / name, program / name)
    for rel in NOTICES:
        target = program / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        shutil.copy2(root / rel, target)
    skip = shutil.ignore_patterns(".*", "__pycache__", "*.pyc", "out", "cache", "raw")
    for name in EXAMPLES:
        shutil.copytree(root / "example-projects" / name, program / "example-projects" / name,
                        ignore=skip)
    (kit / "Start Kalq.bat").write_bytes(crlf((HERE / "Start Kalq.bat").read_text(encoding="utf-8")))
    shutil.copy2(HERE / "Start here.html", kit / "Start here.html")
    mine = kit / "My tables"
    mine.mkdir()
    (mine / "README.txt").write_bytes(crlf(MY_TABLES_README))
    (mine / "project.yaml").write_bytes(MY_TABLES_PROJECT.encode("utf-8"))
    archive = out / "Kalq-for-Windows.zip"
    with zipfile.ZipFile(archive, "w", zipfile.ZIP_DEFLATED) as z:
        for path in sorted(kit.rglob("*")):
            if path.is_file():
                info = zipfile.ZipInfo("Kalq/" + path.relative_to(kit).as_posix(), STAMP)
                info.compress_type = zipfile.ZIP_DEFLATED
                info.external_attr = 0o644 << 16
                z.writestr(info, path.read_bytes())
    digest = hashlib.sha256(archive.read_bytes()).hexdigest()
    (out / "Kalq-for-Windows.zip.sha256").write_text(f"{digest}  {archive.name}\n")
    return kit, archive


def main():
    ap = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    ap.add_argument("--bin", required=True, type=Path, help="folder with kalq.exe, kalq-mcp.exe, kalq-studio.exe")
    ap.add_argument("--out", required=True, type=Path, help="new folder to create")
    args = ap.parse_args()
    kit, archive = build(args.bin, args.out)
    print("Kit folder:", kit)
    print("Zip:", archive)


if __name__ == "__main__":
    sys.exit(main())
