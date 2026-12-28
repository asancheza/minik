#!/usr/bin/env python3
"""Prepare licensed, checksum-pinned tmux dependencies without host libraries."""
import hashlib
import importlib.util
import json
from pathlib import Path
import tarfile
import tempfile
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[2]
PORT = ROOT / "user/tmux"
OUT = ROOT / "build/tmux"

def adapt():
    patches = [("tmux-3.5a", PORT / "minik.patch"),
               ("libevent-2.1.12-stable", PORT / "libevent.patch"),
               ("ncurses-6.5", PORT / "ncurses.patch")]
    digest = hashlib.sha256(b"".join(patch.name.encode() + b"\0" + patch.read_bytes()
                                    for _, patch in patches)).hexdigest()
    marker = OUT / ".platform-ready"
    if marker.exists():
        if marker.read_text().strip() != digest:
            raise RuntimeError("tmux platform patch changed; use a fresh source tree")
        return
    for directory, patch in patches:
        subprocess.run(["patch", "--batch", "--forward", "-p1", "-i", str(patch)],
                       cwd=OUT / directory, check=True)
    marker.write_text(digest + "\n")


def main():
    spec = importlib.util.spec_from_file_location("verified_sources", ROOT / "tools/jq-sources.py")
    verified = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(verified)
    manifest_bytes = (PORT / "sources.json").read_bytes()
    width = json.loads((PORT / "width.json").read_text())
    for name, expected in width["files"].items():
        path = PORT / "upstream/musl-width" / name
        if hashlib.sha256(path.read_bytes()).hexdigest() != expected:
            raise ValueError(f"Unicode source checksum mismatch: {path}")
    digest = hashlib.sha256(manifest_bytes).hexdigest()
    marker = OUT / ".sources-ready"
    if marker.exists():
        if marker.read_text().strip() != digest:
            raise RuntimeError("tmux source manifest changed; use a fresh build directory")
        adapt()
        return
    OUT.mkdir(parents=True, exist_ok=True)
    for source in json.loads(manifest_bytes)["sources"]:
        archive_path = PORT / "upstream" / source["url"].rsplit("/", 1)[1]
        if hashlib.sha256(archive_path.read_bytes()).hexdigest() != source["sha256"]:
            raise ValueError(f"source checksum mismatch: {archive_path}")
        destination = OUT / source["root"]
        if destination.exists():
            raise FileExistsError(f"refusing to overwrite unverified source tree: {destination}")
        with tarfile.open(archive_path, "r:gz") as archive:
            with tempfile.TemporaryDirectory(dir=OUT) as directory:
                verified.extract_verified(archive, Path(directory), source["root"])
                shutil.move(str(Path(directory) / source["root"]), destination)
        print(f"{source['name']} {source['version']}: verified {source['sha256']}", flush=True)
    marker.write_text(digest + "\n")
    adapt()


if __name__ == "__main__":
    main()
