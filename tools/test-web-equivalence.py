#!/usr/bin/env python3
"""Focused corpus validation and real keyboard-input regressions."""
import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def load(name, filename):
    spec = importlib.util.spec_from_file_location(name, ROOT / "tools" / filename)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


equivalence = load("equivalence", "web-equivalence.py")
browser = load("graphical_browser", "graphical-browser.py")


class CorpusTests(unittest.TestCase):
    def test_manifest_contains_twelve_unique_real_https_cases(self):
        corpus = equivalence.sites(ROOT / "tools/fixtures/web-equivalence-sites.json")
        self.assertEqual(len(corpus), 12)
        self.assertEqual(len({entry["url"] for entry in corpus}), 12)

    def test_credentials_and_duplicate_identifiers_are_rejected(self):
        corpus = equivalence.sites(ROOT / "tools/fixtures/web-equivalence-sites.json")
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "sites.json"
            for invalid in ("https://user:secret@example.org/", corpus[1]["url"]):
                changed = [dict(entry) for entry in corpus]
                changed[0]["url"] = invalid
                path.write_text(json.dumps(changed))
                with self.assertRaises(ValueError):
                    equivalence.sites(path)
            changed = [dict(entry) for entry in corpus]
            changed[0]["id"] = changed[1]["id"]
            path.write_text(json.dumps(changed))
            with self.assertRaises(ValueError):
                equivalence.sites(path)

    def test_uppercase_url_path_is_typed_without_rewriting_it(self):
        typed = []
        original = browser.key
        browser.key = lambda _qmp, *keys: typed.append(keys)
        try:
            browser.text(None, "/en-US/?A=B")
        finally:
            browser.key = original
        self.assertEqual(typed, [
            ("slash",), ("e",), ("n",), ("minus",), ("shift", "u"), ("shift", "s"),
            ("slash",), ("shift", "slash"), ("shift", "a"), ("equal",), ("shift", "b"),
        ])

    def test_rejected_or_retained_pages_are_not_successful_renderings(self):
        for http, retained in ((403, False), (200, True)):
            result = equivalence.native_diagnostics({
                "status": f"browser: state HTTP={http} nodes=10 status=PAGE LOADED",
                "page_retained": retained, "baseline_free_pages": 10, "final_free_pages": 10,
            })
            self.assertFalse(result["rendering_established"])
            self.assertEqual(result["http"], None if retained else http)
        self.assertFalse(equivalence.native_diagnostics({
            "status": "browser: state HTTP=200 nodes=10 status=PAGE LOADED",
            "baseline_free_pages": 10,
        })["reclamation_verified"])

    def test_gallery_never_shows_retained_content_as_the_requested_site(self):
        from PIL import Image
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            page = root / "retained"
            page.mkdir()
            Image.new("RGB", (1280, 800), "#00ff00").save(page / "live-web.png")
            equivalence.gallery([
                {"id": "retained", "rendering_established": False},
                {"id": "missing", "rendering_established": True},
            ], root, root)
            with Image.open(root / "native-gallery.png") as result:
                self.assertEqual(result.size, (1128, 200))
                self.assertEqual(result.getpixel((100, 120)), (232, 223, 226))
                self.assertEqual(result.getpixel((476, 120)), (232, 223, 226))


if __name__ == "__main__":
    unittest.main()
