#!/usr/bin/env python3
"""Private PS/2 Store proof with production trust, no network or live disk."""
import argparse
import json
import re
from pathlib import Path
import runpy
import tempfile

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, move, mouse, screenshot, send, provision, upgrade

keys = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))["keys"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--case", choices=("absent", "signature", "readonly", "catalogue"), default="absent")
    parser.add_argument("--catalogue", type=Path)
    parser.add_argument("--signature", type=Path)
    parser.add_argument("--network", action="store_true", help="allow the configured public HTTPS backend, unchanged trust")
    parser.add_argument("--installed-disk", type=Path, help="existing PRIVATE disk with a genuine previously installed calc receipt; no seeding")
    parser.add_argument("--index", type=int, default=9)
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="store-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "desktop.img"
    assert args.binary.stat().st_size <= 1024 * 1024, "signed ELF limit"
    vga = ["-vga", "std", "-global", "VGA.vgamem_mb=32",
           "-global", "VGA.xres=2560", "-global", "VGA.yres=1600"] if args.scale == 2 else []
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus, qemu_args=vga)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        guest.close()
    empty = root / "empty"
    empty.write_bytes(b"")
    additions = [f"/data/minikwm={args.binary}",
                 f"/data/apps/.lock={empty}",
                 f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
                 f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}"]
    if args.case == "signature":
        bad = root / "bad-catalog"
        # Deliberately invalid signature; never changes the trusted publisher key.
        bad.write_bytes(b"MINIK-PKG-CATALOG-1\n" + bytes([70]) + bytes(70) + b"{}\n")
        additions.append(f"/data/apps/.catalog={bad}")
    if args.case == "catalogue":
        assert args.catalogue and args.signature, "existing public signed files are required"
        signature = args.signature.read_bytes()
        assert 8 <= len(signature) <= 72
        cached = root / "catalogue"
        cached.write_bytes(b"MINIK-PKG-CATALOG-1\n" + bytes([len(signature)]) +
                           signature + args.catalogue.read_bytes())
        additions.append(f"/data/apps/.catalog={cached}")
    if args.installed_disk:
        upgrade(args.installed_disk, disk, version=4, additions=[f"/data/storewm={args.binary}"])
    else:
        upgrade(blank, disk, version=4, additions=additions)
    # upgrade() intentionally provisions executable additions. Package metadata
    # must not be executable: tighten the private fixture before any read-only boot.
    setup = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus, qemu_args=vga)
    try:
        setup.until("minik> ", timeout=90)
        setup.command("control chmod 600 /data/apps/.lock")
        if args.case in ("signature", "catalogue"):
            setup.command("control chmod 600 /data/apps/.catalog")
        setup.halt()
    finally:
        setup.close()
    guest = Minik(iso=args.iso, disk=disk, network=args.network, capture="store-public.pcap", cpus=args.cpus,
                  qmp=root / "qmp.sock", qemu_args=vga,
                  disk_options=",readonly=on" if args.case == "readonly" else "")
    qmp = None
    position = [640, 400]
    expected = ("store-ui: entries=16 installed=false" if args.case == "catalogue"
                else "catalog signature rejected" if args.case == "signature" else "not found")
    if args.installed_disk:
        expected = "store-ui: entries=16 installed=false"

    def click(x, y):
        move(qmp, (x - position[0]) * args.scale, (y - position[1]) * args.scale)
        position[:] = [x, y]
        mouse(qmp, button=True)
        mouse(qmp, button=False)

    def image(name):
        shot = screenshot(qmp, root / f"{name}.ppm")
        assert shot[:2] == (1280 * args.scale, 800 * args.scale)

    def open_store(existing=False):
        print(f"Opening Store existing={existing}", flush=True)
        keys(qmp, "home")
        for index in range(1, args.index + 1):
            keys(qmp, "right")
            guest.until(f"applications: menu=true selected={index}", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
        keys(qmp, "ret")
        guest.until(f"applications: opened App Store existing={str(existing).lower()}", timeout=120)
        guest.until(expected, timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)

    try:
        guest.until("minik> ", timeout=90)
        if args.network:
            contains(guest.command("pkg update", timeout=120), "updated signed catalog")
            expected = "store-ui: entries=16 installed=false"
        if args.installed_disk:
            contains(guest.command("pkg list"), "calc 0.1.0 installed")
            contains(guest.command("pkg verify calc"), "calc")
        baseline = free_pages(guest.command("mem"))
        if args.case == "readonly":
            contains(guest.command("pkg install hello"), "read-only")
        qmp = Monitor(root / "qmp.sock")
        launch = "/data/minikwm --loop apps --trace --desktop-profile"
        if args.installed_disk:
            launch = "/data/storewm --loop apps --trace --desktop-profile"
        if args.scale == 2:
            launch += " --scale 2"
        send(guest, launch)
        guest.until("(ESC exits)", timeout=120)
        open_store()
        image(f"discover-{args.case}")
        click(130, 190)
        for char in ("calc" if args.case == "catalogue" or args.network or args.installed_disk else "hello"):
            keys(qmp, char)
        keys(qmp, "ret")
        guest.until("minikwm: repaint complete", timeout=120)
        image("search-no-fabricated-matches")
        if args.case == "catalogue" or args.network:
            keys(qmp, "ret")
            guest.until("store-backend: exit=0" if args.network else "store-backend: exit=1", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            image("install-real-success" if args.network else "install-real-offline-error")
        click(130, 290)
        guest.until(f"store-ui: entries={1 if args.network or args.installed_disk else 0} installed=true", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        image("verified-installed-empty")
        if args.network or args.installed_disk:
            keys(qmp, "ret")
            guest.until("Remove this package?", timeout=120)
            keys(qmp, "esc")
            guest.until("Cancelled.", timeout=120)
            image("remove-confirmation-cancelled")
        click(130, 240)
        guest.until(expected, timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        click(120, 116)
        guest.until("store-ui: closed; backend descriptors released", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        keys(qmp, "f1")
        guest.until("applications: menu=true", timeout=120)
        open_store(existing=True)
        image("reopened-errors-persist")
        keys(qmp, "f10")
        guest.until("minik> ", timeout=120)
        final = free_pages(guest.command("mem"))
        assert final == baseline, f"system free pages changed after complete WM exit: {baseline} -> {final}"
        if args.network:
            contains(guest.command("pkg list"), "calc 0.1.0 installed")
            contains(guest.command("pkg verify calc"), "calc")
        if args.installed_disk:
            # Receipt already survived reboot, and payload verification ran before
            # opening the UI. Now confirm removal through real PS/2, still offline.
            send(guest, launch)
            guest.until("(ESC exits)", timeout=120)
            open_store()
            keys(qmp, "l")
            guest.until("store-ui: entries=1 installed=true", timeout=120)
            keys(qmp, "ret")
            guest.until("Remove this package?", timeout=120)
            image("reboot-remove-confirmation")
            keys(qmp, "ret")
            guest.until("store-backend: exit=1" if args.case == "readonly" else "store-backend: exit=0", timeout=120)
            guest.until("read-only" if args.case == "readonly" else "pkg: removed calc", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            image("reboot-readonly-rejection" if args.case == "readonly" else "reboot-real-removal")
            keys(qmp, "f10")
            guest.until("minik> ", timeout=120)
            installed = "calc 0.1.0 installed" in guest.command("pkg list")
            assert installed == (args.case == "readonly"), "removal must reflect actual backend state"
        guest.halt()
        text = guest.transcript.decode(errors="replace")
        assert "MINIK PANIC" not in text and "user panic:" not in text
        arena = re.search(r"process-owned arena=(\d+) bytes (\d+) pages", text)
        assert arena, "actual Store arena allocation must be reported separately from system free RAM"
        result = {"case": args.case, "cpus": args.cpus,
                  "physical": [1280 * args.scale, 800 * args.scale],
                  "scale": args.scale, "binary_bytes": args.binary.stat().st_size,
                  "system_free_pages_before": baseline, "system_free_pages_after": final,
                  "store_owned_arena_bytes": int(arena[1]), "store_owned_arena_pages": int(arena[2]),
                  "trust": "unchanged production key",                   "network": args.network,
                  "fresh_install_this_run": args.network}
        if args.installed_disk:
            result["authentic_prior_receipt_survived_reboot"] = True
            result["ui_removed"] = args.case != "readonly"
            result["readonly_ui_remove_rejected"] = args.case == "readonly"
        if args.network:
            (root / "first-boot.log").write_bytes(guest.transcript)
            qmp.close()
            qmp = None
            guest.close()
            guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus,
                          qemu_args=vga, qmp=root / "reboot-qmp.sock")
            guest.until("minik> ", timeout=90)
            contains(guest.command("pkg list"), "calc 0.1.0 installed")
            contains(guest.command("pkg verify calc"), "calc")
            qmp = Monitor(root / "reboot-qmp.sock")
            position[:] = [640, 400]
            send(guest, launch)
            guest.until("(ESC exits)", timeout=120)
            open_store()
            keys(qmp, "l")
            guest.until("store-ui: entries=1 installed=true", timeout=120)
            keys(qmp, "ret")
            guest.until("Remove this package?", timeout=120)
            image("reboot-remove-confirmation")
            keys(qmp, "ret")
            guest.until("store-backend: exit=0", timeout=120)
            guest.until("pkg: removed calc", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            image("reboot-real-removal")
            keys(qmp, "r")
            guest.until("store-ui: entries=0 installed=true", timeout=120)
            keys(qmp, "f10")
            guest.until("minik> ", timeout=120)
            assert "calc 0.1.0 installed" not in guest.command("pkg list")
            guest.halt()
            result["receipt_survived_reboot_and_removed"] = True
        (root / "proof.json").write_text(json.dumps(result, indent=2) + "\n")
        print(f"PASS native Store {root}\n{json.dumps(result)}")
    finally:
        (root / "serial.log").write_bytes(guest.transcript)
        if qmp is not None:
            qmp.close()
        guest.close()


if __name__ == "__main__":
    main()
