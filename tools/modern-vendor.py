#!/usr/bin/env python3
"""Verify pinned decoder sources; optionally compare originals to official archives."""
import argparse
import hashlib
import json
from pathlib import Path
import tarfile

ROOT = Path(__file__).resolve().parent.parent / "apps/media-modern"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--archives", type=Path,
                        help="Directory containing the three pinned official source archives")
    args = parser.parse_args()
    manifest = json.loads((ROOT / "vendor-manifest.json").read_text())
    archives = {}
    try:
        if args.archives:
            for name, upstream in manifest["upstreams"].items():
                path = args.archives / upstream["archive_file"]
                if hashlib.sha256(path.read_bytes()).hexdigest() != upstream["archive_sha256"]:
                    raise RuntimeError(f"Official archive hash mismatch: {path}")
                archives[name] = tarfile.open(path)
        expected = set()
        for item in manifest["files"]:
            relative = Path(item["path"])
            if relative.is_absolute() or ".." in relative.parts:
                raise RuntimeError("Manifest path escapes vendor directory")
            expected.add(relative.as_posix())
            data = (ROOT / "vendor" / relative).read_bytes()
            if len(data) != item["bytes"] or hashlib.sha256(data).hexdigest() != item["sha256"]:
                raise RuntimeError(f"Vendored file identity changed: {relative}")
            library = relative.parts[0]
            if library in archives and not item["generated"]:
                member = manifest["upstreams"][library]["archive_root"] + "/" + "/".join(relative.parts[1:])
                original = archives[library].extractfile(member)
                if original is None or original.read() != data:
                    raise RuntimeError(f"Upstream source differs: {relative}")
        actual = {p.relative_to(ROOT / "vendor").as_posix()
                  for p in (ROOT / "vendor").rglob("*") if p.is_file()}
        if actual != expected:
            raise RuntimeError("Vendor contains missing or unpinned files")
        for source in (ROOT / "sources.txt").read_text().splitlines():
            if source not in expected:
                raise RuntimeError(f"Compilation source is not pinned: {source}")
        print(f"PASS {len(expected)} pinned decoder/config/license files; "
              f"official archives {'compared' if archives else 'not supplied'}")
    finally:
        for archive in archives.values():
            archive.close()


if __name__ == "__main__":
    main()
