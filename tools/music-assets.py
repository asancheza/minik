#!/usr/bin/env python3
"""Reproduce full CC0 songs from pinned author-published originals; no excerpts."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import tempfile
import urllib.request
import urllib.parse

ROOT = Path(__file__).resolve().parent.parent

def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT/"apps/music")
    parser.add_argument("--cache", type=Path, default=ROOT/"build/music-source")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    args.cache.mkdir(parents=True, exist_ok=True)
    catalog = json.loads((ROOT/"apps/music/catalog.json").read_text())
    for track in catalog:
        url = track["original_url"]
        name = urllib.parse.unquote(urllib.parse.urlsplit(url).path.rsplit("/", 1)[1])
        original = args.cache/name
        if not original.exists():
            with urllib.request.urlopen(url,timeout=45) as response:
                data = response.read(10*1024*1024+1)
            if len(data) > 10*1024*1024:
                raise RuntimeError("original exceeds download bound")
            original.write_bytes(data)
        if digest(original) != track["original_sha256"]:
            raise RuntimeError(f"author original changed: {name}; verify provenance before repinning")
        output = args.out/track["file"]
        bitrate = track.get("bitrate_kbps", 64)
        with tempfile.TemporaryDirectory(prefix="music-encode-", dir=args.out) as temporary:
            encoded = Path(temporary)/output.name
            subprocess.run(["ffmpeg","-v","error","-i",str(original),"-vn",
                            "-ar","48000","-ac","2","-c:a","mp2","-b:a",f"{bitrate}k",
                            "-f","mp2","-y",str(encoded)],check=True)
            size = encoded.stat().st_size
            if not 0 < size <= 1024*1024 or size % (bitrate * 3):
                raise RuntimeError("encoded song exceeds native fixed-frame/input profile")
            if size != track["bytes"] or digest(encoded) != track["sha256"]:
                raise RuntimeError(f"encoded output changed: {output.name}; inspect encoder/provenance, do not silently repin")
            encoded.replace(output)
    (args.out/"catalog.json").write_text(json.dumps(catalog,indent=2)+"\n")
    print(args.out/"catalog.json")

if __name__ == "__main__":
    main()
