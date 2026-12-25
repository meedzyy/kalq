"""Offline test of the Windows kit assembly, with fake programs (nothing is run).

    python3 -m unittest discover -s packaging/windows -p test_kit.py
"""
import hashlib
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
import zipfile

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
MAKE = HERE / "make-kit.py"


class TestKit(unittest.TestCase):
    def setUp(self):
        self.tmp = Path(self.enterContext(tempfile.TemporaryDirectory()))
        self.bin = self.tmp / "fake programs"
        self.bin.mkdir()
        for name in ("kalq.exe", "kalq-mcp.exe", "kalq-studio.exe"):
            (self.bin / name).write_bytes(b"MZ fake " + name.encode())
        self.out = self.tmp / "out"

    def run_make(self, bin_dir=None, out=None):
        return subprocess.run([sys.executable, str(MAKE), "--bin", str(bin_dir or self.bin),
                               "--out", str(out or self.out)], capture_output=True, text=True)

    def test_layout(self):
        run = self.run_make()
        self.assertEqual(run.returncode, 0, run.stderr)
        kit = self.out / "Kalq"
        self.assertEqual(sorted(p.name for p in kit.iterdir()),
                         ["My tables", "Start Kalq.bat", "Start here.html", "program"])
        for name in ("kalq.exe", "kalq-mcp.exe", "kalq-studio.exe", "LICENSE", "NOTICE", "THIRD-PARTY.md"):
            self.assertTrue((kit / "program" / name).is_file(), name)
        garden = kit / "program/example-projects/garden"
        self.assertEqual(len((garden / "data/Harvest.csv").read_text().splitlines()), 31)
        self.assertTrue((kit / "program/example-projects/sales/project.yaml").is_file())
        self.assertTrue((kit / "My tables/project.yaml").is_file())
        # nothing hidden or generated rode along
        self.assertEqual([p for p in kit.rglob("*") if p.name.startswith(".")], [])

    def test_launcher_is_crlf_ascii_and_points_at_garden(self):
        self.run_make()
        raw = (self.out / "Kalq/Start Kalq.bat").read_bytes()
        self.assertTrue(all(b < 128 for b in raw))
        self.assertEqual(raw.count(b"\n"), raw.count(b"\r\n"))
        text = raw.decode()
        self.assertIn(r"program\kalq-studio.exe", text)
        self.assertIn(r"example-projects\garden", text)
        self.assertIn("LEAVE THIS WINDOW OPEN", text)
        self.assertIn("CLOSE THIS WINDOW", text)
        # every program path the launcher uses exists in the kit
        self.assertTrue((self.out / "Kalq/program/kalq-studio.exe").is_file())

    def test_zip_has_forward_slashes_one_top_folder_and_matching_sum(self):
        self.run_make()
        archive = self.out / "Kalq-for-Windows.zip"
        with zipfile.ZipFile(archive) as z:
            names = z.namelist()
            self.assertIsNone(z.testzip())
        self.assertTrue(all(n.startswith("Kalq/") and "\\" not in n for n in names))
        self.assertIn("Kalq/Start Kalq.bat", names)
        self.assertIn("Kalq/program/kalq-studio.exe", names)
        line = (self.out / "Kalq-for-Windows.zip.sha256").read_text().split()
        self.assertEqual(line[0], hashlib.sha256(archive.read_bytes()).hexdigest())

    def test_same_input_same_zip(self):
        self.run_make()
        other = self.tmp / "again"
        self.run_make(out=other)
        self.assertEqual((self.out / "Kalq-for-Windows.zip").read_bytes(),
                         (other / "Kalq-for-Windows.zip").read_bytes())

    def test_refuses_existing_output_and_missing_program(self):
        self.out.mkdir()
        self.assertNotEqual(self.run_make().returncode, 0)
        (self.bin / "kalq-mcp.exe").unlink()
        self.assertNotEqual(self.run_make(out=self.tmp / "fresh").returncode, 0)

    def test_start_page_is_clean(self):
        page = (HERE / "Start here.html").read_text(encoding="utf-8")
        for needle in ("Windows protected your PC", "More info", "Run anyway", "Smart App Control", "SmartScreen can&rsquo;t be reached", "Cancel"):
            self.assertIn(needle, page)
        self.assertNotRegex(page, r"(?i)unblock|signed|signature|exception")
        self.assertNotRegex(page, r"(?i)switch (it |protection )?off|turn (it |protection )?off|disable")
        self.assertNotRegex(page, r"/home/|/Users/|[A-Za-z]:\\Users")
        self.assertGreaterEqual(len(re.findall(r'class="gap"', page)), 4)
        self.assertRegex(page, r"font:clamp\(1\.3rem")  # large type


if __name__ == "__main__":
    unittest.main()
