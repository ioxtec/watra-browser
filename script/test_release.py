"""Exercise release metadata without touching the working repository."""
import plistlib
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from cef_helpers import configure_helpers
from verify_dmg import check_layout, manifest


class HelperTests(unittest.TestCase):
    def test_only_the_main_app_uses_the_browser_identifier(self):
        for parent in ("com.ioxtec.watra", "com.ioxtec.watra.fixture"):
            with self.subTest(parent=parent), tempfile.TemporaryDirectory() as root:
                contents = Path(root) / "Contents"
                contents.mkdir()
                main = contents / "Info.plist"
                main.write_bytes(plistlib.dumps({"CFBundleIdentifier": parent}))
                paths = []
                for role in ("", " (Alerts)", " (GPU)", " (Plugin)", " (Renderer)"):
                    name = "watra-desktop Helper" + role
                    path = contents / "Frameworks" / (name + ".app") / "Contents/Info.plist"
                    path.parent.mkdir(parents=True)
                    path.write_bytes(plistlib.dumps({
                        "CFBundleIdentifier": parent, "CFBundleExecutable": name, "LSUIElement": "1",
                    }))
                    paths.append(path)
                configure_helpers(Path(root))
                self.assertEqual(plistlib.loads(main.read_bytes())["CFBundleIdentifier"], parent)
                helpers = [plistlib.loads(path.read_bytes()) for path in paths]
                ids = {helper["CFBundleIdentifier"] for helper in helpers}
                self.assertEqual(len(ids), len(paths))
                self.assertTrue(all(identifier.startswith(parent + ".helper") for identifier in ids))
                self.assertTrue(all(helper["LSUIElement"] is True for helper in helpers))


class DiskImageTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory()
        self.addCleanup(temporary.cleanup)
        self.volume = Path(temporary.name)
        self.app = self.volume / "Watra.app"
        self.app.mkdir()
        self.link = self.volume / "Applications"
        self.link.symlink_to("/Applications")
        layout = Path(__file__).resolve().parents[1] / "assets/Watra.dmg-layout"
        (self.volume / ".DS_Store").write_bytes(layout.read_bytes())

    def test_drag_target_is_system_applications(self):
        self.assertEqual(check_layout(self.volume), self.app)
        self.link.unlink()
        self.link.symlink_to(Path.home() / "Applications")
        with self.assertRaisesRegex(ValueError, "must point to"):
            check_layout(self.volume)

    def test_app_cannot_be_a_shortcut(self):
        self.app.rmdir()
        self.app.symlink_to("/Applications/Watra.app")
        with self.assertRaises(ValueError):
            check_layout(self.volume)

    def test_extra_installer_is_rejected(self):
        (self.volume / "Installer.pkg").touch()
        with self.assertRaises(ValueError):
            check_layout(self.volume)

    def test_bundle_comparison_detects_content_mode_and_link_changes(self):
        binary = self.app / "Watra"
        binary.write_bytes(b"first")
        binary.chmod(0o755)
        link = self.app / "link"
        link.symlink_to("Watra")
        expected = dict(manifest(self.app))
        binary.write_bytes(b"other")
        self.assertNotEqual(dict(manifest(self.app)), expected)
        binary.write_bytes(b"first")
        binary.chmod(0o644)
        self.assertNotEqual(dict(manifest(self.app)), expected)
        binary.chmod(0o755)
        link.unlink()
        link.symlink_to("other")
        self.assertNotEqual(dict(manifest(self.app)), expected)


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
