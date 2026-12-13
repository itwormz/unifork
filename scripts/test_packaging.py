import os
import re
import subprocess
import tarfile
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]


class PackagingTest(unittest.TestCase):
    def test_release_archive(self):
        expected_modes = {
            "LICENSE": 0o644,
            "README.md": 0o644,
            "unifork": 0o755,
            "unifork.env.example": 0o644,
            "unifork.service": 0o644,
        }
        epoch = 1712345678
        binary_bytes = b"dummy unifork binary\n"
        with tempfile.TemporaryDirectory() as work_dir:
            work = Path(work_dir)
            binary = work / "dummy binary"
            binary.write_bytes(binary_bytes)
            for arch in ("x86_64", "aarch64"):
                with self.subTest(arch=arch):
                    archives = []
                    for run in range(2):
                        os.chmod(binary, (0o600, 0o755)[run])
                        os.utime(binary, (epoch + run, epoch + run))
                        out_dir = work / f"output {run}"
                        path = subprocess.check_output(
                            [
                                ROOT / "scripts/package-release.sh",
                                "1.2.3",
                                f"{arch}-unknown-linux-musl",
                                binary,
                                out_dir,
                            ],
                            env={**os.environ, "SOURCE_DATE_EPOCH": str(epoch)},
                            text=True,
                        ).strip()
                        expected = out_dir / f"unifork-1.2.3-linux-{arch}.tar.gz"
                        self.assertEqual(Path(path), expected)
                        archives.append(expected)

                    self.assertEqual(archives[0].read_bytes(), archives[1].read_bytes())
                    with tarfile.open(archives[0], "r:gz") as archive:
                        self.assertEqual(archive.getnames(), list(expected_modes))
                        for member in archive:
                            self.assertTrue(member.isfile())
                            self.assertEqual(member.mode, expected_modes[member.name])
                            self.assertEqual((member.uid, member.gid), (0, 0))
                            self.assertEqual(member.mtime, epoch)
                        with archive.extractfile("unifork") as extracted:
                            self.assertEqual(extracted.read(), binary_bytes)
                        with archive.extractfile("unifork.env.example") as extracted:
                            self.assertEqual(extracted.read(), (ROOT / ".env.example").read_bytes())

    def test_example_environment_matches_source(self):
        source_vars = set()
        for source in (ROOT / "src").rglob("*.rs"):
            source_vars.update(
                re.findall(
                    # std::env::var, the local `var` helpers around it, and
                    # `renamed_var` / `renamed_path` by its current name.
                    r'\b(?:renamed_(?:var|path)|var(?:_os)?)\s*\(\s*"(UNIFORK_[A-Z0-9_]+)"',
                    source.read_text(),
                )
            )
        assignments = re.findall(
            r"^#?(UNIFORK_[A-Z0-9_]+)=", (ROOT / ".env.example").read_text(), re.MULTILINE
        )
        self.assertCountEqual(assignments, source_vars)


if __name__ == "__main__":
    unittest.main()
