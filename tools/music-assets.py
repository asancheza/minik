#!/usr/bin/env python3
"""Reproduce full CC0 songs from pinned author-published originals; no excerpts."""
import argparse
import hashlib
import json
from pathlib import Path
import subprocess
import urllib.request

ROOT = Path(__file__).resolve().parent.parent
SOURCE = "https://opengameart.org/content/instrumental-music3"
TRACKS = [
    ("final-bell", "Final Bell", "final_bell.mp3", "6e4e59bb7b3e308010b0fec0fe69c36485729bb7749f8580f82395e95aa7adf0"),
    ("night", "Night", "night.mp3", "35aff5bb74452b3c43259bc6bfaf6ce3909fac815ad7e5e1b5edd16e498bf86a"),
    ("inspiration", "Inspiration", "inspiration.mp3", "30082ed9fe27e1df007d0d152ac3b2931518b7135e0556a346580ebec4cea0e5"),
]

def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--out", type=Path, default=ROOT/"apps/music")
    parser.add_argument("--cache", type=Path, default=ROOT/"build/music-source")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    args.cache.mkdir(parents=True, exist_ok=True)
    catalog = []
    for slug,title,name,expected in TRACKS:
        original = args.cache/name
        url = "https://opengameart.org/sites/default/files/"+name
        if not original.exists():
            with urllib.request.urlopen(url,timeout=45) as response:
                data = response.read(4*1024*1024+1)
            if len(data) > 4*1024*1024:
                raise RuntimeError("original exceeds download bound")
            original.write_bytes(data)
        if digest(original) != expected:
            raise RuntimeError(f"author original changed: {name}; verify provenance before repinning")
        output = args.out/(slug+".mp2")
        subprocess.run(["ffmpeg","-v","error","-i",str(original),"-vn",
                        "-ar","48000","-ac","2","-c:a","mp2","-b:a","64k",
                        "-f","mp2","-y",str(output)],check=True)
        size = output.stat().st_size
        if not 0 < size <= 1024*1024 or size % 192:
            raise RuntimeError("encoded song exceeds native fixed-frame/input profile")
        catalog.append({"title":title,"artist":"pauliuw","license":"CC0-1.0",
                        "license_url":"https://creativecommons.org/publicdomain/zero/1.0/",
                        "source":SOURCE,"original_url":url,"original_sha256":expected,
                        "file":output.name,"sha256":digest(output),"bytes":size,
                        "duration_ms":size//192*24,"conversion":"Complete song, stereo MP2 64kbps/48kHz; no trimming"})
    (args.out/"catalog.json").write_text(json.dumps(catalog,indent=2)+"\n")
    print(args.out/"catalog.json")

if __name__ == "__main__":
    main()
