#!/usr/bin/env python3
"""Subset licensed DejaVu fonts into bounded native fallback resources."""
import argparse
import hashlib
import json
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

FACES = {
    "browser-sans.ttf": "DejaVuSans.ttf",
    "browser-sans-bold.ttf": "DejaVuSans-Bold.ttf",
    "browser-serif.ttf": "DejaVuSerif.ttf",
    "browser-serif-bold.ttf": "DejaVuSerif-Bold.ttf",
}


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    # General Latin/Greek/Cyrillic and punctuation coverage, not a website-specific glyph list.
    characters = set(range(0x20, 0x530))
    characters.update(range(0x2000, 0x2300))
    records = []
    for name, source in FACES.items():
        original = args.source / source
        font = TTFont(original, recalcTimestamp=False)
        options = subset.Options()
        options.layout_features = ["kern"]
        options.name_IDs = [0, 1, 2, 4, 6, 13, 14]
        options.notdef_glyph = True
        options.notdef_outline = True
        subsetter = subset.Subsetter(options=options)
        subsetter.populate(unicodes=characters)
        subsetter.subset(font)
        target = args.out / name
        font.save(target)
        font.close()
        data = target.read_bytes()
        if len(data) > 512 * 1024:
            raise ValueError(f"{name} exceeds the unchanged native font byte limit")
        records.append({"file": name, "bytes": len(data),
                        "sha256": hashlib.sha256(data).hexdigest(),
                        "source": source,
                        "source_sha256": hashlib.sha256(original.read_bytes()).hexdigest(),
                        "requested_unicode_ranges": ["U+0020-052F", "U+2000-22FF"],
                        "license": "apps/assets/DEJAVU-LICENSE"})
    (args.out / "browser-fonts.json").write_text(json.dumps(records, indent=2) + "\n")


if __name__ == "__main__":
    main()
