"""Give hidden CEF helpers distinct Launch Services identities before signing."""
import plistlib
import re
import sys
from pathlib import Path


def configure_helpers(app):
    contents = app / "Contents"
    parent = plistlib.loads((contents / "Info.plist").read_bytes())["CFBundleIdentifier"]
    helpers = sorted((contents / "Frameworks").glob("watra-desktop Helper*.app"))
    if not helpers:
        raise ValueError("No Watra CEF helpers found")
    identifiers = set()
    for helper in helpers:
        role = re.fullmatch(r"watra-desktop Helper(?: \(([A-Za-z0-9-]+)\))?", helper.stem)
        if not role:
            raise ValueError(f"Unknown CEF helper name: {helper.name}")
        identifier = f"{parent}.helper"
        if role[1]:
            identifier += "." + role[1].lower()
        if identifier in identifiers:
            raise ValueError(f"Duplicate helper identifier: {identifier}")
        identifiers.add(identifier)
        path = helper / "Contents/Info.plist"
        info = plistlib.loads(path.read_bytes())
        if info.get("CFBundleExecutable") != helper.stem:
            raise ValueError(f"Unexpected executable in {helper.name}")
        # bundle-cef-app copies the parent identifier into every helper.
        info["CFBundleIdentifier"] = identifier
        info["LSUIElement"] = True
        path.write_bytes(plistlib.dumps(info))


if __name__ == "__main__":
    configure_helpers(Path(sys.argv[1]))
