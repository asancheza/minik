#!/usr/bin/env python3
"""Exercise production Applications entries on a new private composed disk."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import shutil
import tempfile

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, key, mouse, move, provision, screenshot, send, upgrade

APPS = [
    "Files", "Settings", "Browser", "Video", "Minesweeper", "Tetris", "Mail",
    "Terminal", "Music", "Arcade", "Notes", "Calendar", "Activity Monitor",
    "Photos", "App Store", "Calculator", "Office", "Messages", "Text Editor",
    "Disk Utility", "App Monitor",
]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def payloads(dist, clip, dictionary, output):
    files = [(f"/data/{name}", dist / name) for name in
             ("minikwm", "calculator", "office", "messages", "text-editor",
              "disk-utility", "app-monitor")]
    files += [(f"/data/{name}", ROOT / "apps/assets" / name) for name in
              ("mono-large.bin", "inter-gray-32.bin", "browser-sans.ttf",
               "browser-sans-bold.ttf", "browser-serif.ttf", "browser-serif-bold.ttf")]
    notices = output / "THIRD-PARTY-NOTICES"
    licenses = ("apps/assets/NOTICE.md", "apps/assets/INTER-LICENSE",
                "apps/assets/DEJAVU-LICENSE", "apps/music/NOTICE")
    notices.write_bytes(b"".join(
        f"\n===== {name} (complete original) =====\n".encode() + (ROOT / name).read_bytes()
        for name in licenses))
    files += [("/data/THIRD-PARTY-NOTICES", notices),
              ("/data/PL-MPEG-NOTICE", ROOT / "apps/media/NOTICE"),
              ("/data/earth.mpg", clip),
              ("/data/brotli-dictionary.bin", dictionary)]
    files += [(f"/data/music/{name}", ROOT / "apps/music" / name) for name in
              ("final-bell.mp2", "night.mp2", "inspiration.mp2")]
    return files


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("iso", "dist", "clip", "dictionary", "evidence"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--disk", type=Path,
                        help="Copy an already frozen composed disk instead of preparing a new one")
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--indices", type=int, nargs="+", default=list(range(len(APPS))))
    args = parser.parse_args()
    assert all(0 <= index < len(APPS) for index in args.indices)
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"finished-{args.cpus}-",
                                dir=args.evidence)).resolve()
    disk = root / "composed.img"
    qemu = ("-vga", "std", "-global", "VGA.vgamem_mb=32",
            "-audiodev", "none,id=audio", "-device", "AC97,audiodev=audio")
    files = payloads(args.dist.resolve(), args.clip.resolve(), args.dictionary.resolve(), root)
    manifest = [dict(destination=name, source=str(path), bytes=path.stat().st_size,
                     sha256=digest(path)) for name, path in files]
    assert all(item["bytes"] <= 2 * 1024 * 1024 for item in manifest)
    if args.disk:
        shutil.copyfile(args.disk, disk)
    else:
        blank = root / "blank.img"
        provision(blank)
        formatter = Minik(iso=args.iso.resolve(), disk=blank, network=False,
                          cpus=args.cpus, qemu_args=qemu)
        try:
            formatter.until("minik> ", timeout=120)
            formatter.halt()
        finally:
            (root / "format.log").write_bytes(formatter.transcript)
            formatter.close()
        upgrade(blank, disk, version=4,
                additions=[f"{name}={path}" for name, path in files])
    storage = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))
    nodes = storage["validate_image"](disk.read_bytes())
    available = sum(node is None for node in nodes)
    autoboot = any(node and node[3] == b"/data/desktop-startup" for node in nodes)
    assert available >= (8 if autoboot else 9), f"insufficient persistent data nodes: {available}"
    prepared = dict(iso_sha256=digest(args.iso), disk_sha256=digest(disk),
                    source_disk_sha256=digest(args.disk) if args.disk else None,
                    payloads=manifest, initial_free_nodes=available, persistent_autoboot=autoboot,
                    cpus=args.cpus, ram_mib=128, private=True)
    (root / "prepared.json").write_text(json.dumps(prepared, indent=2) + "\n")
    guest = Minik(iso=args.iso.resolve(), disk=disk, network=True, cpus=args.cpus,
                  qmp=root / "qmp.sock", qemu_args=qemu, capture=str(root / "network.pcap"))
    monitor = None
    results = []
    try:
        monitor = Monitor(root / "qmp.sock")
        if autoboot:
            guest.until("applications: ready F1/menu; 21 actual native frontends; state retained",
                        timeout=180)
            screenshot(monitor, root / "persistent-autoboot.ppm")
            key(monitor, "f10")
        guest.until("minik> ", timeout=120)
        baseline = free_pages(guest.command("mem"))
        send(guest, "/data/minikwm --desktop-profile apps --trace")
        guest.until("applications: ready F1/menu; 21 actual native frontends; state retained",
                    timeout=180)
        position = [640, 400]

        def click(x, y):
            move(monitor, x - position[0], y - position[1])
            position[:] = [x, y]
            mouse(monitor, button=True)
            mouse(monitor, button=False)

        # Dismiss the initial grid, then open each entry using actual PS2 clicks.
        key(monitor, "esc")
        guest.until("minikwm: repaint complete", timeout=180)
        for index in args.indices:
            key(monitor, "f1")
            guest.until("applications: menu=true", timeout=180)
            guest.until("minikwm: repaint complete", timeout=180)
            click(334 + index % 5 * 122 + 48, 105 + index // 5 * 118 + 40)
            opened = guest.until(f"applications: opened {APPS[index]}", timeout=180)
            painted = guest.until("minikwm: repaint complete", timeout=180)
            # The real frame must contain content, not only a launch log.
            if index >= 15:
                if "gui: frame pid=" not in opened + painted:
                    guest.until("gui: frame pid=", timeout=180)
                    guest.until("minikwm: repaint complete", timeout=180)
            image = screenshot(monitor, root / f"{index:02d}-{APPS[index].replace(' ', '-')}.ppm")
            assert image[:2] == (1280, 800)
            assert len(set(image[2][::97])) > 8, "empty or unpainted framebuffer"
            if index == 0:
                close = (590, 128)
            elif index == 1:
                close = (40, 82)
            elif index == 7:
                close = (154, 142)
            elif index == 10:
                close = (110, 82)
            elif index == 15:
                close = (450, 114)
            elif index >= 16:
                close = (170, 78)
            else:
                close = (110, 114)
            click(*close)
            if index >= 15:
                guest.until("gui: reclaim baseline-free=", timeout=180)
            else:
                marker = {
                    8: "music-ui: closed; decoder/audio released",
                    10: "notes-ui: closed; saved",
                    11: "calendar-ui: closed; saved events reload on reopen",
                    12: "activity-ui: closed; sampling released",
                    13: "photos-ui: closed; images/cache released",
                    14: "store-ui: closed; backend descriptors released; bounded state retained",
                }.get(index, f"applications: closed {APPS[index]} (state retained)")
                guest.until(marker, timeout=180)
            guest.until("minikwm: repaint complete", timeout=180)
            results.append(dict(index=index, app=APPS[index], launched_by="PS2 Applications click",
                                closed_by="PS2 red window control", launch_output=opened))
        key(monitor, "f10")
        guest.until("minik> ", timeout=180)
        assert free_pages(guest.command("mem", timeout=120)) == baseline
        guest.halt()
        guards = [[int(v) for v in row] for row in re.findall(
            rb"smp: CPU (\d+) dispatch stack used=(\d+) budget=(\d+) margin=(\d+)",
            guest.transcript)]
        assert sorted(row[0] for row in guards) == list(range(args.cpus))
        assert all(budget == 65536 and used + margin == budget and margin >= 8192
                   for _, used, budget, margin in guards)
        report = dict(**prepared, apps=results, baseline_and_final_free_pages=baseline,
                      guards=guards, halted=True, final_disk_sha256=digest(disk))
        (root / "results.json").write_text(json.dumps(report, indent=2) + "\n")
        print(root)
    finally:
        (root / "serial.log").write_bytes(guest.transcript)
        if monitor:
            monitor.close()
        guest.close()


if __name__ == "__main__":
    main()
