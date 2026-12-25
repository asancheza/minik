#!/usr/bin/env python3
"""Fetch and verify pinned upstream sources; reject unsafe archive members."""
import argparse
import hashlib
import json
from pathlib import Path, PurePosixPath
import shutil
import tarfile
import tempfile
import urllib.request

ROOT = Path(__file__).resolve().parent.parent


def validate(archive, root):
    members = archive.getmembers()
    names = set()
    total = 0
    for member in members:
        path = PurePosixPath(member.name)
        if (path.is_absolute() or ".." in path.parts or not path.parts
                or path.parts[0] != root or "\\" in member.name
                or not (member.isfile() or member.isdir() or member.islnk())
                or path.as_posix() in names or member.size < 0):
            raise ValueError(f"unsafe/duplicate archive member: {member.name!r}")
        names.add(path.as_posix())
        total += member.size
        if member.size > 32 * 1024 * 1024 or total > 128 * 1024 * 1024:
            raise ValueError("source archive exceeds extraction limit")
    ordinary = {member.name for member in members if member.isfile()}
    for member in members:
        if member.islnk() and member.linkname not in ordinary:
            raise ValueError(f"hardlink does not target an ordinary member: {member.name!r}")
    return members


def extract_verified(archive, destination, root):
    members = validate(archive, root)
    for member in members:
        path = destination / member.name
        if member.isdir():
            path.mkdir(parents=True, exist_ok=True)
            continue
        path.parent.mkdir(parents=True, exist_ok=True)
        # Materialize verified hardlinks as ordinary files; never create links.
        target = member.linkname if member.islnk() else member.name
        with archive.extractfile(target) as source, path.open("xb") as output:
            shutil.copyfileobj(source, output)
        path.chmod(member.mode & 0o777)


def prepare(source, output, offline):
    downloads = output / "downloads"
    downloads.mkdir(parents=True, exist_ok=True)
    archive_path = downloads / source["url"].rsplit("/", 1)[1]
    if not archive_path.exists():
        if offline:
            raise FileNotFoundError(f"offline source missing: {archive_path}")
        with tempfile.NamedTemporaryFile(dir=downloads, delete=False) as file:
            temporary = Path(file.name)
            try:
                with urllib.request.urlopen(source["url"], timeout=60) as response:
                    size = 0
                    while chunk := response.read(65536):
                        size += len(chunk)
                        if size > 16 * 1024 * 1024:
                            raise ValueError("download exceeds source archive limit")
                        file.write(chunk)
                file.flush()
                if hashlib.sha256(temporary.read_bytes()).hexdigest() != source["sha256"]:
                    raise ValueError(f"checksum mismatch: {source['name']}")
                temporary.replace(archive_path)
            finally:
                temporary.unlink(missing_ok=True)
    if hashlib.sha256(archive_path.read_bytes()).hexdigest() != source["sha256"]:
        raise ValueError(f"checksum mismatch: {archive_path}")
    with tarfile.open(archive_path, "r:gz") as archive:
        validate(archive, source["root"])
        destination = output / "sources" / source["root"]
        if destination.exists():
            raise FileExistsError(f"refusing to overwrite source tree: {destination}")
        destination.parent.mkdir(parents=True, exist_ok=True)
        with tempfile.TemporaryDirectory(dir=destination.parent) as temporary:
            extract_verified(archive, Path(temporary), source["root"])
            shutil.move(str(Path(temporary) / source["root"]), destination)
    print(f"{source['name']} {source['version']}: verified {source['sha256']}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, default=ROOT / "build/ports-jq")
    parser.add_argument("--offline", action="store_true")
    args = parser.parse_args()
    manifest = json.loads((ROOT / "user/jq/sources.json").read_text())
    for source in manifest["sources"]:
        prepare(source, args.output, args.offline)


if __name__ == "__main__":
    main()
