"""Tests for third-party-licenses.py."""
import importlib.util
import re
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

sys.dont_write_bytecode = True
SCRIPT = Path(__file__).with_name("third-party-licenses.py")
spec = importlib.util.spec_from_file_location("third_party_licenses", SCRIPT)
licenses = importlib.util.module_from_spec(spec)
spec.loader.exec_module(licenses)


def without_section(text, label):
    remaining, removed = re.subn(rf"\n## [^\n]*{label}.*?\n````\n", "", text, count=1, flags=re.S)
    assert removed, label
    return remaining


class LicenseFiles(unittest.TestCase):
    def found(self, *paths):
        with tempfile.TemporaryDirectory() as folder:
            for path in paths:
                file = Path(folder, path)
                file.parent.mkdir(parents=True, exist_ok=True)
                file.write_text("text", encoding="utf-8")
            return [file.as_posix() for file in licenses.license_files(Path(folder))]

    def test_finds_notices_at_any_depth(self):
        paths = ["COPYING", "LICENSE-APACHE-2.0", "LICENSES/MIT.txt", "src/tables/LICENSE-UNICODE", "vendor/c/NOTICE.md"]
        self.assertEqual(self.found(*paths), paths)

    def test_skips_source_code_and_test_material(self):
        self.assertEqual(self.found("src/license.rs", "src/licenses/mod.rs", "tests/LICENSE", "src/testdata/COPYING"), [])


class Check(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.committed = licenses.OUTPUT.read_text(encoding="utf-8")

    def check(self, text):
        with tempfile.TemporaryDirectory() as folder:
            output = Path(folder, "notices.md")
            output.write_text(text, encoding="utf-8")
            with mock.patch.object(licenses, "OUTPUT", output), mock.patch("sys.argv", ["script", "--check"]):
                licenses.main()

    def test_fails_without_a_notice_from_a_crate_subfolder(self):
        self.check(self.committed)
        with self.assertRaises(SystemExit):
            self.check(without_section(self.committed, r"regex-syntax \S+ \(`src/unicode_tables/LICENSE-UNICODE`\)"))


if __name__ == "__main__":
    unittest.main()
