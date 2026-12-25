"""Linux packaging smoke test. Defaults to the debug build."""
import hashlib
import json
from pathlib import Path
import shlex
import shutil
import subprocess
import sys
import tarfile
import tempfile
import unittest
import zipfile

ROOT = Path(__file__).resolve().parents[2]
TARGETS = {
    "x86_64-pc-windows-msvc": "Windows",
    "aarch64-apple-darwin": "Mac (Apple chip)",
    "x86_64-apple-darwin": "Mac (Intel)",
    "x86_64-unknown-linux-gnu": "Linux",
    "aarch64-unknown-linux-gnu": "Linux/arm64",
}


MANIFEST = Path("crates/engine/duckdb-extensions.json")
LICENCE = "LICENSE-sqlite_scanner.txt"


def release_archives(binaries, work, extras):
    downloads = work / "release files"
    downloads.mkdir()
    sums = []
    for target in TARGETS:
        name = "kalq-v0.1.0-alpha.1-" + target
        stage = work / name
        stage.mkdir()
        win = "windows" in target
        for binary in ("kalq", "kalq-mcp", "kalq-studio"):
            shutil.copy2(binaries / binary, stage / (binary + (".exe" if win else "")))
        for file in ("README.md", "LICENSE", "NOTICE"):
            shutil.copy2(ROOT / file, stage)
        for rel, source in extras.get(target, {}).items():
            (stage / rel).parent.mkdir(parents=True, exist_ok=True)
            shutil.copy2(source, stage / rel)
        if win:
            path = downloads / (name + ".zip")
            with zipfile.ZipFile(path, "w") as archive:
                for item in stage.rglob("*"):
                    if item.is_file():
                        archive.write(item, name + "/" + item.relative_to(stage).as_posix())
        else:
            path = downloads / (name + ".tar.gz")
            with tarfile.open(path, "w:gz", compresslevel=1) as archive:
                archive.add(stage, arcname=name)
        shutil.rmtree(stage)
        with path.open("rb") as stream:
            sums.append(hashlib.file_digest(stream, "sha256").hexdigest() + "  " + path.name)
    return downloads, sums


def smoke_test(binaries, work):
    manifest = json.loads((ROOT / MANIFEST).read_text(encoding="utf-8"))
    extras = {}
    for pin in manifest["platforms"]:
        if pin["status"] == "pinned":
            folder = Path("duckdb-extensions") / manifest["duckdb_version"] / pin["platform"]
            extras[pin["rust_target"]] = {folder / f: binaries / folder / f
                                          for f in (pin["filename"], LICENCE)}
    downloads, sums = release_archives(binaries, work, extras)
    out = work / "output folder"
    cmd = [ROOT / "packaging/usb/make-usb.sh", "--from", downloads, "--out", out]
    missing = subprocess.run(cmd, capture_output=True, text=True)
    assert missing.returncode == 2 and "SHA256SUMS" in missing.stderr, missing
    assert not out.exists()
    override = subprocess.run([*cmd[:-1], work / "unverified", "--allow-unverified"],
                              check=True, capture_output=True, text=True)
    assert "warning" in override.stderr.lower() and "SHA256SUMS" in override.stderr
    assert (work / "unverified/Kalq-USB/Linux/kalq").is_file()
    (downloads / "SHA256SUMS").write_text("\n".join(sums) + "\n")
    subprocess.run(cmd, check=True)
    usb = out / "Kalq-USB"
    for item in ("LICENSE", "NOTICE", "START-HERE.html", "docs/what-is-kalq.html",
                 "docs/guide/how-to.md", "docs/guide/how-to.html", "README.md", "example-projects/sales/data/Sales.csv",
                 "crates/plugins/examples/finance-udf/plugin.toml",
                 "crates/plugins/examples/finance-udf/plugin.wat",
                 "crates/plugins/examples/finance-udf/plugin.wasm"):
        assert (usb / item).is_file(), item
    for folder in TARGETS.values():
        suffix = ".exe" if folder == "Windows" else ""
        for binary in ("kalq", "kalq-mcp", "kalq-studio"):
            assert (usb / folder / (binary + suffix)).is_file()
        if folder.startswith("Mac"):
            subprocess.run(["bash", "-n", usb / folder / "Start Kalq Studio.command"], check=True)
        elif folder == "Windows":
            assert (usb / folder / "Start Kalq Studio.bat").is_file()
    for target, members in extras.items():
        for rel, source in members.items():
            with source.open("rb") as a, (usb / TARGETS[target] / rel).open("rb") as b:
                assert hashlib.file_digest(a, "sha256").digest() == hashlib.file_digest(b, "sha256").digest()
    cli = usb / "Linux/kalq"
    assert subprocess.check_output([cli, "--project", "example-projects/sales", "eval",
                                    "=SUM(Sales[Amount])"], cwd=usb, text=True).strip() == "230"
    readmes = sorted((usb / "example-projects").glob("*/README.md"))
    assert len(readmes) == 17
    byod = {"crypto-etf-regimes", "insurance-cat-reserving", "us-housing-lockin",
            "world-economy", "yield-curve-credit"}
    queries = 0
    for readme in readmes:
        project = readme.parent
        if project.name in byod:
            assert "## Get the data" in readme.read_text(), project
            assert (project / "fetch.py").is_file()
            assert not (project / "golden/findings.json").exists()
            assert not (project / "validation.json").exists()
            assert not (project / "VALIDATION.md").exists()
            for ext in ("csv", "parquet", "json"):
                assert not list((project / "kalq-project").rglob("*." + ext)), project
            continue
        queries += 1
        command = readme.read_text().split("## Try it")[1].split("```sh\n")[1].splitlines()[0]
        args = shlex.split(command)
        assert args[0] == "./kalq"
        subprocess.run([cli, *args[1:]], cwd=usb, check=True, stdout=subprocess.DEVNULL)
    assert queries == 12
    assert subprocess.run(cmd, capture_output=True).returncode != 0
    (downloads / "SHA256SUMS").write_text("0" * 64 + sums[0][64:] + "\n")
    assert subprocess.run([*cmd[:-1], work / "bad"], capture_output=True).returncode != 0
    assert subprocess.run([*cmd[:-1], work / "bad", "--allow-unverified"],
                          capture_output=True).returncode != 0
    print("Five archives, launchers, 17 READMEs, 12 example queries and checksum checks passed")


