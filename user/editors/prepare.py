#!/usr/bin/env python3
"""Verify pinned upstream bytes, then apply the complete Minik patches."""
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tarfile

ROOT = Path(__file__).resolve().parents[2]
PORT = ROOT / "user/editors"
BUILD = ROOT / "build/editors"
manifest = json.loads((PORT / "manifest.json").read_text())
for name, path in (("kilo", "kilo.c"), ("nano", "nano-9.4.tar.xz")):
    source = PORT / "upstream" / path
    digest = hashlib.sha256(source.read_bytes()).hexdigest()
    if digest != manifest[name]["sha256"]:
        raise SystemExit(f"{name}: upstream source digest mismatch")
for name, path in (("kilo", "KILO-LICENSE"), ("nano", "NANO-COPYING")):
    digest = hashlib.sha256((PORT / "upstream" / path).read_bytes()).hexdigest()
    if digest != manifest[name]["license_sha256"]:
        raise SystemExit(f"{name}: upstream license digest mismatch")

BUILD.mkdir(parents=True, exist_ok=True)
shutil.copyfile(PORT / "upstream/kilo.c", BUILD / "kilo.c")
with tarfile.open(PORT / "upstream/nano-9.4.tar.xz") as archive:
    for member in archive.getmembers():
        path = Path(member.name)
        if path.is_absolute() or ".." in path.parts or member.issym() or member.islnk():
            raise SystemExit("unsafe upstream archive member")
        if path.parts[0] != "nano-9.4" or not (member.isfile() or member.isdir()):
            raise SystemExit("unexpected upstream archive member")
    archive.extractall(BUILD)
for name, directory in (("kilo", BUILD), ("nano", BUILD / "nano-9.4")):
    subprocess.run(
        ["patch", "--batch", "--fuzz=0", "-p1", "-i",
         str(PORT / "patches" / (name + "-minik.patch"))],
        cwd=directory, check=True,
    )
shutil.copyfile(PORT / "nano-config.h", BUILD / "nano-9.4/config.h")
(BUILD / "nano-9.4/src/revision.h").write_text(
    '#define MINIK_PORT "Minik ASCII tiny port"\n'
)
(BUILD / ".sources-ready").touch()
