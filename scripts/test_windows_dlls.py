"""Offline test of scripts/check-windows-dlls.py with saved dumpbin text."""
import importlib.util
from pathlib import Path
import unittest

HERE = Path(__file__).resolve().parent
spec = importlib.util.spec_from_file_location("check_dlls", HERE / "check-windows-dlls.py")
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)

# Shape of real dumpbin output (written by hand from the tool's documented format).
GOOD = """Microsoft (R) COFF/PE Dumper Version 14.40.33811.0

Dump of file kalq.exe

File Type: EXECUTABLE IMAGE

  Image has the following dependencies:

    ADVAPI32.dll
    bcrypt.dll
    KERNEL32.dll
    ntdll.dll
    RSTRTMGR.DLL
    WS2_32.dll
    api-ms-win-core-synch-l1-2-0.dll

  Summary

        1000 .data
"""
BAD = GOOD.replace("    ntdll.dll\n", "    ntdll.dll\n    VCRUNTIME140.dll\n    MSVCP140.dll\n")


class T(unittest.TestCase):
    def test_parse(self):
        self.assertEqual(mod.parse(GOOD), ["advapi32.dll", "bcrypt.dll", "kernel32.dll", "ntdll.dll",
                                          "rstrtmgr.dll", "ws2_32.dll", "api-ms-win-core-synch-l1-2-0.dll"])

    def test_good_passes(self):
        self.assertFalse(mod.check("good", mod.parse(GOOD)))

    def test_redistributable_fails(self):
        self.assertTrue(mod.check("bad", mod.parse(BAD)))
        self.assertEqual(mod.classify("vcruntime140_1.dll")[0], "FAIL")

    def test_unknown_fails_and_ucrt_is_noted(self):
        self.assertEqual(mod.classify("somethingelse.dll")[0], "FAIL")
        self.assertEqual(mod.classify("api-ms-win-crt-runtime-l1-1-0.dll")[0], "NOTE")

    def test_empty_fails(self):
        self.assertTrue(mod.check("empty", []))


if __name__ == "__main__":
    unittest.main()
