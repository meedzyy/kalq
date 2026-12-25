"""Offline release and CI regressions. Run with python -m unittest discover -s scripts."""
import gzip
import hashlib
import importlib.util
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

ROOT = Path(__file__).resolve().parents[1]
FETCH = ROOT / "scripts/fetch-sqlite-extension.py"


class SqliteStaging(unittest.TestCase):
    def test_archive_permissions(self):
        raw = b"synthetic extension"
        archive = gzip.compress(raw)
        manifest = json.loads((ROOT / "crates/engine/duckdb-extensions.json").read_text(encoding="utf-8"))
        pin = next(p for p in manifest["platforms"] if p["status"] == "pinned")
        pin.update(sha256=hashlib.sha256(raw).hexdigest(), sha256_gz=hashlib.sha256(archive).hexdigest())
        with tempfile.TemporaryDirectory() as work:
            stage = Path(work)
            (stage / "manifest").write_text(json.dumps(manifest))
            (stage / "archive").write_bytes(archive)
            subprocess.run([sys.executable, str(FETCH), "--target", pin["rust_target"],
                            "--stage", work, "--manifest", str(stage / "manifest"),
                            "--local-gz", str(stage / "archive")], check=True, timeout=10)
            dest = stage / "duckdb-extensions" / manifest["duckdb_version"] / pin["platform"] / pin["filename"]
            self.assertEqual(dest.read_bytes(), raw)
            if os.name == "posix":
                self.assertEqual(stat.S_IMODE(dest.stat().st_mode), 0o644)

    def test_raw_fixture_is_verified_before_replacement(self):
        raw = b"synthetic sqlite scanner"
        manifest = json.loads((ROOT / "crates/engine/duckdb-extensions.json").read_text())
        pin = next(p for p in manifest["platforms"] if p["status"] == "pinned")
        pin["sha256"] = hashlib.sha256(raw).hexdigest()
        with tempfile.TemporaryDirectory() as work:
            stage = Path(work)
            fixture = stage / "fixture"
            fixture.write_bytes(raw)
            manifest_path = stage / "manifest.json"
            manifest_path.write_text(json.dumps(manifest))
            cmd = [sys.executable, str(FETCH), "--target", pin["rust_target"], "--stage", work,
                   "--manifest", str(manifest_path), "--local-raw", str(fixture)]
            dest = stage / "duckdb-extensions" / manifest["duckdb_version"] / pin["platform"] / pin["filename"]
            subprocess.run(cmd, check=True, timeout=10)
            self.assertEqual(dest.read_bytes(), raw)
            fixture.write_bytes(b"corrupt")
            failure = subprocess.run(cmd, capture_output=True, text=True, timeout=10)
            self.assertNotEqual(failure.returncode, 0)
            self.assertIn("sha256 mismatch", failure.stderr)
            self.assertEqual(dest.read_bytes(), raw)
            fixture.write_bytes(raw)
            subprocess.run(cmd, check=True, timeout=10)

    def test_ci_stages_fixture_before_tests(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8").split("  test:\n", 1)[1]
        steps = workflow[:workflow.index("cargo test --workspace")]
        self.assertIn("scripts/fetch-sqlite-extension.py", steps)
        self.assertIn("KALQ_DUCKDB_EXT_DIR", steps)

    def test_release_uses_portable_python(self):
        workflow = (ROOT / ".github/workflows/release.yml").read_text(encoding="utf-8")
        self.assertRegex(workflow, re.compile(r"^\s*python scripts/fetch-sqlite-extension\.py ", re.M))
        self.assertRegex(workflow, re.compile(r"uses: actions/setup-python@[0-9a-f]{40}"))

    def test_ci_test_job_pins_python(self):
        workflow = (ROOT / ".github/workflows/ci.yml").read_text(encoding="utf-8").split("  test:\n", 1)[1]
        self.assertRegex(workflow, re.compile(r"uses: actions/setup-python@[0-9a-f]{40}"))

    def test_download_origin_and_paths(self):
        spec = importlib.util.spec_from_file_location("fetch_sqlite", FETCH)
        fetch = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(fetch)
        for url in ["http://extensions.duckdb.org/file", "https://other.invalid/file",
                    "https://extensions.duckdb.org@other.invalid/file"]:
            with self.subTest(url=url), patch("socket.getaddrinfo", side_effect=AssertionError("network")):
                with self.assertRaises(ValueError):
                    fetch.download_bytes(url, 32)
        for url in ["http://extensions.duckdb.org/file", "https://other.invalid/file"]:
            with self.subTest(redirect=url), self.assertRaises(ValueError):
                fetch.SameOriginRedirect().redirect_request(None, None, 302, "", {}, url)
        for component in ["", "..", "../v1", "a/b", r"a\b", "C:archive"]:
            with self.subTest(component=component), self.assertRaises(ValueError):
                fetch.path_component(component)

    def test_offline_build_requires_network_namespace(self):
        if os.name == "nt":
            # The shell script runs on Linux. Its workflow contracts still apply on Windows.
            self.assertIn("unshare -rn", (ROOT / "scripts/check-offline-build.sh").read_text(encoding="utf-8"))
            return
        with tempfile.TemporaryDirectory() as directory:
            work = Path(directory)
            for command, body in {"unshare": "exit 1", "cargo": 'touch "$MARKER"'}.items():
                stub = work / command
                stub.write_text("#!/bin/sh\n" + body + "\n")
                stub.chmod(0o755)
            marker = work / "cargo-started"
            env = dict(os.environ, PATH=directory + os.pathsep + os.environ["PATH"],
                       MARKER=str(marker), TMPDIR=directory)
            run = subprocess.run([shutil.which("bash"), str(ROOT / "scripts/check-offline-build.sh")],
                                 capture_output=True, text=True, env=env, timeout=10)
            self.assertNotEqual(run.returncode, 0)
            self.assertIn("unshare -rn", run.stderr)
            self.assertFalse(marker.exists())
