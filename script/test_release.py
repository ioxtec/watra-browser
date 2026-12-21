"""Exercise release metadata without touching the working repository."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path


class ReleaseTests(unittest.TestCase):
    def test_release_history(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)

            def git(*args):
                subprocess.run(["git", "-c", "user.name=Test", "-c", "user.email=test@example.invalid",
                                *args], cwd=root, check=True, capture_output=True)

            def release():
                return subprocess.check_output(
                    [sys.executable, Path(__file__).with_name("release.py").resolve()],
                    cwd=root, text=True,
                ).strip()

            git("init")
            manifest = root / "Cargo.toml"
            manifest.write_text('version = "0.2.0"\n')
            git("add", "Cargo.toml")
            git("commit", "-m", "First")
            self.assertEqual(release(), "0.2.0")
            git("tag", "v0.2.0")
            git("commit", "--allow-empty", "-m", "Second")
            self.assertEqual(release(), "0.2.1")
            git("tag", "-a", "v0.2.1", "-m", "Release")
            self.assertEqual(release(), "0.2.1")
            self.assertEqual((root / "target/dist/RELEASE_NOTES.md").read_text(), "- Second\n")
            manifest.write_text('version = "0.3.0"\n')
            git("commit", "-am", "Minor")
            self.assertEqual(release(), "0.3.0")


if __name__ == "__main__":
    unittest.main()
