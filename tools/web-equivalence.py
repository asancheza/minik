#!/usr/bin/env python3
"""Capture and compare a real-site corpus; Chrome is never Minik's renderer."""
import argparse
import json
import re
import subprocess
import sys
from pathlib import Path
from urllib.parse import urlsplit

ROOT = Path(__file__).resolve().parent.parent


def sites(path):
    entries = json.loads(path.read_text())
    if not isinstance(entries, list) or not 10 <= len(entries) <= 20:
        raise ValueError("Equivalence corpus requires 10 to 20 sites")
    ids, urls = set(), set()
    for entry in entries:
        if not isinstance(entry, dict):
            raise ValueError("Site must be an object")
        name, url = entry.get("id"), entry.get("url")
        if not isinstance(name, str) or not re.fullmatch(r"[a-z][a-z0-9-]{0,63}", name):
            raise ValueError("Invalid site identifier")
        if not isinstance(url, str):
            raise ValueError("Missing site URL")
        address = urlsplit(url)
        if (address.scheme != "https" or not address.hostname or address.username
                or address.password or url in urls or name in ids):
            raise ValueError("Corpus URLs must be unique public HTTPS addresses without credentials")
        ids.add(name)
        urls.add(url)
    return entries


def native_diagnostics(metadata):
    status = metadata["status"]
    state = re.findall(r"browser: state HTTP=(\d+).*?status=([^\n]*)", status)
    if not state:
        return {"http": None, "diagnostic": status, "rendering_established": False}
    http, diagnostic = state[-1]
    retained = metadata.get("page_retained", False)
    return {
        "http": None if retained else int(http), "diagnostic": diagnostic,
        "rendering_established": int(http) == 200 and diagnostic.startswith("PAGE LOADED")
            and not retained,
        "reclamation_verified": metadata.get("final_free_pages") is not None
            and metadata["baseline_free_pages"] == metadata["final_free_pages"],
    }


def gallery(rows, native, output):
    from PIL import Image, ImageDraw
    image = Image.new("RGB", (1128, ((len(rows) + 2) // 3) * 200), "#eef1f4")
    draw = ImageDraw.Draw(image)
    for index, row in enumerate(rows):
        x, y = index % 3 * 376, index // 3 * 200
        draw.text((x + 12, y + 8), row["id"], fill="#16202c")
        source = native / row["id"] / "live-web.png"
        if row.get("rendering_established") and source.is_file():
            with Image.open(source) as frame:
                preview = frame.crop((112, 172, 1168, 618)).convert("RGB")
                image.paste(preview.resize((352, 149), Image.Resampling.LANCZOS), (x + 12, y + 28))
            label = "Native capture; equivalence not established"
        else:
            label = "Requested page not rendered completely"
            draw.rectangle((x + 12, y + 28, x + 363, y + 176), fill="#e8dfe2")
            draw.text((x + 24, y + 82), "Capture/rendering failure: see battery.json", fill="#a12a3b")
        draw.text((x + 12, y + 181), label, fill="#475569")
    image.save(output / "native-gallery.png")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("mode", choices=("reference", "compare"))
    parser.add_argument("--manifest", type=Path,
                        default=ROOT / "tools/fixtures/web-equivalence-sites.json")
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--reference", type=Path)
    parser.add_argument("--native", type=Path)
    parser.add_argument("--chrome", type=Path)
    args = parser.parse_args()
    corpus = sites(args.manifest)
    if args.mode == "compare" and (args.native is None or args.reference is None):
        parser.error("compare requires --native and --reference")
    args.out.mkdir(parents=True, exist_ok=True)
    rows = []
    for site in corpus:
        target = args.out / site["id"]
        target.mkdir(exist_ok=True)
        row = dict(site)
        if args.mode == "reference":
            command = ["node", str(ROOT / "tools/web-reference.mjs"), "--url", site["url"],
                       "--out", str(target), "--width", "1056", "--height", "446"]
            if args.chrome is not None:
                command += ["--chrome", str(args.chrome)]
        else:
            native = args.native / site["id"]
            reference = args.reference / site["id"]
            required = [native / "preview.json", native / "live-web.png",
                        reference / "reference.json", reference / "reference.png"]
            missing = [str(path) for path in required if not path.is_file()]
            if missing:
                row["capture_error"] = f"Missing evidence: {missing}"
                rows.append(row)
                continue
            metadata = json.loads((native / "preview.json").read_text())
            row.update(native_diagnostics(metadata))
            if not row["rendering_established"]:
                row["comparison_skipped"] = "The requested page did not render completely; its error/retained image is not a visual-equivalence sample"
                row["equivalence"] = "not established"
                rows.append(row)
                print(f"{site['id']}: requested rendering failed", flush=True)
                continue
            command = [sys.executable, str(ROOT / "tools/web-compare.py"),
                       "--native", str(native / "live-web.png"),
                       "--native-metadata", str(native / "preview.json"),
                       "--reference", str(reference / "reference.png"),
                       "--reference-metadata", str(reference / "reference.json"),
                       "--out", str(target)]
        try:
            result = subprocess.run(command, check=True, text=True, capture_output=True, timeout=180)
        except subprocess.TimeoutExpired:
            row["capture_error"] = "Capture/comparison exceeded 180 seconds"
        except subprocess.CalledProcessError as error:
            row["capture_error"] = f"Exit {error.returncode}: {error.stderr[-4000:]}"
        else:
            (target / "tool-output.txt").write_text(result.stdout)
            if args.mode == "compare":
                comparison = json.loads(result.stdout)
                for field in ("mean_absolute_rgb_difference_0_255",
                              "pixels_above_channel_difference_32_percent", "warnings"):
                    row[field] = comparison[field]
                row["equivalence"] = "not established; metrics require visual and functional review"
        rows.append(row)
        print(f"{site['id']}: {row.get('capture_error', 'evidence captured')}", flush=True)
    report = {
        "mode": args.mode, "viewport": [1056, 446], "sites": rows,
        "interpretation": "Live originals, not domain-specific rewrites. Pixel differences are not "
            "compatibility percentages. HTTP 200 alone does not establish equivalence.",
    }
    (args.out / "battery.json").write_text(json.dumps(report, indent=2) + "\n")
    if args.mode == "compare":
        gallery(rows, args.native, args.out)
    if any("capture_error" in row or args.mode == "compare"
           and (not row.get("rendering_established") or not row.get("reclamation_verified"))
           for row in rows):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
