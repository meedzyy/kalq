"""Offline test of the portable helpers in smoke.py (the rest of smoke.py needs Windows)."""
import importlib.util
from pathlib import Path
import unittest

spec = importlib.util.spec_from_file_location("smoke", Path(__file__).with_name("smoke.py"))
smoke = importlib.util.module_from_spec(spec)
spec.loader.exec_module(smoke)

NETSTAT = """
Active Connections

  Proto  Local Address          Foreign Address        State           PID
  TCP    0.0.0.0:135            0.0.0.0:0              LISTENING       900
  TCP    127.0.0.1:50321        0.0.0.0:0              LISTENING       4242
  TCP    127.0.0.1:50321        127.0.0.1:50400        ESTABLISHED     4242
  TCP    [::1]:50999            [::]:0                 LISTENING       777
"""


class T(unittest.TestCase):
    def test_windows_powershell_gets_its_own_module_paths(self):
        env = {"PSModulePath": "7", "PSMODULEPATH": "7", "Path": "p"}
        self.assertEqual(smoke.windows_powershell_env(env), {"Path": "p"})

    def test_find_url(self):
        text = "  banner\nhttp://127.0.0.1:50321/?token=" + "ab" * 32 + "\nmore"
        self.assertEqual(smoke.find_url(text), (50321, "ab" * 32))
        self.assertIsNone(smoke.find_url("nothing here"))

    def test_listening(self):
        self.assertEqual(smoke.listening_addresses(NETSTAT, 4242), ["127.0.0.1:50321"])
        self.assertTrue(smoke.only_loopback(["127.0.0.1:50321"]))
        self.assertFalse(smoke.only_loopback(["0.0.0.0:50321"]))
        self.assertFalse(smoke.only_loopback([]))

    def test_garden_totals(self):
        table = "| Corn | 120 |\n| Beans | 56 |\n| Chard | 45 |\n| Kale | 28 |\n| Peas | 26 |"
        self.assertEqual(smoke.garden_totals(table), smoke.GARDEN)
        self.assertNotEqual(smoke.garden_totals("Corn 119"), smoke.GARDEN)

    def test_folder_has_space_and_umlaut(self):
        self.assertIn(" ", smoke.FOLDER)
        self.assertIn("\u00fc", smoke.FOLDER)


if __name__ == "__main__":
    unittest.main()
