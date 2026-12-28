#!/usr/bin/env python3
"""Real independent GUI processes on exclusively owned, stopped Minik QEMU pairs."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import tempfile
import time

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, key, mouse, move, pixel, provision, screenshot, send, upgrade

read_for = runpy.run_path(str(ROOT / "tools/boot-choice.py"))["read_for"]


def boot(guest, socket):
    monitor = Monitor(socket)
    read_for(guest, 6)
    key(monitor, "down")
    key(monitor, "ret")
    guest.until("minik> ", timeout=120)
    return monitor


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--host", type=Path, required=True)
    parser.add_argument("--client", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--app", choices=("probe", "preview"), default="probe")
    parser.add_argument("--pdf", type=Path)
    parser.add_argument("--surface", action="store_true", help="Genuine synthetic RGB565 protocol calibration, not a PDF")
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="gui-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "gui.img"
    qemu_args = ("-vga", "std", "-global", "VGA.vgamem_mb=32")
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus,
                  qmp=root / "format.sock", qemu_args=qemu_args)
    monitor = None
    try:
        monitor = boot(guest, root / "format.sock")
        guest.halt()
    finally:
        if monitor:
            monitor.socket.close()
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    for path in (args.host, args.client):
        assert path.stat().st_size <= 1048576
    additions = [
        f"/data/minikwm={args.host.resolve()}",
        f"/data/{'gui-probe' if args.app == 'probe' else 'preview'}={args.client.resolve()}",
        f"/data/mono-large.bin={ROOT / 'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT / 'apps/assets/inter-gray-32.bin'}",
    ]
    if args.app == "preview":
        assert args.pdf, "Preview requires a real PDF fixture"
        additions.append(f"/data/preview-proof.pdf={args.pdf.resolve()}")
    upgrade(blank, disk, version=4, additions=additions)
    guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus,
                  qmp=root / "qmp.sock", qemu_args=qemu_args)
    monitor = None
    result = {"cpus": args.cpus, "scale": args.scale, "ram_mib": 128,
              "iso_sha256": digest(args.iso), "host_sha256": digest(args.host),
              "client_sha256": digest(args.client)}
    try:
        monitor = boot(guest, root / "qmp.sock")
        baseline = free_pages(guest.command("mem"))
        profile = " --desktop-profile" if args.scale == 2 else ""
        surface = " --probe-mode surface" if args.surface else ""
        send(guest, f"/data/minikwm --trace --scale {args.scale}{profile} --gui {args.app}{surface}")
        guest.until("(ESC exits)", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        image = screenshot(monitor, root / "01-independent-process.ppm")
        assert image[:2] == (1280 * args.scale, 800 * args.scale), image[:2]
        if args.app == "preview":
            assert pixel(image, 696 * args.scale, 450 * args.scale) == (255, 255, 255), "A genuine PDF surface must be visible"
            assert pixel(image, 480 * args.scale, 270 * args.scale) == (255, 0, 0), "Fixture PDF vector must be genuine pixels"
            key(monitor, "n")
            guest.until("gui: frame pid=", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            second = screenshot(monitor, root / "02-real-pdf-next-page.ppm")
            assert second[2] != image[2], "Next page must change genuine native pixels"
            second_rendered = pixel(second, 696 * args.scale, 450 * args.scale) == (255, 255, 255)
            key(monitor, "f10")
            guest.until("minik> ", timeout=120)
            assert free_pages(guest.command("mem")) == baseline
            guest.halt()
            result.update(stopped=guest.process.poll() == 33, exact_reclaim=True,
                          first_pdf_surface=True, second_pdf_surface=second_rendered,
                          pdf_sha256=digest(args.pdf), disk_sha256=digest(disk),
                          png_sha256={p.name: digest(p) for p in sorted(root.glob("*.png"))})
            (root / "results.json").write_text(json.dumps(result, indent=2))
            print(json.dumps({"evidence": str(root), **result}, indent=2))
            return
        assert pixel(image, 460 * args.scale, 225 * args.scale) == (59, 83, 109)
        if args.surface:
            assert pixel(image, 500 * args.scale, 400 * args.scale) == (123, 0, 123), "Atomic RGB565 surface must be genuine pixels"
        x, y = 640, 400

        def point(a, b):
            nonlocal x, y
            move(monitor, (a - x) * args.scale, (b - y) * args.scale)
            x, y = a, b

        def click(a, b):
            point(a, b)
            mouse(monitor, button=True)
            mouse(monitor, button=False)

        key(monitor, "2")
        guest.until("gui-probe: model=2", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        typed = screenshot(monitor, root / "02-real-key-model.ppm")
        assert any(pixel(typed, a * args.scale, b * args.scale) != pixel(image, a * args.scale, b * args.scale)
                   for b in range(176, 191) for a in range(453, 750)), "Key must change real model glyph pixels"
        click(480, 246)
        guest.until("gui-probe: model=3", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        screenshot(monitor, root / "03-real-mouse-model.ppm")
        key(monitor, "f6")
        guest.until("focused=false", timeout=120)
        key(monitor, "9")
        read_for(guest, 0.5)
        assert "gui-probe: model=39" not in guest.transcript.decode()
        key(monitor, "f6")
        guest.until("focused=true", timeout=120)
        key(monitor, "4")
        guest.until("gui-probe: model=34", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        screenshot(monitor, root / "04-focus-retained-model.ppm")
        point(795, 610)
        mouse(monitor, button=True)
        move(monitor, 28 * args.scale, 20 * args.scale)
        x, y = x + 28, y + 20
        mouse(monitor, button=False)
        guest.until("view=388x500", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        screenshot(monitor, root / "05-real-resize.ppm")
        read_for(guest, 4)
        click(460, 116)
        guest.until("reaped pid=", timeout=120)
        guest.until("status=0 closing=true", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        screenshot(monitor, root / "06-closed-desktop-survives.ppm")
        key(monitor, "f7")
        key(monitor, "3")
        guest.until("generation=2", timeout=120)
        guest.until("gui-probe: model=0", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)
        screenshot(monitor, root / "07-reopened-new-process.ppm")
        key(monitor, "f10")
        guest.until("minik> ", timeout=120)
        assert free_pages(guest.command("mem")) == baseline
        text = guest.transcript.decode(errors="replace")
        assert "MINIK PANIC" not in text and "user panic:" not in text, text
        latencies = [int(n) for n in re.findall(r"latency-ms=(\d+)", text)]
        result.update(baseline_free_pages=baseline, exact_reclaim=True,
                      input_reply_max_ms=max(latencies), frames=len(latencies), surface=args.surface)
        for mode, marker in [
            ("oversized", "Length"), ("malformed", "rejected frame"),
            ("stale", "Ownership"), ("version", "Version"),
            ("truncated", "reaped pid="), ("fault", "fault 14"),
        ]:
            send(guest, f"/data/minikwm --trace --scale {args.scale}{profile} --gui probe --probe-mode {mode}")
            guest.until("(ESC exits)", timeout=120)
            guest.until(marker, timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
            screenshot(monitor, root / f"rejected-{mode}.ppm")
            key(monitor, "f10")
            guest.until("minik> ", timeout=120)
            assert free_pages(guest.command("mem")) == baseline, mode
        result["rejected"] = ["oversized", "malformed", "stale", "version", "truncated", "fault"]
        guest.halt()
        result["stopped"] = guest.process.poll() == 33
        result["disk_sha256"] = digest(disk)
        result["png_sha256"] = {p.name: digest(p) for p in sorted(root.glob("*.png"))}
        (root / "results.json").write_text(json.dumps(result, indent=2))
        print(json.dumps({"evidence": str(root), **result}, indent=2))
    finally:
        if monitor:
            monitor.socket.close()
        (root / "serial.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
