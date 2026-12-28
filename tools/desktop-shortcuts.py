#!/usr/bin/env python3
"""Native shortcut/modal routing proof on exclusively owned HiDPI QEMU disks."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import runpy
import select
import subprocess
import tempfile
import time

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, pixel, provision, screenshot, send, upgrade

terminal = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))
keys, text = terminal["keys"], terminal["text"]


def read_for(guest, seconds):
    deadline = time.monotonic() + seconds
    while time.monotonic() < deadline:
        ready, _, _ = select.select([guest.process.stdout], [], [], 0.1)
        if ready:
            data = os.read(guest.process.stdout.fileno(), 8192)
            assert data, "guest exited while waiting for input"
            guest.transcript.extend(data)
            guest.pending.extend(data)


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def boot(guest, socket):
    monitor = Monitor(socket)
    guest.until("minik> ", timeout=120)
    return monitor


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--host", type=Path, required=True)
    parser.add_argument("--client", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    args = parser.parse_args()
    assert args.host.stat().st_size <= 2 * 1024 * 1024, "current persistent file cap"
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"shortcuts-{args.cpus}-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "shortcuts.img"
    client = root / "calculator"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.client, client], check=True)
    assert client.stat().st_size <= 2 * 1024 * 1024, "current persistent file cap"
    qemu = ("-vga", "std", "-global", "VGA.vgamem_mb=32")
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus,
                  qmp=root / "format.sock", qemu_args=qemu)
    monitor = None
    try:
        monitor = boot(guest, root / "format.sock")
        guest.halt()
    finally:
        if monitor:
            monitor.socket.close()
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    upgrade(blank, disk, version=4, additions=[
        f"/data/minikwm={args.host.resolve()}",
        f"/data/calculator={client}",
        f"/data/mono-large.bin={ROOT / 'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT / 'apps/assets/inter-gray-32.bin'}",
        *[f"/data/{name}={ROOT / 'apps/assets' / name}" for name in
          ("browser-sans.ttf", "browser-sans-bold.ttf", "browser-serif.ttf", "browser-serif-bold.ttf")],
    ])
    guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus,
                  qmp=root / "qmp.sock", qemu_args=qemu)
    monitor = None
    checks = []
    try:
        monitor = boot(guest, root / "qmp.sock")
        baseline = free_pages(guest.command("mem"))
        guest.command("mkdir /data/shortcutdir")
        guest.command("write /data/shortcutdir/note keep-shortcut-data")
        send(guest, "/data/minikwm --trace --scale 2 --desktop-profile --gui calculator")
        guest.until("minikwm: ready 2560x1600", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)

        def wait(marker):
            output = guest.until(marker, timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            return output

        def chord(code, marker):
            keys(monitor, "meta_l", code)
            return wait(marker)

        def image(name):
            result = screenshot(monitor, root / f"{name}.ppm")
            assert result[:2] == (2560, 1600), "actual physical HiDPI"
            return result

        keys(monitor, "9")
        wait("calculator-client: display=9")
        chord("f1", "shortcut: code=59")
        help_image = image("01-real-help")
        assert pixel(help_image, 1500, 1260) == (24, 35, 45), "real help panel pixels"
        keys(monitor, "tab")
        wait("menu: open=Some(6)")
        app_help = image("02-real-app-bindings")
        assert app_help[2] != help_image[2], "Tab must change rendered help page"
        keys(monitor, "esc")
        wait("menu: open=None")
        keys(monitor, "ctrl", "alt_r", "1")
        wait("calculator-client: display=91")
        before = len(guest.transcript)
        keys(monitor, "meta_l", "r")
        read_for(guest, 1)
        assert b"shortcut: code=19" not in guest.transcript[before:], "no underlying app action with external focus"
        checks.append("help pages and AltGr pass through independent client context")

        keys(monitor, "f4")
        wait("search: open=true")
        before = len(guest.transcript)
        keys(monitor, "meta_l", "2")
        read_for(guest, 1)
        assert b"applications: opened Settings" not in guest.transcript[before:], "Search owns modal input"
        keys(monitor, "q")
        wait("query=q")
        keys(monitor, "esc")
        wait("search: open=false")
        checks.append("Search retains keyboard entry and consumes desktop command chords")

        chord("1", "applications: opened Files existing=true")
        chord("r", "shortcut: code=19")
        keys(monitor, "slash")
        wait("files: Location:")
        text(monitor, "/data/shortcutdir")
        keys(monitor, "ret")
        wait("files:")
        image("03-real-files-location")
        chord("delete", "files: Move selected item to Trash?")
        image("04-real-trash-confirmation")
        before = len(guest.transcript)
        keys(monitor, "meta_l", "ret")
        keys(monitor, "meta_l", "2")
        keys(monitor, "meta_l", "right")
        read_for(guest, 1)
        assert b"shortcut: code=" not in guest.transcript[before:], "confirmation owns shortcuts"
        assert b"workspace: current=" not in guest.transcript[before:], "confirmation owns Space changes"
        keys(monitor, "esc")
        wait("files:")
        chord("f1", "shortcut: code=59")
        before = len(guest.transcript)
        keys(monitor, "meta_l", "2")
        read_for(guest, 1)
        assert b"applications: opened Settings" not in guest.transcript[before:], "help owns modal input"
        keys(monitor, "esc")
        wait("menu: open=None")
        checks.append("Files Trash confirmation cannot be bypassed; Help is modal")

        chord("2", "applications: opened Settings existing=true")
        chord("z", "menu: zoom=")
        chord("z", "menu: zoom=")
        chord("f", "shortcut: code=33")
        chord("f1", "shortcut: code=59")
        image("05-help-restores-fullscreen")
        keys(monitor, "esc")
        wait("menu: open=None")
        chord("h", "menu: hidden=true")
        chord("2", "applications: opened Settings existing=true")
        chord("w", "shortcut: code=17")
        chord("w", "shortcut: code=17")
        chord("t", "shortcut: code=20")
        chord("t", "shortcut: code=20")
        chord("f3", "shortcut: code=61")
        image("06-real-control-center")
        keys(monitor, "esc")
        wait("menu: open=None")
        chord("right", "workspace: current=2")
        chord("left", "workspace: current=1")
        checks.append("window restore, fullscreen Help, widgets, appearance, controls and Spaces")

        chord("8", "applications: opened Terminal")
        text(monitor, "echo shortcut-terminal-ok\r")
        wait("shortcut-terminal-ok")
        image("07-real-terminal-writing")
        chord("3", "applications: opened Browser")
        chord("l", "shortcut: code=38")
        for char in "http://minik/":
            text(monitor, char)
            wait("browser: state HTTP=")
        address = image("08-real-browser-address")
        before = len(guest.transcript)
        keys(monitor, "meta_l", "r")
        read_for(guest, 1)
        assert b"shortcut: code=19" not in guest.transcript[before:], "reload cannot append to address entry"
        unchanged = image("09-browser-command-not-text")
        for y in range(286, 338):
            for x in range(400, 875):
                assert pixel(address, x, y) == pixel(unchanged, x, y), "address pixels preserved"
        chord("5", "applications: opened Minesweeper")
        chord("r", "shortcut: code=19")
        chord("6", "applications: opened Tetris")
        chord("7", "applications: opened Mail")
        chord("n", "shortcut: code=49")
        keys(monitor, "f4")
        wait("search: open=true")
        text(monitor, "notes")
        wait("query=notes")
        keys(monitor, "ret")
        wait("applications: opened Notes")
        chord("f1", "shortcut: code=59")
        keys(monitor, "tab")
        wait("menu: open=Some(6)")
        image("10-help-with-expanded-app-registry")
        keys(monitor, "esc")
        wait("menu: open=None")
        checks.append("21-app registry help, terminal writing, browser entry, game restart and Mail compose")

        keys(monitor, "f10")
        guest.until("minik> ", timeout=120)
        contains(guest.command("cat /data/shortcutdir/note"), "keep-shortcut-data")
        assert free_pages(guest.command("mem")) == baseline, "exact native page/process recovery"
        guest.halt()
        result = {
            "cpus": args.cpus, "physical": [2560, 1600], "scale": 2,
            "ram_mib": 128, "host_bytes": args.host.stat().st_size,
            "host_sha256": digest(args.host), "iso_sha256": digest(args.iso),
            "client_sha256": digest(client), "disk_sha256": digest(disk),
            "checks": checks, "exact_reclaim": True, "stopped": guest.process.poll() == 33,
            "png_sha256": {p.name: digest(p) for p in sorted(root.glob("*.png"))},
        }
        (root / "proof.json").write_text(json.dumps(result, indent=2) + "\n")
        print(json.dumps({"evidence": str(root), **result}, indent=2))
    finally:
        if monitor:
            monitor.socket.close()
        (root / "serial.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
