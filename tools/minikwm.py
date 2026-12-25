#!/usr/bin/env python3
"""Native Limine/PS2 display proof on exclusively provisioned private QEMU disks."""
import argparse
import json
from pathlib import Path
import re
import runpy
import struct
import subprocess
import tempfile
import time
import zlib

from smoke import Minik, ROOT, contains, free_pages

Monitor = runpy.run_path(str(ROOT / "tools/io-disk-progress.py"))["Monitor"]
provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]


def send(guest, command):
    guest.process.stdin.write(command.encode() + b"\r")
    guest.process.stdin.flush()


def key(qmp, code):
    qmp.command("send-key", {"keys": [{"type": "qcode", "data": code}], "hold-time": 30})
    time.sleep(0.15)


def mouse(qmp, dx=0, dy=0, button=None):
    events = [{"type": "rel", "data": {"axis": "x", "value": dx}},
              {"type": "rel", "data": {"axis": "y", "value": dy}}]
    if button is not None:
        events.append({"type": "btn", "data": {"down": button, "button": "left"}})
    qmp.command("input-send-event", {"events": events})
    time.sleep(0.18)


def move(qmp, dx, dy):
    while dx or dy:
        x, y = max(-80, min(80, dx)), max(-80, min(80, dy))
        mouse(qmp, x, y)
        dx -= x
        dy -= y


def screenshot(qmp, path):
    qmp.command("screendump", {"filename": str(path)})
    data = path.read_bytes()
    header = re.match(rb"P6\s+(\d+)\s+(\d+)\s+255\s", data)
    assert header, "not a native QEMU PPM"
    width, height = map(int, header.groups())
    pixels = data[header.end():]
    assert len(pixels) == width * height * 3
    # Lossless conversion of real QEMU pixels, no drawing or external dependencies.
    def chunk(tag, payload):
        return struct.pack(">I", len(payload)) + tag + payload + struct.pack(">I", zlib.crc32(tag + payload))
    scanlines = b"".join(b"\0" + pixels[y * width * 3:(y + 1) * width * 3] for y in range(height))
    png = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
    png += chunk(b"IDAT", zlib.compress(scanlines)) + chunk(b"IEND", b"")
    path.with_suffix(".png").write_bytes(png)
    return width, height, pixels


