import subprocess
import unittest
from importlib.metadata import version


class InstalledCliTests(unittest.TestCase):
    def test_help(self) -> None:
        result = subprocess.run(
            ["fenrir-storage", "--help"], capture_output=True, text=True, timeout=15, check=True
        )
        self.assertIn("usage: fenrir-storage", result.stdout)

    def test_version(self) -> None:
        result = subprocess.run(
            ["fenrir-storage", "--version"], capture_output=True, text=True, timeout=15, check=True
        )
        self.assertEqual(result.stdout.strip(), version("fenrir-storage"))
