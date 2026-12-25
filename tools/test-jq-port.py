#!/usr/bin/env python3
"""Focused host checks for pinned-source safety and Minik build adaptations."""
import importlib.util
import io
import json
from pathlib import Path
import subprocess
import tarfile
import tempfile
import unittest

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("jq_sources", ROOT / "tools/jq-sources.py")
sources = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sources)


class SourceSafety(unittest.TestCase):
    def archive(self, entries):
        data = io.BytesIO()
        with tarfile.open(fileobj=data, mode="w") as archive:
            for name, kind, target in entries:
                member = tarfile.TarInfo(name)
                member.type = kind
                member.linkname = target
                archive.addfile(member)
        data.seek(0)
        return tarfile.open(fileobj=data)

    def test_upstream_hardlink_allowed(self):
        with self.archive([("jq/file", tarfile.REGTYPE, ""),
                           ("jq/copy", tarfile.LNKTYPE, "jq/file")]) as archive:
            self.assertEqual(len(sources.validate(archive, "jq")), 2)

    def test_escape_and_special_members_rejected(self):
        for name, kind, target in [
            ("../file", tarfile.REGTYPE, ""),
            ("/jq/file", tarfile.REGTYPE, ""),
            ("jq/../file", tarfile.REGTYPE, ""),
            ("other/file", tarfile.REGTYPE, ""),
            ("jq/link", tarfile.SYMTYPE, "/tmp"),
            ("jq/link", tarfile.LNKTYPE, "../outside"),
            ("jq/link", tarfile.LNKTYPE, "jq/missing"),
            ("jq/device", tarfile.CHRTYPE, ""),
            ("jq\\file", tarfile.REGTYPE, ""),
        ]:
            with self.subTest(name=name, kind=kind):
                with self.archive([(name, kind, target)]) as archive:
                    with self.assertRaises(ValueError):
                        sources.validate(archive, "jq")

    def test_duplicates_rejected(self):
        with self.archive([("jq/file", tarfile.REGTYPE, ""),
                           ("jq/file", tarfile.REGTYPE, "")]) as archive:
            with self.assertRaises(ValueError):
                sources.validate(archive, "jq")

    def test_normalized_duplicates_rejected(self):
        with self.archive([("jq/file", tarfile.REGTYPE, ""),
                           ("jq/./file", tarfile.REGTYPE, "")]) as archive:
            with self.assertRaises(ValueError):
                sources.validate(archive, "jq")

    def test_cached_checksum_checked_before_extraction(self):
        source = {"name": "jq", "root": "jq", "url": "https://example.invalid/jq.tar.gz",
                  "sha256": "0" * 64}
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            (output / "downloads").mkdir()
            (output / "downloads/jq.tar.gz").write_bytes(b"corrupt")
            with self.assertRaisesRegex(ValueError, "checksum mismatch"):
                sources.prepare(source, output, True)
            self.assertFalse((output / "sources").exists())


class UpstreamAdaptation(unittest.TestCase):
    def test_patch_applies_to_pinned_release(self):
        manifest = json.loads((ROOT / "user/jq/sources.json").read_text())
        source = manifest["sources"][0]
        with tempfile.TemporaryDirectory() as directory:
            output = Path(directory)
            archive_path = ROOT / "build/ports-jq/downloads/jq-1.8.2.tar.gz"
            with tarfile.open(archive_path, "r:gz") as archive:
                sources.extract_verified(archive, output, source["root"])
            subprocess.run(["git", "apply", "--check", "--recount",
                            str(ROOT / "user/jq/minik.patch")],
                           cwd=output / source["root"], check=True)


if __name__ == "__main__":
    unittest.main()
