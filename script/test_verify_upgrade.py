"""Check release selection before invoking the Swift signature verifier."""
from pathlib import Path
from tempfile import TemporaryDirectory
import unittest
from xml.etree import ElementTree

from verify_upgrade import NS, RELEASES, check_metadata, verified_feed


class UpgradeTests(unittest.TestCase):
    def setUp(self):
        directory = TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        self.archive = Path(directory.name) / "Watra-0.2.10-macOS-arm64.zip"
        self.archive.write_bytes(b"test")
        self.previous = {"CFBundleVersion": "0.2.9"}
        self.item = ElementTree.fromstring(f"""
            <item xmlns:sparkle="{NS}">
                <sparkle:shortVersionString>0.2.10</sparkle:shortVersionString>
                <sparkle:version>0.2.10</sparkle:version>
                <enclosure url="{RELEASES}/v0.2.10/{self.archive.name}"
                           length="4" sparkle:edSignature="sample"/>
            </item>""")

    def test_unsigned_or_truncated_feed(self):
        for feed in (b"<rss/>", b"<rss/><!-- sparkle-signatures:\nedSignature: AAAA\nlength: 7\n-->"):
            with self.subTest(feed=feed), self.assertRaisesRegex(ValueError, "trailer"):
                verified_feed("unused", feed)

    def test_numeric_version_order(self):
        self.assertEqual(check_metadata(self.previous, self.item, self.archive), "sample")

    def test_same_or_older_version(self):
        for version in ("0.2.10", "0.3.0"):
            with self.subTest(version=version), self.assertRaisesRegex(ValueError, "newer"):
                check_metadata({"CFBundleVersion": version}, self.item, self.archive)

    def test_truncated_archive(self):
        self.archive.write_bytes(b"tes")
        with self.assertRaisesRegex(ValueError, "length"):
            check_metadata(self.previous, self.item, self.archive)

    def test_unexpected_download_host(self):
        self.item.find("enclosure").set("url", f"https://example.invalid/{self.archive.name}")
        with self.assertRaisesRegex(ValueError, "URL"):
            check_metadata(self.previous, self.item, self.archive)
