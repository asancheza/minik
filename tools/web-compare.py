#!/usr/bin/env python3
"""Compare native Minik page pixels with a separately captured Chrome reference."""
import argparse
import json
import math
from pathlib import Path

from PIL import Image, ImageChops, ImageDraw, ImageStat


def pixel_differences(difference):
    channels = difference.split()
    largest = ImageChops.lighter(ImageChops.lighter(channels[0], channels[1]), channels[2])
    changed = largest.point(lambda value: 255 if value > 32 else 0).histogram()[255]
    return {
        "mean_absolute_rgb_difference_0_255": round(sum(ImageStat.Stat(difference).mean) / 3, 4),
        "pixels_above_channel_difference_32_percent": round(
            100 * changed / (difference.width * difference.height), 4),
    }


def reference_region_differences(difference, boxes):
    regions = []
    for box in boxes:
        if box.get("visible") is not True:
            continue
        coordinates = [box.get(field) for field in ("x", "y", "width", "height")]
        if any(type(value) not in (int, float) or not math.isfinite(value)
               for value in coordinates):
            raise ValueError("Visible reference rectangle requires finite numeric geometry")
        x, y, width, height = coordinates
        if width <= 0 or height <= 0:
            raise ValueError("Visible reference rectangle must have positive dimensions")
        crop = [max(0, math.floor(x)), max(0, math.floor(y)),
                min(difference.width, math.ceil(x + width)),
                min(difference.height, math.ceil(y + height))]
        if crop[0] >= crop[2] or crop[1] >= crop[3]:
            continue
        regions.append({
            "tag": box.get("tag"),
            "id": box.get("id"),
            "text": box.get("text"),
            "reference_rectangle": coordinates,
            "clipped_pixel_rectangle": crop,
            **pixel_differences(difference.crop(crop)),
        })
    return regions


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--native", required=True, type=Path)
    parser.add_argument("--native-metadata", required=True, type=Path)
    parser.add_argument("--reference", required=True, type=Path)
    parser.add_argument("--reference-metadata", required=True, type=Path)
    parser.add_argument("--out", required=True, type=Path)
    parser.add_argument("--crop", nargs=4, type=int, default=[112, 172, 1056, 446],
                        metavar=("X", "Y", "WIDTH", "HEIGHT"))
    args = parser.parse_args()
    native_metadata = json.loads(args.native_metadata.read_text())
    reference_metadata = json.loads(args.reference_metadata.read_text())
    status = reference_metadata.get("status")
    if not isinstance(status, int) or not 200 <= status < 300:
        raise ValueError(f"Reference document was rejected: HTTP {status}")
    if native_metadata.get("scale") != 1:
        raise ValueError("Comparison requires a native scale1 capture; no rescaling is performed")
    if not native_metadata.get("binary_sha256"):
        raise ValueError("Native binary provenance is required")
    with Image.open(args.native) as image:
        native = image.convert("RGB")
    with Image.open(args.reference) as image:
        reference = image.convert("RGB")
    x, y, width, height = args.crop
    if x < 0 or y < 0 or width < 1 or height < 1 or x + width > native.width or y + height > native.height:
        raise ValueError("Native page crop lies outside the captured framebuffer")
    if reference.size != (width, height) or (
        reference_metadata.get("width"), reference_metadata.get("height")
    ) != reference.size:
        raise ValueError("Native page and reference must have the same viewport")
    native = native.crop((x, y, x + width, y + height))
    difference = ImageChops.difference(native, reference)
    warnings = []
    if native_metadata.get("page_retained"):
        warnings.append("Native retained its previous page; the requested page is not rendered")
    native_url = native_metadata.get("requested_url")
    if native_url and native_url != reference_metadata.get("url"):
        warnings.append("Native requested URL and reference final URL differ")
    frozen_hashes = {source["sha256"] for source in reference_metadata.get("frozen", [])}
    identical_sources = bool(frozen_hashes) and all(
        native_metadata.get(field) in frozen_hashes for field in ("html_sha256", "css_sha256")
    )
    if not identical_sources:
        warnings.append("Identical HTML/CSS bytes are not established; live content may differ")
    if not reference_metadata.get("loadComplete"):
        warnings.append("Reference full-load event was not observed")
    if reference_metadata.get("failedResources") or reference_metadata.get("imageErrors"):
        warnings.append("Reference contains resource failures; inspect reference metadata")
    report = {
        "native_renderer": "Native Minik",
        "reference_renderer": reference_metadata.get("renderer"),
        "native_binary_sha256": native_metadata["binary_sha256"],
        "native_requested_url": native_url,
        "reference_final_url": reference_metadata.get("url"),
        "native_crop": args.crop,
        "viewport": [width, height],
        "identical_supplied_html_css": identical_sources,
        **pixel_differences(difference),
        "reference_regions": reference_region_differences(
            difference, reference_metadata.get("boxes", [])),
        "region_interpretation": (
            "Pixels inside visible reference rectangles, clipped to the viewport; "
            "not native DOM geometry or isolated element pixels. "
            "Older metadata without explicit visibility has no regional measurements."
        ),
        "native_diagnostics": native_metadata.get("status", native_metadata.get("real_status")),
        "warnings": warnings,
        "interpretation": "Descriptive pixel differences, not a compatibility or perfection score",
        "comparison": "Native Minik left; Chrome reference right; no image rescaling",
        "difference": "Absolute RGB difference amplified four times for visibility",
    }
    args.out.mkdir(parents=True, exist_ok=True)
    native.save(args.out / "native-page.png")
    difference.point(lambda value: min(255, value * 4)).save(args.out / "difference.png")
    pair = Image.new("RGB", (width * 2, height + 24), "white")
    pair.paste(native, (0, 24))
    pair.paste(reference, (width, 24))
    draw = ImageDraw.Draw(pair)
    draw.text((8, 5), "Native Minik", fill="black")
    draw.text((width + 8, 5), "Chrome reference (not Minik)", fill="black")
    pair.save(args.out / "comparison.png")
    (args.out / "comparison.json").write_text(json.dumps(report, indent=2) + "\n")
    print(json.dumps(report, indent=2))


if __name__ == "__main__":
    main()
