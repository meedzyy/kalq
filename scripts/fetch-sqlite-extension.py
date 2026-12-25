#!/usr/bin/env python3
"""Fetch and verify the pinned DuckDB sqlite_scanner extension at release time.

Reads crates/engine/duckdb-extensions.json, finds the entry for --target, downloads
the official .gz archive, verifies both sha256_gz and the decompressed sha256
(fail closed), and installs both the extension binary and its licence text into:

    <stage>/duckdb-extensions/<duckdb_version>/<platform>/sqlite_scanner.duckdb_extension
    <stage>/duckdb-extensions/<duckdb_version>/<platform>/LICENSE-sqlite_scanner.txt

For platforms listed as "unavailable" in the manifest, prints a notice and exits 0
without writing any extension file (Kalq's README and runtime error report that
SQLite import is unavailable on those platforms).
"""

from __future__ import annotations

import argparse
import gzip
import hashlib
import json
import pathlib
import re
import shutil
import sys
import tempfile
import urllib.request
from urllib.parse import urlsplit

MAX_GZ_BYTES = 64 * 1024 * 1024
MAX_RAW_BYTES = 128 * 1024 * 1024


def sha256_hex(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def is_valid_sha256(value: object) -> bool:
    return (
        isinstance(value, str)
        and len(value) == 64
        and all(c in "0123456789abcdef" for c in value)
    )


def path_component(value: str) -> str:
    if (
        not isinstance(value, str)
        or not re.fullmatch(r"[A-Za-z0-9_-][A-Za-z0-9._-]*", value)
        or ".." in value
    ):
        raise ValueError(f"invalid manifest path component: {value!r}")
    return value


def validate_url(url: str) -> None:
    parts = urlsplit(url)
    if (parts.scheme, parts.netloc) != ("https", "extensions.duckdb.org"):
        raise ValueError(f"invalid DuckDB extension origin: {url}")


class SameOriginRedirect(urllib.request.HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        validate_url(newurl)
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def download_bytes(url: str, max_bytes: int) -> bytes:
    validate_url(url)
    req = urllib.request.Request(url, headers={"User-Agent": "kalq-release-fetcher/1"})
    opener = urllib.request.build_opener(SameOriginRedirect())
    with opener.open(req, timeout=120) as resp:
        chunks: list[bytes] = []
        total = 0
        while True:
            chunk = resp.read(65536)
            if not chunk:
                break
            total += len(chunk)
            if total > max_bytes:
                raise ValueError(f"download exceeded size limit ({max_bytes} bytes): {url}")
            chunks.append(chunk)
    return b"".join(chunks)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--target", required=True, help="Rust target triple from release matrix")
    parser.add_argument("--stage", required=True, help="Release staging directory (<bin dir>)")
    parser.add_argument(
        "--manifest",
        default=None,
        help="Path to duckdb-extensions.json (default: crates/engine/duckdb-extensions.json)",
    )
    local = parser.add_mutually_exclusive_group()
    local.add_argument("--local-raw", type=pathlib.Path, help="Stage an unpacked offline test fixture")
    local.add_argument(
        "--local-gz",
        default=None,
        help="Read the .gz file from a local path instead of downloading (for offline testing)",
    )
    args = parser.parse_args()

    repo_root = pathlib.Path(__file__).resolve().parent.parent
    manifest_path = (
        pathlib.Path(args.manifest)
        if args.manifest
        else repo_root / "crates" / "engine" / "duckdb-extensions.json"
    )
    manifest = json.loads(manifest_path.read_text(encoding="utf-8"))
    duckdb_version = path_component(manifest["duckdb_version"])
    license_rel = manifest["license_file"]
    if license_rel != "packaging/LICENSE-sqlite_scanner.txt":
        raise ValueError("invalid sqlite_scanner licence path")
    license_src = repo_root / license_rel
    if not license_src.is_file():
        print(f"error: licence file missing: {license_src}", file=sys.stderr)
        return 1

    entries = [p for p in manifest["platforms"] if p.get("rust_target") == args.target]
    if len(entries) != 1:
        print(
            f"error: expected exactly 1 manifest entry for target '{args.target}', found {len(entries)}",
            file=sys.stderr,
        )
        return 1

    entry = entries[0]
    platform = path_component(entry["platform"])
    status = entry.get("status")
    if status == "unavailable":
        reason = entry.get("reason", "no pinned sha256 available")
        print(
            f"note: SQLite extension unavailable for {args.target} ({platform}): {reason}",
            file=sys.stderr,
        )
        return 0
    if status != "pinned":
        print(f"error: unknown manifest status '{status}' for {args.target}", file=sys.stderr)
        return 1

    url = entry.get("url", "")
    expected_gz = entry.get("sha256_gz", "")
    expected_raw = entry.get("sha256", "")
    filename = path_component(entry["filename"])
    validate_url(url)
    if not (is_valid_sha256(expected_gz) and is_valid_sha256(expected_raw)):
        print(f"error: invalid sha256 pin in manifest for {args.target}", file=sys.stderr)
        return 1

    if args.local_raw is not None:
        with args.local_raw.open("rb") as source:
            raw_bytes = source.read(MAX_RAW_BYTES + 1)
    else:
        if args.local_gz:
            gz_bytes = pathlib.Path(args.local_gz).read_bytes()
        else:
            print(f"fetching {url} ...", file=sys.stderr)
            gz_bytes = download_bytes(url, MAX_GZ_BYTES)

        actual_gz = sha256_hex(gz_bytes)
        if actual_gz != expected_gz:
            print(
                f"error: .gz sha256 mismatch for {args.target} ({platform}): "
                f"expected {expected_gz}, got {actual_gz}",
                file=sys.stderr,
            )
            return 1

        raw_bytes = gzip.decompress(gz_bytes)
    if len(raw_bytes) > MAX_RAW_BYTES:
        print(
            f"error: decompressed extension exceeds size limit ({MAX_RAW_BYTES} bytes)",
            file=sys.stderr,
        )
        return 1

    actual_raw = sha256_hex(raw_bytes)
    if actual_raw != expected_raw:
        print(
            f"error: decompressed sha256 mismatch for {args.target} ({platform}): "
            f"expected {expected_raw}, got {actual_raw}",
            file=sys.stderr,
        )
        return 1

    dest_dir = pathlib.Path(args.stage) / "duckdb-extensions" / duckdb_version / platform
    dest_dir.mkdir(parents=True, exist_ok=True)
    dest_ext = dest_dir / filename
    tmp = tempfile.NamedTemporaryFile(dir=dest_dir, delete=False)
    tmp_path = pathlib.Path(tmp.name)
    try:
        with tmp:
            tmp.write(raw_bytes)
        tmp_path.chmod(0o644)
        tmp_path.replace(dest_ext)
    finally:
        tmp_path.unlink(missing_ok=True)
    if args.local_raw is None:
        shutil.copy2(license_src, dest_dir / "LICENSE-sqlite_scanner.txt")

    print(
        f"verified and staged {dest_ext} (sha256={actual_raw})",
        file=sys.stderr,
    )
    return 0


if __name__ == "__main__":
    try:
        raise SystemExit(main())
    except (KeyError, OSError, ValueError) as error:
        raise SystemExit(f"error: {error}") from None
