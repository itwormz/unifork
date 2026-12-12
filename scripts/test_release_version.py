import json
import shutil
import tempfile
import unittest
from datetime import date
from pathlib import Path

from release_version import (
    CARGO_LOCK, CHANGELOG, MANIFEST, NPM_LOCK, PACKAGE, ROOT,
    prepare, read_metadata, release_notes,
)

FILES = (MANIFEST, CARGO_LOCK, PACKAGE, NPM_LOCK, CHANGELOG)
DATE = date(2026, 12, 12)


class ReleaseVersionTest(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        (self.root / "ui").mkdir()
        for file in FILES[:-1]:
            shutil.copyfile(ROOT / file, self.root / file)
        self.current, *_ = read_metadata(self.root)
        self.write_changelog(
            f"# Changelog\n\n## [Unreleased]\n\n### Fixed\n\n- A fix.\n\n"
            f"## [{self.current}]\n\n- Initial release.\n\n"
            f"[{self.current}]: https://example.com/previous\n"
        )

    def write_changelog(self, contents):
        (self.root / CHANGELOG).write_text(contents, encoding="utf-8")

    def snapshot(self):
        return [(self.root / file).read_bytes() for file in FILES]

    def test_bump_updates_metadata_and_moves_notes(self):
        next_version = f"{int(self.current.split('.')[0]) + 1}.0.0"
        prepare(self.root, next_version, DATE)
        self.assertEqual(read_metadata(self.root)[0], next_version)
        self.assertEqual(release_notes(self.root, next_version), "### Fixed\n\n- A fix.")
        changelog = (self.root / CHANGELOG).read_text(encoding="utf-8")
        self.assertIn(f"## [Unreleased]\n\n## [{next_version}] - {DATE}\n", changelog)
        self.assertIn(f"## [{self.current}]\n\n- Initial release.", changelog)
        self.assertIn(f"[{next_version}]: https://github.com/itwormz/unifork/releases/tag/v{next_version}", changelog)
        prepared = self.snapshot()
        prepare(self.root, next_version, date(2026, 12, 13))
        self.assertEqual(self.snapshot(), prepared)

    def test_initial_release_dates_existing_notes(self):
        self.write_changelog(f"# Changelog\n\n## [{self.current}]\n\n- Initial release.\n")
        before = self.snapshot()
        prepare(self.root, self.current, DATE)
        self.assertEqual(self.snapshot()[:-1], before[:-1])
        self.assertIn(f"## [{self.current}] - {DATE}", (self.root / CHANGELOG).read_text())
        self.assertEqual(release_notes(self.root, self.current), "- Initial release.")

    def test_rejects_bad_versions_before_writing(self):
        before = self.snapshot()
        for version in ("0.0.0", "v1.2.3", "1.02.3", "1.2.3-rc.1", "1.2", "1.2.3\n"):
            with self.subTest(version=version), self.assertRaises(ValueError):
                prepare(self.root, version, DATE)
            self.assertEqual(self.snapshot(), before)

    def test_rejects_disagreement_in_each_manifest(self):
        for file in FILES[:-1]:
            with self.subTest(file=file):
                path = self.root / file
                original = path.read_text(encoding="utf-8")
                path.write_text(original.replace(f'"{self.current}"', '"999.999.999"'), encoding="utf-8")
                with self.assertRaisesRegex(ValueError, "Versions disagree"):
                    prepare(self.root, "1000.0.0", DATE)
                path.write_text(original, encoding="utf-8")

    def test_rejects_disagreement_inside_npm_lock(self):
        path = self.root / NPM_LOCK
        lock = json.loads(path.read_text(encoding="utf-8"))
        lock["packages"][""]["version"] = "999.999.999"
        path.write_text(json.dumps(lock), encoding="utf-8")
        with self.assertRaisesRegex(ValueError, "Versions disagree"):
            release_notes(self.root, self.current)

    def test_rejects_tag_mismatch_and_missing_notes(self):
        with self.assertRaisesRegex(ValueError, "Expected tag"):
            release_notes(self.root, "1000.0.0")
        self.write_changelog(f"## [Unreleased]\n\n## [{self.current}]\n")
        with self.assertRaisesRegex(ValueError, "Missing changelog notes"):
            release_notes(self.root, self.current)
        with self.assertRaisesRegex(ValueError, "Add release notes"):
            prepare(self.root, "1000.0.0", DATE)


if __name__ == "__main__":
    unittest.main()
