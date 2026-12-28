#!/usr/bin/env python3
"""Genuine modern Preview pixels and lifecycle, on newly owned QEMU files only."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import shutil
import tempfile
import time

from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, key, mouse, move, pixel, provision, screenshot, send, upgrade

read_for = runpy.run_path(str(ROOT / "tools/boot-choice.py"))["read_for"]


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def boot(guest, socket, menu):
    monitor = Monitor(socket)
    if menu:
        guest.until("Command line", timeout=120)
        key(monitor, "down")
        key(monitor, "ret")
    guest.until("minik> ", timeout=120)
    return monitor


def idle(guest):
    # Widgets keep logging once a second; require the MGUI credit stream itself
    # to be quiet after the last actual reply, not merely after the last key.
    deadline = time.monotonic() + 120
    before = guest.transcript.count(b"\ngui:")
    quiet = time.monotonic()
    while time.monotonic() < deadline:
        read_for(guest, 0.1)
        current = guest.transcript.count(b"\ngui:")
        if current != before:
            before = current
            quiet = time.monotonic()
        if time.monotonic() - quiet >= 4:
            return
    raise AssertionError("Preview never reached four quiet seconds")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("iso", "host", "client", "evidence"):
        parser.add_argument("--" + name, type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--scale", type=int, choices=(1, 2), required=True)
    parser.add_argument("--cli-menu", action="store_true")
    parser.add_argument("--errors", action="store_true",
                        help="Also type three negative PDF paths and recover in the same live client")
    args = parser.parse_args()
    assert args.client.stat().st_size <= 1048576
    assert args.host.stat().st_size <= 2 * 1048576  # Existing modern loader cap.
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="pdf-modern-", dir=args.evidence)).resolve()
    iso = root / "proof.iso"
    original_iso = digest(args.iso)
    shutil.copyfile(args.iso, iso)
    assert digest(iso) == original_iso
    blank, disk = root / "blank.img", root / "proof.img"
    qemu = ("-vga", "std", "-global", "VGA.vgamem_mb=32")
    provision(blank)
    guest = Minik(iso=iso, disk=blank, network=False, cpus=args.cpus,
                  qmp=root / "format.sock", qemu_args=qemu)
    monitor = None
    try:
        monitor = boot(guest, root / "format.sock", args.cli_menu)
        guest.halt()
    finally:
        if monitor:
            monitor.socket.close()
        guest.close()
        (root / "format.log").write_bytes(guest.transcript)
    fixtures = ROOT / "packages/preview/fixtures"
    additions = [
        f"/data/minikwm={args.host.resolve()}",
        f"/data/preview={args.client.resolve()}",
        f"/data/preview-proof.pdf={fixtures / 'multipage.pdf'}",
        f"/data/pdfs/document.PDF={fixtures / 'multipage.pdf'}",
        f"/data/mono-large.bin={ROOT / 'apps/assets/mono-large.bin'}",
        f"/data/inter-gray-32.bin={ROOT / 'apps/assets/inter-gray-32.bin'}",
    ]
    for name in ("unsupported.pdf", "decode-budget.pdf", "encrypted.pdf"):
        additions.append(f"/data/{name}={fixtures / name}")
    upgrade(blank, disk, version=4, additions=additions)
    guest = Minik(iso=iso, disk=disk, network=False, cpus=args.cpus,
                  qmp=root / "qmp.sock", qemu_args=qemu)
    monitor = None
    result = dict(cpus=args.cpus, scale=args.scale, ram_mib=128,
                  host_profile_pages=2048, client_profile_pages=512,
                  iso_sha256=original_iso, host_sha256=digest(args.host),
                  client_sha256=digest(args.client),
                  harness_sha256=digest(Path(__file__)),
                  pdf_sha256=digest(fixtures / "multipage.pdf"))
    position = [640, 400]
    try:
        monitor = boot(guest, root / "qmp.sock", args.cli_menu)
        baseline = free_pages(guest.command("mem"))
        send(guest, f"/data/minikwm --desktop-profile --trace --scale {args.scale} --gui preview")
        guest.until("(ESC exits)", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        guest.until("minikwm: repaint complete", timeout=120)

        def capture(name):
            idle(guest)
            return screenshot(monitor, root / name)

        def point(x, y):
            move(monitor, (x - position[0]) * args.scale, (y - position[1]) * args.scale)
            position[:] = [x, y]

        def click(x, y):
            point(x, y)
            mouse(monitor, button=True)
            mouse(monitor, button=False)

        def sample(image, x, y):
            return pixel(image, x * args.scale, y * args.scale)

        def pdf_key(code, filename):
            idle(guest)
            key(monitor, code)
            guest.until("gui: frame pid=", timeout=120)
            return capture(filename)

        first = capture("01-page-one.ppm")
        assert first[:2] == (1280 * args.scale, 800 * args.scale)
        assert sample(first, 480, 270) == (255, 0, 0), "PDF vector"
        assert sample(first, 480, 312) == (0, 0, 0), "PDF stroke"
        assert sum(max(sample(first, x, y)) < 50
                   for x in range(465, 481) for y in range(336, 356)) > 20, "PDF glyph"
        second = pdf_key("n", "02-page-two.ppm")
        quadrants = [sample(second, x, y) for x, y in
                     ((481, 420), (513, 420), (481, 444), (513, 444))]
        assert quadrants == [(246, 20, 16), (16, 222, 16),
                             (16, 20, 246), (238, 222, 16)], quadrants
        assert sample(second, 609, 266) == (0, 190, 0)
        assert sample(second, 601, 328) == (0, 0, 255)
        for code, name, color in (
                ("equal", "03-zoom.ppm", (0, 190, 0)),
                ("down", "04-scroll.ppm", (255, 255, 255)),
                ("f", "05-fit.ppm", (0, 190, 0))):
            image = pdf_key(code, name)
            assert sample(image, 625, 286) == color
        idle(guest)
        click(460, 116)
        guest.until("status=0 closing=true", timeout=120)
        guest.until("gui: reclaim baseline-free=", timeout=120)
        capture("06-local-close.ppm")
        key(monitor, "f7")
        key(monitor, "7")  # Appended, preserving the six existing choices.
        guest.until("generation=2", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        assert sample(capture("07-f7-reopen.ppm"), 480, 270) == (255, 0, 0)
        idle(guest)
        click(460, 116)
        guest.until("status=0 closing=true", timeout=120)
        guest.until("gui: reclaim baseline-free=", timeout=120)
        idle(guest)
        key(monitor, "f1")
        guest.until("applications: menu=true", timeout=120)
        idle(guest)
        click(504, 617)  # Appended Applications index 21; prior IDs unchanged.
        guest.until("applications: opened Preview independent-client=true", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        assert sample(capture("08-applications-open.ppm"), 480, 270) == (255, 0, 0)
        current_path = "/data/preview-proof.pdf"

        def open_path(path):
            nonlocal current_path
            idle(guest)
            click(470, 155)
            for _ in current_path:
                key(monitor, "backspace")
            for char in path:
                key(monitor, {"/": "slash", ".": "dot", "-": "minus"}.get(char, char))
            key(monitor, "ret")
            current_path = path

        rejections = (
                ("encrypted.pdf", "encrypted PDF stream"),
                ("unsupported.pdf", "render_operator_unsupported"),
                ("decode-budget.pdf", "OutputLimit { limit: 262144 }"))
        for name, reason in rejections if args.errors else ():
            open_path("/data/" + name)
            guest.until(reason, timeout=120)
            error_frame = capture("error-" + name + ".ppm")
            assert sample(error_frame, 480, 270) != (255, 0, 0), "Old page must not mask error"
            assert sum(r > 120 and g < 80 and b < 80
                       for r, g, b in (sample(error_frame, x, y)
                                      for x in range(449, 850) for y in range(196, 205))) > 20
        if args.errors:
            open_path("/data/preview-proof.pdf")
            guest.until("gui: frame pid=", timeout=120)
            assert sample(capture("recovered-original.ppm"), 480, 270) == (255, 0, 0)
        idle(guest)
        click(460, 116)
        guest.until("status=0 closing=true", timeout=120)
        guest.until("gui: reclaim baseline-free=", timeout=120)
        key(monitor, "f10")
        guest.until("minik> ", timeout=120)
        assert free_pages(guest.command("mem")) == baseline

        send(guest, f"/data/minikwm --desktop-profile --trace --scale {args.scale} files")
        guest.until("(ESC exits)", timeout=120)
        idle(guest)  # Initial Files paint completes before the ready marker.
        key(monitor, "slash")
        for char in "/data/pdfs":
            key(monitor, "slash" if char == "/" else char)
        key(monitor, "ret")
        idle(guest)
        key(monitor, "ret")
        guest.until("command=/data/preview /data/pdfs/document.PDF", timeout=120)
        guest.until("gui: frame pid=", timeout=120)
        assert sample(capture("09-files-pdf-dispatch.ppm"), 480, 270) == (255, 0, 0)
        key(monitor, "f10")
        guest.until("minik> ", timeout=120)
        assert free_pages(guest.command("mem")) == baseline
        serial = guest.transcript.decode(errors="replace")
        reclaims = re.findall(
            r"gui: reclaim baseline-free=(\d+) actual-free=(\d+) "
            r"baseline-processes=(\d+) actual-processes=(\d+) "
            r"baseline-fds=(\d+) actual-fds=(\d+)", serial)
        assert len(reclaims) >= 3
        assert all(a == b and c == d and e == f for a, b, c, d, e, f in reclaims), reclaims
        assert "MINIK PANIC" not in serial and "user panic:" not in serial
        guest.halt()
        assert guest.process.poll() == 33
        result.update(stopped=True, exact_global_reclaim=True, live_reclaims=reclaims,
                      jpeg_quadrants=quadrants, zoom_scroll_fit=True,
                      idle_close=True, f7_and_applications=True, files_dispatch=True,
                      visible_rejections=[name for name, _ in rejections] if args.errors else [],
                      disk_sha256=digest(disk),
                      captures={p.name: digest(p) for p in sorted(root.glob("*.png"))})
        assert digest(args.iso) == original_iso
        (root / "results.json").write_text(json.dumps(result, indent=2) + "\n")
        print(root / "results.json")
    finally:
        if monitor:
            monitor.socket.close()
        guest.close()
        (root / "serial.log").write_bytes(guest.transcript)


if __name__ == "__main__":
    main()
