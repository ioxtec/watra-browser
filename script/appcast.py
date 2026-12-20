"""Sign one release archive and its Sparkle feed. Run from the repository root."""
import html
import os
import plistlib
import subprocess
import xml.etree.ElementTree as ET
from pathlib import Path

NS = "http://www.andymatuschak.org/xml-namespaces/sparkle"
RELEASES = "https://github.com/ioxtec/watra-browser/releases/download"
ET.register_namespace("sparkle", NS)


def sign(*args):
    secret = os.environ.get("SPARKLE_PRIVATE_KEY")
    if os.environ.get("GITHUB_ACTIONS") and not secret:
        raise RuntimeError("Missing Sparkle signing secret")
    options = ["--ed-key-file", "-"] if secret else ["--account", "ioxtec.watra.release"]
    return subprocess.check_output(
        ["target/sparkle/bin/sign_update", *options, *args],
        input=secret, text=True,
    ).strip()


def generate(directory, base_url=None):
    info = plistlib.loads((directory / "Watra.app/Contents/Info.plist").read_bytes())
    version = info["CFBundleShortVersionString"]
    archive = directory / f"Watra-{version}-macOS-arm64.zip"
    signature = sign("-p", archive)
    feed = ET.Element("rss", version="2.0")
    channel = ET.SubElement(feed, "channel")
    ET.SubElement(channel, "title").text = "Watra"
    item = ET.SubElement(channel, "item")
    ET.SubElement(item, "title").text = f"Watra {version}"
    for field, key in [
        ("version", "CFBundleVersion"),
        ("shortVersionString", "CFBundleShortVersionString"),
        ("minimumSystemVersion", "LSMinimumSystemVersion"),
    ]:
        ET.SubElement(item, f"{{{NS}}}{field}").text = info[key]
    notes = (directory / "RELEASE_NOTES.md").read_text()
    ET.SubElement(item, "description").text = "<br>".join(map(html.escape, notes.splitlines()))
    base_url = base_url or f"{RELEASES}/v{version}"
    ET.SubElement(item, "enclosure", {
        "url": f"{base_url}/{archive.name}",
        "length": str(archive.stat().st_size),
        "type": "application/octet-stream",
        f"{{{NS}}}edSignature": signature,
    })
    path = directory / "appcast.xml"
    ET.ElementTree(feed).write(path, encoding="utf-8", xml_declaration=True)
    sign(path)
    sign("--verify", path)
    subprocess.run(["xcrun", "swift", "script/verify.swift", info["SUPublicEDKey"],
                    signature, archive], check=True)


if __name__ == "__main__":
    generate(Path("target/dist"))
