#!/usr/bin/env python3
"""Prove persistent desktop startup on a private copy across two cold boots."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess
import tempfile

from minikwm import Monitor, key, screenshot
from smoke import Minik, contains, free_pages


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--source-stopped", action="store_true", required=True)
    parser.add_argument("--command", required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    if args.scale == 2:
        original_popen = subprocess.Popen
        def hidpi(command, **kwargs):
            if command[0] == "qemu-system-x86_64":
                command = command[:1] + ["-vga", "std", "-global", "VGA.vgamem_mb=32"] + command[1:]
            return original_popen(command, **kwargs)
        subprocess.Popen = hidpi
    if args.source.is_symlink() or not args.source.is_file():
        raise ValueError("source must be a regular stopped image")
    iso, source = args.iso.resolve(), args.source.resolve()
    command = args.command
    if (not command or len(command.encode("utf-8")) > 256
            or any(char in command for char in "\r\n")):
        raise ValueError("expected one bounded UTF-8 startup command")
    original = hashlib.sha256(source.read_bytes()).hexdigest()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"coldboot-{args.cpus}-",
                                dir=args.evidence)).resolve()
    disk = root / "desktop.img"
    shutil.copyfile(source, disk)
    results = []
    for number in (1, 2):
        guest = Minik(iso=iso, disk=disk, network=False, cpus=args.cpus,
                      qmp=root / f"qmp-{number}.sock")
        monitor = None
        try:
            boot = guest.until("(ESC exits)", timeout=90)
            contains(boot, f"init: pid 1 ready; startup {command}\n")
            contains(boot, "minikwm: ready")
            if args.scale == 2:
                contains(boot, "scale=2 logical=1280x800 native-font=32px")
            monitor = Monitor(root / f"qmp-{number}.sock")
            image = screenshot(monitor, root / f"boot-{number}.ppm")
            assert image[:2] == (1280 * args.scale, 800 * args.scale), image[:2]
            assert any(image[2]), "desktop framebuffer is entirely black"
            key(monitor, "f10")
            recovery = guest.until("minik> ", timeout=90)
            contains(recovery, "init: startup exited (0); console recovery /bin/sh")
            contains(guest.command("cat /data/desktop-startup"), command)
            contains(guest.command("echo coldboot-recovery"), "coldboot-recovery")
            available = free_pages(guest.command("mem"))
            results.append({"boot": number, "dimensions": list(image[:2]),
                            "free_pages_after_recovery": available})
            guest.halt()
        finally:
            if monitor:
                monitor.close()
            (root / f"boot-{number}.log").write_bytes(guest.transcript)
            guest.close()
    assert results[0]["free_pages_after_recovery"] == results[1]["free_pages_after_recovery"]
    assert hashlib.sha256(source.read_bytes()).hexdigest() == original
    report = {"cpus": args.cpus, "ram_mib": 128, "scale": args.scale, "command": command,
              "source_sha256": original, "source_unchanged": True,
              "same_private_disk_two_cold_boots": True, "boots": results}
    (root / "proof.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"PASS persistent native desktop: {root}", flush=True)


if __name__ == "__main__":
    main()
