#!/usr/bin/env python3
"""Prepare licensed real photographs; runtime decoding and motion happen in Minik."""
import argparse
import hashlib
import html
import json
import re
from pathlib import Path
from PIL import Image, ImageOps

PHOTOS = [
    ("fuji", "Mount Fuji, Japan", "Mount Fuji at sunset, March 2025.jpg"),
    ("alps", "Lauterbrunnen, Swiss Alps", "Lauterbrunnen-valley.jpg"),
    ("patagonia", "Perito Moreno, Patagonia", "Perito Moreno Glacier Patagonia Argentina Luca Galuzzi 2005.JPG"),
    ("iceland", "Selfoss, Iceland", "Selfoss July 2014.JPG"),
    ("canyon", "Grand Canyon, Arizona", "Grand Canyon view from Pima Point 2010.jpg"),
    ("norway", "Lofoten, Norway", "Flakstadpollen (1).jpg"),
]

def digest(data):
    return hashlib.sha256(data).hexdigest()

def prepare(source, target):
    metadata = json.loads((source / "commons-metadata.json").read_text())
    pages = {p["title"]: p for p in metadata["query"]["pages"].values()}
    target.mkdir(parents=True, exist_ok=True)
    records = []
    for key, label, title in PHOTOS:
        info = pages["File:" + title]["imageinfo"][0]
        fields = info["extmetadata"]
        license_name = fields["LicenseShortName"]["value"]
        if license_name not in ("CC0", "CC BY-SA 2.5", "CC BY-SA 3.0", "CC BY-SA 4.0"):
            raise ValueError(f"Unverified redistribution license: {license_name}")
        original = (source / f"{key}.original").read_bytes()
        image = ImageOps.exif_transpose(Image.open(source / f"{key}.original")).convert("RGB")
        image = ImageOps.fit(image, (384, 240), method=Image.Resampling.LANCZOS)
        full = target / f"{key}.jpg"
        image.save(full, quality=88, optimize=True, progressive=False, subsampling=2)
        if full.stat().st_size > 65536:
            raise ValueError(f"JPEG exceeds native 64KiB input bound: {key}")
        thumb = target / f"{key}-thumb.jpg"
        image.resize((96, 60), Image.Resampling.LANCZOS).save(thumb, quality=80, optimize=True)
        records.append(dict(
            id=key, name=label, source_page=info["descriptionurl"],
            source_url=info["url"].split("?")[0],
            author=html.unescape(re.sub("<[^>]+>", "", fields["Artist"]["value"])),
            license=license_name, license_url=fields["LicenseUrl"]["value"],
            source_sha256=digest(original), asset_sha256=digest(full.read_bytes()),
            thumbnail_sha256=digest(thumb.read_bytes()), asset_bytes=full.stat().st_size,
            changes="EXIF orientation, centered crop, resize to384x240, JPEG compression; thumbnail96x60",
        ))
    (target / "manifest.json").write_text(json.dumps(records, indent=2, ensure_ascii=True) + "\n")
    notice = ["# World photograph backgrounds", "",
              "These are real photographs, not generated landscapes. No endorsement is implied.",
              "Prepared derivatives retain each source license. Code has a separate license.",
              "Changes: EXIF orientation, centered crop, 384x240 JPEG; 96x60 thumbnail.",
              "Native raster is 384x240, regardless of scanout resolution; motion is software zoom/pan.",
              "See manifest.json for original, derivative and thumbnail SHA-256 hashes.", ""]
    for record in records:
        notice.extend([f"## {record['name']}", "",
                       f"Author: {record['author']}",
                       f"License: {record['license']} - {record['license_url']}",
                       f"Source page: {record['source_page']}",
                       f"Original image: {record['source_url']}", ""])
    (target / "NOTICE.md").write_text("\n".join(notice) + "\n")

if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("source", type=Path)
    parser.add_argument("target", type=Path)
    args = parser.parse_args()
    prepare(args.source, args.target)
