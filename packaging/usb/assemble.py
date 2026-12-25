"""Assemble portable Kalq media from one release without running its binaries."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import shutil
import stat
import sys
import tarfile
import tempfile
import zipfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
TARGETS = {
    "x86_64-pc-windows-msvc": "Windows",
    "aarch64-apple-darwin": "Mac (Apple chip)",
    "x86_64-apple-darwin": "Mac (Intel)",
    "x86_64-unknown-linux-gnu": "Linux",
    "aarch64-unknown-linux-gnu": "Linux/arm64",
}


def sqlite_files(target):
    """Return only the two members permitted by the matching source tag."""
    manifest = json.loads((ROOT / "crates/engine/duckdb-extensions.json").read_text(encoding="utf-8"))
    entries = [item for item in manifest["platforms"] if item["rust_target"] == target]
    if len(entries) != 1:
        raise ValueError(f"Expected one SQLite manifest entry for {target}")
    pin = entries[0]
    if pin["status"] == "unavailable":
        return {}
    filename = "sqlite_scanner.duckdb_extension"
    licence = "LICENSE-sqlite_scanner.txt"
    if (pin["status"] != "pinned" or pin.get("filename") != filename
            or manifest.get("license_file") != "packaging/" + licence
            or not re.fullmatch("[0-9a-f]{64}", pin.get("sha256", ""))):
        raise ValueError(f"Invalid SQLite pin for {target}")
    version, platform = manifest["duckdb_version"], pin["platform"]
    for part in (version, platform):
        if not re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9._-]*", part) or ".." in part:
            raise ValueError(f"Invalid SQLite directory for {target}")
    folder = f"duckdb-extensions/{version}/{platform}"
    notice = (ROOT / "packaging" / licence).read_bytes()
    return {f"{folder}/{filename}": pin["sha256"],
            f"{folder}/{licence}": hashlib.sha256(notice).hexdigest()}


def unpack(path, dest, target):
    dest.mkdir(parents=True, exist_ok=True)
    windows = target == "x86_64-pc-windows-msvc"
    top = path.name.removesuffix(".zip" if windows else ".tar.gz")
    # Output paths come only from this allowlist, never from archive member names.
    files = {name + (".exe" if windows else ""): None
             for name in ("kalq", "kalq-mcp", "kalq-studio")}
    files.update(sqlite_files(target))
    wanted = {top + "/" + rel: (rel, digest) for rel, digest in files.items()}
    missing = set(wanted)
    with (zipfile.ZipFile(path) if windows else tarfile.open(path, "r|gz")) as archive:
        for info in archive.infolist() if windows else archive:
            member = info.filename if windows else info.name
            if member not in wanted:
                continue
            if member not in missing:
                raise ValueError("Duplicate archive member: " + member)
            if windows:
                regular = not info.is_dir() and stat.S_IFMT(info.external_attr >> 16) in (0, stat.S_IFREG)
            else:
                regular = info.isfile()
            if not regular:
                raise ValueError("Expected a regular file: " + member)
            missing.remove(member)
            rel, digest = wanted[member]
            output = dest / rel
            output.parent.mkdir(parents=True, exist_ok=True)
            src = archive.open(info) if windows else archive.extractfile(info)
            with src, output.open("xb") as stream:
                shutil.copyfileobj(src, stream)
            if not output.stat().st_size:
                raise ValueError("Empty archive member: " + member)
            if digest is not None:
                with output.open("rb") as stream:
                    if hashlib.file_digest(stream, "sha256").hexdigest() != digest:
                        raise ValueError("Incorrect SQLite file checksum: " + member)
            elif not windows:
                output.chmod(0o755)
    if missing:
        raise ValueError(f"{path.name} is missing {sorted(missing)}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--from", dest="source", required=True, type=Path, metavar="DIR")
    parser.add_argument("--out", required=True, type=Path, metavar="DIR")
    parser.add_argument("--allow-unverified", action="store_true",
                        help="Allow missing SHA256SUMS with a warning.")
    args = parser.parse_args()
    destination = args.out / "Kalq-USB"
    if destination.exists():
        parser.error(f"{destination} already exists. Choose a new output folder.")
    for directory in ("docs", "example-projects"):
        if (ROOT / directory) in destination.resolve().parents:
            parser.error("Choose an output folder outside the source docs and example projects.")
    candidates = {}
    for target, folder in TARGETS.items():
        suffix = "-" + target + (".zip" if folder == "Windows" else ".tar.gz")
        candidates[target] = suffix, list(args.source.glob("kalq-v*" + suffix))
    if not any(matches for _, matches in candidates.values()):
        parser.error(f"No Kalq release archives found in {args.source}.")
    sums = args.source / "SHA256SUMS"
    expected = None
    if sums.exists():
        expected = {}
        for line in sums.read_text().splitlines():
            if line.strip():
                digest, filename = line.split(maxsplit=1)
                expected[filename.lstrip("*")] = digest
    elif args.allow_unverified:
        print("Warning: no SHA256SUMS supplied. Archive integrity is unverified.", file=sys.stderr)
    else:
        parser.error("Missing SHA256SUMS. Supply it or explicitly pass --allow-unverified.")
    version = None
    args.out.mkdir(parents=True, exist_ok=True)
    with tempfile.TemporaryDirectory(dir=args.out) as tmp:
        stage = Path(tmp)
        for target, folder in TARGETS.items():
            windows = folder == "Windows"
            suffix, matches = candidates[target]
            if not matches:     # the stick covers only the computers whose archives were supplied
                continue
            if len(matches) != 1:
                parser.error("Expected one release archive ending in " + suffix)
            path = matches[0]
            tag = path.name.removesuffix(suffix)
            if version and version != tag:
                parser.error("Use archives from a single version.")
            version = tag
            if expected is not None:
                with path.open("rb") as stream:
                    digest = hashlib.file_digest(stream, "sha256").hexdigest()
                if expected.get(path.name) != digest:
                    parser.error("Missing or incorrect checksum for " + path.name)
            try:
                unpack(path, stage / folder, target)
            except (OSError, ValueError, KeyError, TypeError, tarfile.TarError, zipfile.BadZipFile) as exc:
                parser.error(f"{path.name}: {exc}")
            if windows:
                launcher = "Start Kalq Studio.bat"
                (stage / folder / launcher).write_bytes(
                    (HERE / launcher).read_text().replace("\n", "\r\n").encode())
            elif folder.startswith("Mac"):
                launcher = "Start Kalq Studio.command"
                shutil.copy2(HERE / launcher, stage / folder)
                (stage / folder / launcher).chmod(0o755)
        for file in ("THIRD-PARTY.md", "crates/viz/assets/NOTICE",
                     "crates/viz/assets/LICENSE", "crates/viz/assets/LICENSE-echarts-gl",
                     "LICENSE", "NOTICE", "README.md", "CHANGELOG.md", "CONTRIBUTING.md",
                     "CODE_OF_CONDUCT.md", "SECURITY.md", "packaging/usb/README.md",
                     "crates/plugins/ABI.md", "crates/plugins/examples/finance-udf/plugin.toml",
                     "crates/plugins/examples/finance-udf/plugin.wat",
                     "crates/plugins/examples/finance-udf/plugin.wasm"):
            (stage / file).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(ROOT / file, stage / file)
        screenshots = Path("crates/server/tests/e2e/screenshots")
        (stage / screenshots).mkdir(parents=True)
        for shot in (ROOT / screenshots).glob("0[1-4]*.png"):
            shutil.copy2(shot, stage / screenshots)
        shutil.copy2(HERE / "START-HERE.html", stage)
        # Only distribute committed examples from a clean checkout, never local download caches.
        ignore_common = shutil.ignore_patterns(".*", "__pycache__", "*.pyc", "raw", "cache", "out", "site")
        examples = ROOT / "example-projects"
        byod = set((examples / "_shared/bring-your-own-data.txt").read_text().splitlines())

        def ignore(directory, names):
            skipped = ignore_common(directory, names)
            path = Path(directory)
            if path.is_relative_to(examples) and path != examples:
                relative = path.relative_to(examples)
                if relative.parts[0] in byod:
                    skipped.update({"findings.json", "VALIDATION.md", "validation.json"})
                    if "kalq-project" in relative.parts:
                        skipped.update(shutil.ignore_patterns("*.csv", "*.parquet", "*.json")(directory, names))
            return skipped

        for directory in ("docs", "example-projects"):
            shutil.copytree(ROOT / directory, stage / directory, ignore=ignore)
        stage.rename(destination)
    print("Ready:", destination)


if __name__ == "__main__":
    try:
        main()
    except OSError as exc:
        sys.exit(f"Could not prepare Kalq-USB: {exc}")
