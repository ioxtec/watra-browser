"""Check an update archive against a trusted earlier Watra bundle without installing it."""
import argparse
from pathlib import Path
import plistlib
import re
import subprocess
from tempfile import TemporaryDirectory
from xml.etree import ElementTree

from appcast import NS, RELEASES
from release import version_tuple


def verify_signature(key, signature, path):
    subprocess.run(["xcrun", "swift", Path(__file__).with_name("verify.swift"),
                    key, signature, path], check=True)


def verified_feed(key, data):
    # Sparkle signs the original XML bytes, including whitespace and comments.
    xml, marker, trailer = data.rpartition(b"<!-- sparkle-signatures:")
    match = re.fullmatch(rb"\nedSignature: ([A-Za-z0-9+/=]+)\nlength: ([0-9]+)\n-->\n?", trailer)
    if not marker or not match or int(match[2]) != len(xml):
        raise ValueError("Missing or invalid Sparkle signature trailer")
    with TemporaryDirectory() as directory:
        payload = Path(directory) / "appcast.xml"
        payload.write_bytes(xml)
        verify_signature(key, match[1].decode("ascii"), payload)
    return ElementTree.fromstring(xml)


def check_metadata(previous, item, archive):
    version = item.findtext(f"{{{NS}}}shortVersionString", "")
    if not re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version):
        raise ValueError("Invalid Watra version")
    if item.findtext(f"{{{NS}}}version") != version:
        raise ValueError("Build and display versions differ")
    if version_tuple(version) <= version_tuple(previous["CFBundleVersion"]):
        raise ValueError("Expected an upgrade to a newer build")
    enclosure = item.find("enclosure")
    name = f"Watra-{version}-macOS-arm64.zip"
    if archive.name != name or enclosure is None or enclosure.get("url") != f"{RELEASES}/v{version}/{name}":
        raise ValueError("Unexpected update archive or download URL")
    if enclosure.get("length") != str(archive.stat().st_size):
        raise ValueError("Archive length differs from the feed")
    return enclosure.attrib[f"{{{NS}}}edSignature"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("previous_app", type=Path)
    parser.add_argument("archive", type=Path, help="release ZIP beside its appcast.xml")
    args = parser.parse_args()
    previous = plistlib.loads((args.previous_app / "Contents/Info.plist").read_bytes())
    if previous["CFBundleIdentifier"] != "com.ioxtec.watra":
        parser.error("Expected a previous Watra application")
    key = previous["SUPublicEDKey"]
    feed = verified_feed(key, args.archive.with_name("appcast.xml").read_bytes())
    items = feed.findall("./channel/item")
    if len(items) != 1:
        parser.error("Expected a single release in the Watra feed")
    signature = check_metadata(previous, items[0], args.archive)
    verify_signature(key, signature, args.archive)
    print(f"Verified {args.archive.name} against Watra {previous['CFBundleVersion']}")


if __name__ == "__main__":
    main()