def pixel(image, x, y):
    width, _, pixels = image
    index = (y * width + x) * 3
    return tuple(pixels[index:index + 3])


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True, help="directory containing minikwm and examples/display-probe")
    parser.add_argument("--evidence", type=Path, default=ROOT / "build/minikwm")
    parser.add_argument("--cpus", type=int, choices=(1, 2, 4), default=2)
    args = parser.parse_args()
    args.iso, args.out = args.iso.resolve(), args.out.resolve()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="native-", dir=args.evidence)).resolve()
    source, disk = root / "blank.img", root / "desktop.img"
    provision(source)
    guest = Minik(iso=args.iso, disk=source, network=False, cpus=args.cpus)
    try:
        boot = guest.until("minik> ")
        contains(boot, "display: Limine")
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    additions = []
    for binary, original in [("minikwm", args.out / "minikwm"),
                             ("display-probe", args.out / "examples/display-probe")]:
        target = root / (binary + ".elf")
        subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", original, target], check=True)
        additions.append(f"/data/{binary}={target}")
    note = root / "welcome.txt"
    note.write_text("MinikWM is a native user-space window manager.\n")
    additions.append(f"/data/welcome.txt={note}")
    upgrade(source, disk, additions=additions)
    qmp = None
    guest = Minik(iso=args.iso, disk=disk, network=False, qmp=root / "qmp.sock", cpus=args.cpus)
    results = {}
    try:
        boot = guest.until("minik> ")
        contains(boot, "display: Limine")
        assert "minikwm: ready" not in boot, "desktop must be opt-in"
        baseline = free_pages(guest.command("mem"))
        results["baseline_free_pages"] = baseline
        for mode, marker in [
            ("", "bounds/copies/ownership/release OK"),
            ("fault", "fault 6"),
            ("exit", "released pid="),
            ("dropid", "identity retired"),
            ("jail", "jail retired"),
            ("", "bounds/copies/ownership/release OK"),
        ]:
            output = guest.command(f"/data/display-probe {mode}")
            contains(output, marker)
            assert free_pages(guest.command("mem")) == baseline, output
        contains(guest.command("control run 1001 1001 0 /data/display-probe denied"), "display-probe: denied")
        contains(guest.command("control jail /data 1001 1001 0 /display-probe denied"), "display-probe: denied")
        # A separate live owner denies another process, then native kill retires it.
        send(guest, "/data/display-probe hold &")
        output = guest.until("display-probe: holding pid=") + guest.until("\n")
        pid = int(re.search(r"holding pid=(\d+)", output)[1])
        guest.pending.clear()
        contains(guest.command("/data/display-probe busy"), "display-probe: busy")
        guest.command(f"kill {pid}")
        contains(guest.command("/data/display-probe"), "bounds/copies/ownership/release OK")
        assert free_pages(guest.command("mem")) == baseline
        qmp = Monitor(root / "qmp.sock")
        send(guest, "/data/minikwm")
        ready = guest.until("(ESC exits)", timeout=90)
        dimensions = re.search(r"ready (\d+)x(\d+) focus=2 pointer=(\d+),(\d+)", ready)
        assert dimensions, ready
        width, height, x, y = map(int, dimensions.groups())
        before = screenshot(qmp, root / "01-before.ppm")
        assert before[:2] == (width, height)
        assert pixel(before, 35, 67) == (0x43, 0x5d, 0x70), "inactive system title bar"
        assert pixel(before, x, y) == (4, 18, 27), "software cursor at real initial coordinates"
        move(qmp, 50 - x, 76 - y)
        mouse(qmp, button=True)
        focused = guest.until("errors=0", timeout=30)
        contains(focused, "focus=0 window=30,64 pointer=50,76 buttons=1")
        focus = screenshot(qmp, root / "02-focus.ppm")
        assert pixel(focus, 35, 67) == (0x16, 0x7b, 0x80)
        mouse(qmp, dx=70, dy=40)
        mouse(qmp, dx=30, dy=20)
        mouse(qmp, button=False)
        moved = guest.until("errors=0", timeout=30)
        contains(moved, "focus=0 window=130,124 pointer=150,136 buttons=0")
        after = screenshot(qmp, root / "03-drag.ppm")
        assert pixel(after, 135, 127) == (0x16, 0x7b, 0x80)
        assert pixel(after, 35, 67) == (0x10, 0x2d, 0x3c)
        assert pixel(after, 150, 136) == (4, 18, 27)
        changed = sum(a != b for a, b in zip(before[2], after[2]))
        assert changed > 10000, changed
        key(qmp, "tab")
        contains(guest.until("errors=0"), "focus=1")
        key(qmp, "right")
        contains(guest.until("errors=0"), f"window={width - 368},128")
        key(qmp, "esc")
        contains(guest.until("minik> "), "minikwm: stopped")
        assert free_pages(guest.command("mem")) == baseline
        # Reacquisition and keyboard after complete release/reinit.
        send(guest, "/data/minikwm")
        guest.until("(ESC exits)", timeout=90)
        key(qmp, "esc")
        contains(guest.until("minik> "), "minikwm: stopped")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("cat /etc/motd"), "our own Rust kernel")
        contains(guest.command("probe irq"), "disk-line=")
        output = guest.command("probe fpu", timeout=180)
        contains(output, "all registers/control, timer/syscall/sleep, processes/fault/kill/reuse OK")
        assert free_pages(guest.command("mem")) == baseline
        results.update(cpus=args.cpus, width=width, height=height, focused_window=0,
                       before_window=[30, 64], after_window=[130, 124],
                       before_cursor=[x, y], after_cursor=[150, 136],
                       changed_rgb_bytes=changed, final_free_pages=baseline,
                       protocol="245 acquire / 246 span / 247 input / 248 release",
                       input="QMP input-send-event + send-key -> real i8042 PS/2 backend")
        guest.halt()
        (root / "evidence.json").write_text(json.dumps(results, indent=2) + "\n")
        print(f"PASS native MinikWM: {json.dumps(results)}\nEvidence: {root}")
    except Exception:
        print(guest.transcript.decode(errors="replace")[-18000:])
        raise
    finally:
        if qmp:
            qmp.close()
        (root / "serial.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
