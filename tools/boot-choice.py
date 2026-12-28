#!/usr/bin/env python3
"""Prove actual waiting Limine choices, native GUI and unchanged persistent startup."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import select
import shutil
import subprocess
import tempfile
import time

from minikwm import Monitor, key, screenshot, pixel, move, mouse
from smoke import Minik, ROOT, contains, free_pages

text = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))["text"]


def read_for(guest, seconds):
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        ready, _, _ = select.select([guest.process.stdout], [], [], 0.1)
        if ready:
            chunk = guest.process.stdout.read(8192)
            assert chunk, "QEMU exited while boot menu should be waiting"
            guest.transcript.extend(chunk)
            guest.pending.extend(chunk)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--source", type=Path, required=True)
    parser.add_argument("--source-stopped", action="store_true", required=True)
    parser.add_argument("--command", required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--music-dock", action="store_true", help="Click Settings in the ten-item Music Dock")
    parser.add_argument("--arcade-dock", action="store_true", help="Click Settings in the eleven-item Music/Arcade Dock")
    parser.add_argument("--expanded-dock", action="store_true", help="Click Settings in the twelve-item Music/Arcade/Trash Dock")
    parser.add_argument("--evidence", type=Path, required=True)
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"choice-{args.cpus}-{args.scale}-",
                                dir=args.evidence)).resolve()
    assert args.source.is_file() and not args.source.is_symlink()
    original = hashlib.sha256(args.source.read_bytes()).hexdigest()
    results = []
    for mode in ("cli", "desktop"):
        disk = root / f"{mode}.img"
        shutil.copyfile(args.source, disk)
        baseline = None
        for boot in (1, 2):
            name = f"{mode}-{boot}"
            guest = Minik(iso=args.iso.resolve(), disk=disk, network=False,
                          cpus=args.cpus, qmp=root / f"{name}.sock",
                          qemu_args=("-vga", "std", "-global", "VGA.vgamem_mb=32"))
            monitor = None
            try:
                monitor = Monitor(root / f"{name}.sock")
                read_for(guest, 6)
                waiting = guest.transcript.decode(errors="replace")
                assert "MINIK 0.1" not in waiting and "init: pid" not in waiting
                assert "minikwm: ready" not in waiting
                assert "Graphical desktop" in waiting and "Command line" in waiting, waiting
                screenshot(monitor, root / f"{name}-waiting.ppm")
                if mode == "cli":
                    key(monitor, "down")
                key(monitor, "ret")
                if mode == "desktop":
                    startup = guest.until("(ESC exits)", timeout=120)
                    contains(startup, "init: graphical desktop selected")
                    contains(startup, f"init: pid 1 ready; startup {args.command}\n")
                    contains(startup, "minikwm: ready")
                    if args.scale == 2:
                        contains(startup, "scale=2 logical=1280x800 native-font=32px")
                    image = screenshot(monitor, root / f"{name}-desktop.ppm")
                    assert image[:2] == (1280 * args.scale, 800 * args.scale)
                    selected_color = (25, 88, 183) if args.expanded_dock else (60, 82, 96)
                    assert pixel(image, 340 * args.scale, 300 * args.scale) == selected_color
                    key(monitor, "ret")
                    guest.until("applications: opened Files existing=true", timeout=120)
                    screenshot(monitor, root / f"{name}-files.ppm")
                    dock_count = 12 if args.expanded_dock else 11 if args.arcade_dock else 10 if args.music_dock else 9
                    settings_x = (1280 - (dock_count * 76 + 24)) // 2 + 44 + 4 * 76
                    move(monitor, (settings_x - 640) * args.scale, 308 * args.scale)
                    mouse(monitor, button=True)
                    mouse(monitor, button=False)
                    guest.until("applications: opened Settings", timeout=120)
                    screenshot(monitor, root / f"{name}-settings.ppm")
                    key(monitor, "f10")
                    recovery = guest.until("minik> ", timeout=120)
                    contains(recovery, "init: startup exited (0); console recovery /bin/sh")
                    contains(recovery, "input-cleanup=0")
                else:
                    startup = guest.until("minik> ", timeout=120)
                    contains(startup, "init: command line selected; desktop startup skipped")
                    assert "minikwm: ready" not in guest.transcript.decode(errors="replace")
                    assert "display: acquired" not in startup
                # A PS/2 command, not serial command echo, proves real console keyboard.
                text(monitor, "echo")
                key(monitor, "spc")
                text(monitor, "bootkeyboard")
                key(monitor, "ret")
                keyboard = guest.until("minik> ", timeout=30)
                contains(keyboard, "\nbootkeyboard\n")
                screenshot(monitor, root / f"{name}-shell.ppm")
                contains(guest.command("cat /data/desktop-startup"), args.command)
                processes = guest.command("ps")
                assert "minikwm" not in processes, processes
                memory = guest.command("mem")
                free = free_pages(memory)
                total = int(re.search(r"pages: total=(\d+)", memory)[1])
                occupied = total - free
                if baseline is not None:
                    assert occupied == baseline, (baseline, occupied)
                baseline = occupied
                if boot == 1:
                    guest.command(f"write /data/boot-choice-{mode} persistent-{mode}")
                contains(guest.command(f"cat /data/boot-choice-{mode}"), f"persistent-{mode}")
                # This shipped probe's acquire succeeds only without a WM lease.
                lease = guest.command("/data/display-probe exit")
                contains(lease, "display: acquired")
                after = guest.command("mem")
                assert free_pages(after) == free, after
                guest.halt()
                results.append({"mode": mode, "boot": boot, "waiting_seconds": 6,
                                "keyboard_echo": True, "persistent_data": True,
                                "startup_unchanged": True, "no_wm_after_recovery": True,
                                "free_display_lease": True, "occupied_pages": occupied,
                                "actual_dock_settings_click": mode == "desktop"})
            finally:
                if monitor:
                    monitor.close()
                (root / f"{name}.log").write_bytes(guest.transcript)
                guest.close()
    assert hashlib.sha256(args.source.read_bytes()).hexdigest() == original
    report = {"cpus": args.cpus, "ram_mib": 128, "scale": args.scale,
              "source_sha256": original, "source_unchanged": True,
              "command": args.command, "boots": results}
    (root / "proof.json").write_text(json.dumps(report, indent=2) + "\n")
    print(f"PASS actual waiting boot choices: {root}", flush=True)


if __name__ == "__main__":
    main()
