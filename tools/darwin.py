#!/usr/bin/env python3
"""Prepare a persistent, independently bootable Darwin MVP disk without overwriting data."""
import argparse
import os
from pathlib import Path
import runpy
import tempfile

from smoke import ROOT, Minik, contains

provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
formats = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
PROGRAMS = ("hello", "probe", "seven", "repeat")
DEFAULT_DISK = ROOT / "build/minik-data.img"


def existing(disk, programs):
    if disk.is_symlink() or not disk.is_file():
        raise ValueError(f"{disk}: expected a regular disk, not a symlink or device")
    image = disk.read_bytes()
    nodes = formats["validate_image"](image)
    if int.from_bytes(image[8:12], "little") != 3:
        raise ValueError(f"{disk}: expected the Darwin MVP's MinikFS v3 disk")
    for name, program in programs.items():
        index = next((i for i, node in enumerate(nodes)
                      if node is not None and node[3] == f"/data/{name}".encode()), None)
        if index is None:
            raise ValueError(f"{disk}: missing /data/{name}; existing disk retained unchanged")
        length = int.from_bytes(image[512 + index * 64 + 4:512 + index * 64 + 8], "little")
        start = formats["METADATA"] + index * formats["LARGE_CAPACITY"]
        if image[start:start + length] != program.read_bytes():
            raise ValueError(f"{disk}: /data/{name} differs; use --disk with a new filename")
        mode = int.from_bytes(image[formats["DATA"] + index * 16 + 8:
                                    formats["DATA"] + index * 16 + 12], "little")
        if nodes[index][0] != 1 or mode & 0o111 == 0:
            raise ValueError(f"{disk}: /data/{name} is not executable; disk retained unchanged")


def boot(disk, iso, log, verify=False):
    guest = Minik(network=False, disk=disk, iso=iso)
    try:
        startup = guest.until("minik> ")
        contains(startup, "/data mounted (v3")
        if verify:
            contains(guest.command("/data/hello"),
                     "Mach-O: hello from Darwin syscalls on Minik\n")
            contains(guest.command("/data/probe"),
                     "Mach-O: errors, carry and zero-fill OK\n")
            contains(guest.command("/bin/echo native-ELF-OK"), "native-ELF-OK\n")
        guest.halt()
    finally:
        guest.close()
        with log.open("ab") as output:
            output.write(guest.transcript)


def prepare(disk, iso, apps):
    disk, iso, apps = Path(disk), Path(iso), Path(apps)
    if (disk.resolve() == DEFAULT_DISK.resolve()
            or disk.exists() and DEFAULT_DISK.exists() and disk.samefile(DEFAULT_DISK)):
        raise ValueError("the normal Minik data disk must not be used for the Darwin MVP")
    if not iso.is_file():
        raise ValueError(f"{iso}: ISO missing; build it with make darwin")
    programs = {name: apps / name for name in PROGRAMS}
    for program in programs.values():
        if not program.is_file() or program.is_symlink():
            raise ValueError(f"{program}: example missing; build it with make darwin")
    if os.path.lexists(disk):
        existing(disk, programs)
        print(f"Preserving Darwin disk: {disk}")
        return
    disk.parent.mkdir(parents=True, exist_ok=True)
    log = disk.parent / "darwin.log"
    with tempfile.TemporaryDirectory(prefix="darwin-prepare-", dir=disk.parent) as directory:
        blank = Path(directory) / "blank.img"
        ready = Path(directory) / "ready.img"
        provision(blank)
        boot(blank, iso, log)
        formats["upgrade"](blank, ready,
                           additions=[f"/data/{name}={path}" for name, path in programs.items()])
        boot(ready, iso, log, verify=True)
        # Publish only a verified disk, atomically and without replacing an existing path.
        os.link(ready, disk)
    print(f"Darwin disk ready: {disk}")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--disk", type=Path, default=ROOT / "build/darwin/minik-data.img")
    parser.add_argument("--iso", type=Path, default=ROOT / "build/darwin/minik.iso")
    parser.add_argument("--apps", type=Path, default=ROOT / "build/darwin/apps")
    args = parser.parse_args()
    try:
        prepare(args.disk, args.iso, args.apps)
    except (OSError, ValueError, AssertionError) as error:
        parser.exit(1, f"Darwin preparation failed: {error}\n")
    print("Boot: make run-darwin")
    print("In Minik: /data/hello  or  /data/probe")


if __name__ == "__main__":
    main()
