#!/usr/bin/env python3
"""Verify and prepare pinned upstream compression code without network access."""
import hashlib
import json
from pathlib import Path
import subprocess
import sys
import tarfile

HERE = Path(__file__).resolve().parent
manifest = json.loads((HERE / "manifest.json").read_text())
archive = HERE / manifest["archive"]
if hashlib.sha256(archive.read_bytes()).hexdigest() != manifest["sha256"]:
    raise SystemExit("compression source archive checksum mismatch")
destination = Path(sys.argv[1]).resolve()
destination.mkdir(parents=True, exist_ok=True)
with tarfile.open(archive) as source:
    for member in source.getmembers():
        path = Path(member.name)
        if (path.parts[0] != manifest["root"] or ".." in path.parts or
                path.is_absolute() or not (member.isfile() or member.isdir())):
            raise SystemExit(f"unsafe compression source member: {member.name}")
    source.extractall(destination)
tree = destination / manifest["root"]
subprocess.run(["patch", "-p1", "--batch", "--forward", "--fuzz=0", "-i",
                str(HERE / "minik.patch")], cwd=tree, check=True)
