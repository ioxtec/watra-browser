"""Validate the Finder installation path without launching Watra or touching /Applications."""
from argparse import ArgumentParser
from contextlib import contextmanager
import hashlib
import os
from pathlib import Path
import plistlib
import subprocess
from tempfile import TemporaryDirectory


def check_layout(volume):
    visible = {p.name for p in volume.iterdir() if not p.name.startswith(".")}
    app = volume / "Watra.app"
    link = volume / "Applications"
    if visible != {"Watra.app", "Applications"} or app.is_symlink() or not app.is_dir():
        raise ValueError("Expected only Watra.app and the Applications shortcut")
    if not link.is_symlink() or os.readlink(link) != "/Applications":
        raise ValueError("The installer must point to /Applications")
    layout = Path(__file__).resolve().parents[1] / "assets/Watra.dmg-layout"
    if (volume / ".DS_Store").read_bytes() != layout.read_bytes():
        raise ValueError("Unexpected Finder layout")
    return app


@contextmanager
def mounted_app(image):
    with TemporaryDirectory() as directory:
        volume = Path(directory) / "volume"
        volume.mkdir()
        subprocess.run(["hdiutil", "attach", "-readonly", "-nobrowse", "-noautoopen",
                        "-mountpoint", volume, image.resolve()], check=True)
        try:
            yield check_layout(volume)
        finally:
            subprocess.run(["hdiutil", "detach", volume], check=True)


def copy_app(image, destination):
    with mounted_app(image) as app:
        subprocess.run(["ditto", app, destination], check=True)
    subprocess.run(["codesign", "--verify", "--deep", "--strict", destination], check=True)
    info = plistlib.loads((destination / "Contents/Info.plist").read_bytes())
    if info["CFBundleIdentifier"] != "com.ioxtec.watra":
        raise ValueError("Unexpected bundle identifier")
    if destination.stat().st_uid != os.getuid() or not os.access(destination, os.W_OK):
        raise ValueError("Copied app must be writable by its owner")


def manifest(root):
    for path in root.rglob("*"):
        if path.is_symlink():
            entry = ("link", path.readlink())
        elif path.is_file():
            with path.open("rb") as source:
                digest = hashlib.sha256()
                for block in iter(lambda: source.read(1024 * 1024), b""):
                    digest.update(block)
            entry = ("file", digest.digest(), path.stat().st_mode & 0o111)
        else:
            entry = ("directory",)
        yield path.relative_to(root), entry


def main():
    parser = ArgumentParser(description=__doc__)
    parser.add_argument("image", type=Path)
    parser.add_argument("source", type=Path)
    args = parser.parse_args()
    subprocess.run(["hdiutil", "verify", "-quiet", args.image], check=True)
    with TemporaryDirectory() as directory:
        app = Path(directory) / "Watra.app"
        copy_app(args.image, app)
        if dict(manifest(args.source)) != dict(manifest(app)):
            raise ValueError("Copied app differs from the signed source")


if __name__ == "__main__":
    main()