class TestUsbAssembly(unittest.TestCase):
    def setUp(self):
        work = Path(self.enterContext(tempfile.TemporaryDirectory()))
        binaries = work / "fixture binaries"
        binaries.mkdir()
        for name in ("kalq", "kalq-mcp", "kalq-studio"):
            (binaries / name).write_text(name, encoding="utf-8")
        # Use the real entry point and a private checkout with a tiny synthetic pin.
        # Do not require a network fetch or change the source manifest.
        root = work / "checkout"
        shutil.copytree(ROOT / "packaging/usb", root / "packaging/usb")
        (root / MANIFEST).parent.mkdir(parents=True)
        for item in ("THIRD-PARTY.md", "crates/viz",
                     "LICENSE", "NOTICE", "README.md", "CHANGELOG.md", "CONTRIBUTING.md",
                     "CODE_OF_CONDUCT.md", "SECURITY.md", "docs", "example-projects",
                     "crates/plugins", "crates/server", "packaging/" + LICENCE):
            (root / item).symlink_to(ROOT / item)
        manifest = json.loads((ROOT / MANIFEST).read_text(encoding="utf-8"))
        self.target = "x86_64-unknown-linux-gnu"
        pin = next(x for x in manifest["platforms"] if x["rust_target"] == self.target)
        self.payload = work / "scanner"
        self.payload.write_bytes(b"synthetic scanner")
        pin["sha256"] = hashlib.sha256(self.payload.read_bytes()).hexdigest()
        (root / MANIFEST).write_text(json.dumps(manifest), encoding="utf-8")
        folder = Path("duckdb-extensions") / manifest["duckdb_version"] / pin["platform"]
        self.scanner = folder / "sqlite_scanner.duckdb_extension"
        self.licence = folder / LICENCE
        self.members = {self.scanner: self.payload, self.licence: ROOT / "packaging" / LICENCE}
        self.work, self.binaries = work, binaries
        self.out = work / "assembled"
        self.cmd = [root / "packaging/usb/make-usb.sh", "--from", work / "release files",
                    "--out", self.out]

    def prepare(self):
        extras = {self.target: self.members,
                  "aarch64-unknown-linux-gnu": {self.scanner: self.payload}}
        self.downloads, self.sums = release_archives(self.binaries, self.work, extras)

    def test_checked_archives_assemble_without_running_binaries(self):
        self.prepare()
        (self.downloads / "SHA256SUMS").write_text("\n".join(self.sums) + "\n")
        subprocess.run(self.cmd, check=True, capture_output=True, text=True)
        usb = self.out / "Kalq-USB"
        for folder in TARGETS.values():
            suffix = ".exe" if folder == "Windows" else ""
            for name in ("kalq", "kalq-mcp", "kalq-studio"):
                self.assertEqual((usb / folder / (name + suffix)).read_text(), name)
        for item in ("START-HERE.html", "docs/what-is-kalq.html", "docs/guide/how-to.html",
                     "example-projects/sales/project.yaml"):
            self.assertTrue((usb / item).is_file(), item)

        self.assertEqual((usb / "Linux" / self.scanner).read_bytes(), self.payload.read_bytes())
        self.assertEqual((usb / "Linux" / self.licence).read_bytes(), self.members[self.licence].read_bytes())
        self.assertEqual(list(usb.rglob("duckdb-extensions")), [usb / "Linux/duckdb-extensions"])

    def assert_rejected(self, message, override=False):
        self.prepare()
        cmd = self.cmd
        if override:
            cmd = [*cmd, "--allow-unverified"]
        else:
            (self.downloads / "SHA256SUMS").write_text("\n".join(self.sums) + "\n")
        run = subprocess.run(cmd, capture_output=True, text=True)
        self.assertEqual(run.returncode, 2, run.stderr)
        self.assertIn(message, run.stderr)
        self.assertFalse((self.out / "Kalq-USB").exists())

    def test_optional_arm_archive_and_missing_sums_override(self):
        self.prepare()
        arm, = self.downloads.glob("*-aarch64-unknown-linux-gnu.tar.gz")
        arm.rename(self.work / arm.name)
        run = subprocess.run([*self.cmd, "--allow-unverified"], check=True,
                             capture_output=True, text=True)
        self.assertIn("Warning", run.stderr)
        linux = self.out / "Kalq-USB/Linux"
        self.assertEqual((linux / self.scanner).read_bytes(), self.payload.read_bytes())
        self.assertFalse((linux / "arm64").exists())

    def test_mac_only_copy(self):
        self.prepare()
        for path in self.downloads.iterdir():
            if "apple-darwin" not in path.name:
                path.rename(self.work / path.name)
        (self.downloads / "SHA256SUMS").write_text("\n".join(self.sums) + "\n")
        subprocess.run(self.cmd, check=True, capture_output=True, text=True)
        usb = self.out / "Kalq-USB"
        for folder in ("Mac (Apple chip)", "Mac (Intel)"):
            self.assertTrue((usb / folder / "Start Kalq Studio.command").is_file())
        for f in ("THIRD-PARTY.md", "crates/viz/assets/NOTICE", "crates/viz/assets/LICENSE",
                  "crates/viz/assets/LICENSE-echarts-gl"):
            self.assertEqual((usb / f).read_bytes(), (ROOT / f).read_bytes())
        for folder in ("Windows", "Linux"):
            self.assertFalse((usb / folder).exists())

    def test_no_archives(self):
        (self.work / "release files").mkdir()
        plain = subprocess.run(self.cmd, capture_output=True, text=True)
        self.assertEqual(plain.returncode, 2)
        self.assertIn("No Kalq release archives found", plain.stderr)
        run = subprocess.run([*self.cmd, "--allow-unverified"], capture_output=True, text=True)
        self.assertEqual(run.returncode, 2)
        self.assertIn("No Kalq release archives found", run.stderr)
        self.assertFalse((self.out / "Kalq-USB").exists())

    def test_missing_scanner(self):
        del self.members[self.scanner]
        self.assert_rejected(self.scanner.name)

    def test_missing_licence(self):
        del self.members[self.licence]
        self.assert_rejected(LICENCE)

    def test_incorrect_scanner_with_valid_archive_checksum(self):
        self.payload.write_bytes(b"different scanner")
        self.assert_rejected("checksum")

    def test_checksum_override_does_not_override_scanner_pin(self):
        self.payload.write_bytes(b"different scanner")
        self.assert_rejected("checksum", override=True)

    def test_wrong_licence(self):
        self.members[self.licence] = self.payload
        self.assert_rejected(LICENCE)

    def test_missing_or_invalid_checksums_leave_no_usb(self):
        self.prepare()
        missing = subprocess.run(self.cmd, capture_output=True, text=True)
        self.assertEqual(missing.returncode, 2)
        self.assertFalse(self.out.exists())
        self.assertIn("Missing SHA256SUMS", missing.stderr)
        (self.downloads / "SHA256SUMS").write_text("0" * 64 + self.sums[0][64:] + "\n")
        invalid = subprocess.run([*self.cmd, "--allow-unverified"],
                                 capture_output=True, text=True)
        self.assertEqual(invalid.returncode, 2)
        self.assertIn("Missing or incorrect checksum", invalid.stderr)
        self.assertFalse((self.out / "Kalq-USB").exists())


if __name__ == "__main__":
    binaries = Path(sys.argv[1]).resolve() if len(sys.argv) > 1 else ROOT / "target/debug"
    with tempfile.TemporaryDirectory() as tmp:
        smoke_test(binaries, Path(tmp))
