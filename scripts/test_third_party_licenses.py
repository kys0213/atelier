"""Tests for third-party-licenses.py."""
import contextlib
import functools
import importlib.util
import json
import re
import shutil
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

    def test_rejects_a_crate_without_a_license_file(self):
        with tempfile.TemporaryDirectory() as folder:
            package = {"name": "bare", "version": "1.0.0", "manifest_path": str(Path(folder, "Cargo.toml"))}
            with self.assertRaisesRegex(SystemExit, "bare 1.0.0 ships no license file"):
                list(licenses.license_texts(package))


class LibraryNotices(unittest.TestCase):
    PAGE = """<h2 id="short-version">Short</h2>
        <p><b>License:</b> Apache-2.0 OR MIT</p>
        <p><b>License:</b> BSD-2-Clause AND (Apache-2.0 OR MIT)</p>
        <h2 id="out-of-tree-dependencies">Out</h2>
        <h3>\N{PACKAGE} wasi-0.11.1+wasi-p1</h3>
        <p><b>URL:</b> <a href="https://example.com/wasi">x</a></p>
        <p><b>License:</b> MIT</p>
        <details><summary><code>LICENSE</code></summary><pre>
  Copyright &#60;someone&#62;
    </pre></details>"""

    def test_reads_the_library_and_its_dependencies(self):
        own, crates = licenses.split_library_notices(self.PAGE)
        self.assertEqual(licenses.license_ids(own), ["Apache-2.0", "BSD-2-Clause", "MIT"])
        self.assertEqual(crates, [{
            "name": "wasi",
            "version": "0.11.1+wasi-p1",
            "license": "MIT",
            "source": "https://example.com/wasi",
            "texts": [("LICENSE", "  Copyright <someone>")],
        }])

    def test_rejects_a_notice_it_cannot_read(self):
        with self.assertRaises(SystemExit):
            licenses.split_library_notices(self.PAGE.replace("<summary>", "<summary open>"))

    def test_rejects_a_page_without_dependencies(self):
        with self.assertRaisesRegex(SystemExit, "lists no dependencies"):
            licenses.split_library_notices(self.PAGE.partition("<h3>")[0])

    def test_leaves_out_only_the_crates_for_other_platforms(self):
        names = ["fortanix-sgx-abi", "gimli", "r-efi", "r-efi-alloc", "vex-sdk", "windows-sys"]
        crates = [{"name": name, "version": "1.0.0", "texts": [("LICENSE", "text")]} for name in names]
        self.assertEqual([crate["name"] for crate in licenses.for_our_platforms(crates)], ["gimli", "windows-sys"])

    def test_rejects_an_exclusion_that_is_no_longer_listed(self):
        crates = [{"name": name, "version": "1.0.0", "texts": []} for name in ("fortanix-sgx-abi", "r-efi", "vex-sdk")]
        with self.assertRaisesRegex(SystemExit, "no longer lists r-efi-alloc;"):
            licenses.for_our_platforms(crates)

    def test_rejects_a_crate_without_a_text(self):
        names = [*licenses.OTHER_PLATFORM_CRATES, "gimli"]
        with self.assertRaisesRegex(SystemExit, "no license text for gimli"):
            licenses.for_our_platforms([{"name": name, "version": "1.0.0", "texts": []} for name in names])

    def test_rejects_another_toolchain(self):
        with self.assertRaises(SystemExit):
            licenses.toolchain_notices("0.0.0")


