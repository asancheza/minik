#!/usr/bin/env python3
"""Verify shipped complete recordings and their pinned public-license manifest."""
import hashlib
import json
from pathlib import Path
import unittest
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parent.parent


class CatalogTests(unittest.TestCase):
    def test_pinned_payloads_and_complete_frame_counts(self):
        catalog = json.loads((ROOT / "apps/music/catalog.json").read_text())
        self.assertGreater(len(catalog), 3)
        self.assertEqual(len({track["file"] for track in catalog}), len(catalog))
        for track in catalog:
            with self.subTest(track=track["title"]):
                name = track["file"]
                self.assertEqual(Path(name).name, name)
                data = (ROOT / "apps/music" / name).read_bytes()
                self.assertEqual(hashlib.sha256(data).hexdigest(), track["sha256"])
                self.assertEqual(len(data), track["bytes"])
                self.assertLessEqual(len(data), 1024 * 1024)
                size = track.get("bitrate_kbps", 64) * 3
                self.assertEqual(len(data) % size, 0)
                self.assertEqual(len(data) // size * 24, track["duration_ms"])
                for start in range(0, len(data), size):
                    self.assertEqual(data[start:start + 2], b"\xff\xfd")
                if "original_duration_ms" in track:
                    self.assertLess(abs(track["duration_ms"] - track["original_duration_ms"]), 150)

    def test_each_recording_has_explicit_public_license_and_official_sources(self):
        catalog = json.loads((ROOT / "apps/music/catalog.json").read_text())
        for track in catalog:
            with self.subTest(track=track["title"]):
                self.assertEqual(track["license"], "CC0-1.0")
                self.assertEqual(track["license_url"], "https://creativecommons.org/publicdomain/zero/1.0/")
                for field in ("source", "original_url"):
                    url = urlsplit(track[field])
                    self.assertEqual((url.scheme, url.netloc), ("https", "opengameart.org"))
                    self.assertFalse(url.query or url.fragment)
                self.assertEqual(len(bytes.fromhex(track["original_sha256"])), 32)
                self.assertTrue(track["artist"].isascii() and track["artist"])


if __name__ == "__main__":
    unittest.main()