class ToolchainComponents(unittest.TestCase):
    @contextlib.contextmanager
    def musl_copy(self):
        with tempfile.TemporaryDirectory() as folder:
            copy = Path(folder, "LICENSES")
            shutil.copytree(licenses.ROOT / "LICENSES", copy)
            yield copy, next(copy.glob("rust-*/musl-*"))

    def assert_rejected(self, copy, message):
        with self.assertRaisesRegex(SystemExit, message):
            list(licenses.toolchain_components(licenses.pinned_toolchain(), copy))

    def test_rejects_a_changed_text(self):
        with self.musl_copy() as (copy, musl):
            text = (musl / "COPYRIGHT").read_bytes()
            (musl / "COPYRIGHT").write_bytes(text + b"\n")
            self.assert_rejected(copy, r"musl-\S+/COPYRIGHT is not the text recorded from https://musl\.libc\.org/")

    def test_rejects_an_unrecorded_file(self):
        for name in ("EXTRA", ".DS_Store.txt"):
            with self.subTest(name), self.musl_copy() as (copy, musl):
                (musl / name).write_text("text", encoding="utf-8")
                self.assert_rejected(copy, rf"not in components\.json: {re.escape(name)}$")

    def test_rejects_an_unlisted_entry_next_to_the_components(self):
        for name in ("NOTICE", ".DS_Store.txt"):
            with self.subTest(name), self.musl_copy() as (copy, musl):
                (musl.parent / name).write_text("text", encoding="utf-8")
                self.assert_rejected(copy, rf"differ: {re.escape(name)}$")
        with self.subTest("folder"), self.musl_copy() as (copy, musl):
            shutil.copytree(musl, musl.parent / "extra-1.0.0")
            self.assert_rejected(copy, r"differ: extra-1\.0\.0$")

    def test_names_the_component_with_an_incomplete_record(self):
        def without(path, key):
            return lambda musl: functools.reduce(dict.get, path, musl).pop(key)

        def empty(path, key):
            return lambda musl: functools.reduce(dict.get, path, musl).update({key: ""})

        file = ("files", "COPYRIGHT")
        for change, message in (
            (without((), "source"), r"no source for musl \S+$"),
            (empty((), "source"), r"no source for musl \S+$"),
            (without((), "files"), r"no files for musl \S+$"),
            (without(file, "source"), r"no source for musl \S+ COPYRIGHT$"),
            (empty(file, "source"), r"no source for musl \S+ COPYRIGHT$"),
            (without(file, "sha256"), r"no sha256 for musl \S+ COPYRIGHT$"),
        ):
            with self.subTest(message), self.musl_copy() as (copy, musl):
                record = musl.parent / "components.json"
                components = json.loads(record.read_text(encoding="utf-8"))
                change(next(c for c in components if c["name"] == "musl"))
                record.write_text(json.dumps(components), encoding="utf-8")
                self.assert_rejected(copy, message)

    def test_rejects_a_recorded_file_that_is_missing(self):
        with self.musl_copy() as (copy, musl):
            (musl / "COPYRIGHT").unlink()
            self.assert_rejected(copy, r"missing: COPYRIGHT")

    def test_covers_the_pinned_toolchain(self):
        names = {component["name"] for component, _ in licenses.toolchain_components(licenses.pinned_toolchain())}
        self.assertLessEqual({"musl", "libunwind", "compiler-rt"}, names)

    def test_rejects_a_toolchain_without_collected_notices(self):
        with self.assertRaisesRegex(SystemExit, "rust-0.0.0 is missing"):
            list(licenses.toolchain_components("0.0.0"))

    def test_rejects_a_listed_component_without_notices(self):
        with tempfile.TemporaryDirectory() as folder:
            Path(folder, "rust-1.0.0").mkdir()
            Path(folder, "rust-1.0.0", "components.json").write_text('[{"name": "musl", "version": "1.2.5"}]', encoding="utf-8")
            with self.assertRaisesRegex(SystemExit, "musl-1.2.5"):
                list(licenses.toolchain_components("1.0.0", Path(folder)))

    def test_ignores_files_that_finder_leaves_behind(self):
        with self.musl_copy() as (copy, musl):
            version = licenses.pinned_toolchain()
            expected = list(licenses.toolchain_components(version, copy))
            for place in (musl.parent, musl):
                (place / ".DS_Store").write_bytes(b"\x00\xff")
            self.assertEqual(list(licenses.toolchain_components(version, copy)), expected)


class BuiltInWorks(unittest.TestCase):
    def works(self, notice, **files):
        with tempfile.TemporaryDirectory() as folder:
            Path(folder, "NOTICE.md").write_text(notice, encoding="utf-8")
            for name, text in files.items():
                Path(folder, f"LICENSE-{name}.txt").write_text(text, encoding="utf-8")
            return list(licenses.built_in_works(Path(folder)))

    def test_reads_each_work_with_its_license(self):
        notice = "# Notices\n\n## Crates\n\nSee `THIRD-PARTY-LICENSES.md`.\n\n## a/b\n\n- License: MIT (`LICENSE-b.txt`)\n"
        self.assertEqual(
            self.works(notice, b="MIT text\n"),
            [("a/b", "- License: MIT (`LICENSE-b.txt`)", [("LICENSE-b.txt", "MIT text")])],
        )

    def test_rejects_a_work_without_a_license_file(self):
        with self.assertRaisesRegex(SystemExit, "NOTICE.md names no license file for a/b"):
            self.works("# Notices\n\n## a/b\n\n- License: MIT\n")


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

    def test_fails_without_the_toolchain_notices(self):
        for label in (
            r"Rust standard library \S+ \(`COPYRIGHT-library.html`\)",
            r"gimli \S+ \(`LICENSE-MIT`\)",
            r"musl \S+ \(`COPYRIGHT`\)",
            r"Google Style Guides \(`LICENSES/CC-BY-3.0.txt`\)",
            r"obra/superpowers \(`assets/skills/grill/LICENSE-superpowers.txt`\)",
        ):
            with self.subTest(label), self.assertRaises(SystemExit):
                self.check(without_section(self.committed, label))


if __name__ == "__main__":
    unittest.main()
