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

def wallpaper_pixel(x, y, width=1280, height=800):
    data = (ROOT / "apps/assets/earthrise.mwp").read_bytes()
    w,h = struct.unpack_from("<HH",data,4)
    value = struct.unpack_from("<H", data, 8 + ((y*h//height)*w+x*w//width)*2)[0]
    return ((value>>11)*255//31, ((value>>5)&63)*255//63,(value&31)*255//31)

def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True, help="directory containing minikwm and examples/display-probe")
    parser.add_argument("--evidence", type=Path, default=ROOT / "build/minikwm")
    parser.add_argument("--cpus", type=int, choices=(1, 2, 4), default=2)
    parser.add_argument("--resolution", choices=("1280x800", "2560x1600"),
                        help="require the actual guest framebuffer mode, not viewport scaling")
    parser.add_argument("--vga-ram", type=int, choices=(16, 32),
                        help="optional standard VGA MiB for a private resolution proof")
    args = parser.parse_args()
    args.iso, args.out = args.iso.resolve(), args.out.resolve()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="native-", dir=args.evidence)).resolve()
    source, disk = root / "blank.img", root / "desktop.img"
    provision(source)
    qemu_args = ("-vga", "none", "-device", f"VGA,vgamem_mb={args.vga_ram}") if args.vga_ram else ()
    guest = Minik(iso=args.iso, disk=source, network=False, cpus=args.cpus, qemu_args=qemu_args)
    try:
        boot = guest.until("minik> ")
        contains(boot, "display: Limine")
        if args.resolution:
            contains(boot, f"display: Limine {args.resolution} ")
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
    additions.append(f"/data/earthrise.mwp={ROOT / 'apps/assets/earthrise.mwp'}")
    photo = (ROOT / "apps/assets/earthrise.mwp").read_bytes()
    for name, data in [("oversized.mwp", photo+b"\0"),("truncated.mwp",photo[:-1])]:
        fixture=root/name
        fixture.write_bytes(data)
        additions.append(f"/data/{name}={fixture}")
    upgrade(source, disk, additions=additions)
    qmp = None
    guest = Minik(iso=args.iso, disk=disk, network=False, qmp=root / "qmp.sock",
                  cpus=args.cpus, qemu_args=qemu_args)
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
        qmp = Monitor(root / "qmp.sock")
        send(guest, "/data/display-probe pages")
        guest.until("display-probe: cross-page/readonly/zero/invalid checked; pixels ready")
        copied = screenshot(qmp, root / "00-page-copy.ppm")
        for x, rgb in [(0, (255, 0, 0)), (1, (0, 255, 0)), (2, (0, 0, 255)),
                       (4, (0x12, 0x34, 0x56)), (5, (0xab, 0xcd, 0xef)),
                       (8, (0, 0, 0)), (9, (0, 0, 0))]:
            assert pixel(copied, x, 0) == rgb, (x, pixel(copied, x, 0), rgb)
        guest.until("minik> ")
        assert free_pages(guest.command("mem")) == baseline
        results["page_staging"] = "readonly cross-page RGB/ignored alpha, zero-page read, atomic invalid-span rejection"
        # A separate live owner denies another process, then native kill retires it.
        send(guest, "/data/display-probe hold &")
        output = guest.until("display-probe: holding pid=") + guest.until("\n")
        pid = int(re.search(r"holding pid=(\d+)", output)[1])
        guest.pending.clear()
        contains(guest.command("/data/display-probe busy"), "display-probe: busy")
        guest.command(f"kill {pid}")
        contains(guest.command("/data/display-probe"), "bounds/copies/ownership/release OK")
        assert free_pages(guest.command("mem")) == baseline
        send(guest, "/data/minikwm")
        ready = guest.until("(ESC exits)", timeout=90)
        dimensions = re.search(r"ready (\d+)x(\d+) focus=2 pointer=(\d+),(\d+)", ready)
        assert dimensions, ready
        width, height, x, y = map(int, dimensions.groups())
        if args.resolution:
            assert f"{width}x{height}" == args.resolution, ready
        before = screenshot(qmp, root / "01-before.ppm")
        assert before[:2] == (width, height)
        assert pixel(before, 120, 67) == (0x29, 0x2a, 0x32), "inactive rounded system title"
        assert pixel(before, 30, 64) == wallpaper_pixel(30,64,width,height), "real photo visible at round corner"
        assert pixel(before, x, y) == (4, 18, 27), "software cursor at real initial coordinates"
        move(qmp, 130 - x, 76 - y)
        mouse(qmp, button=True)
        focused = guest.until("errors=0", timeout=30)
        contains(focused, "focus=0 window=30,64 pointer=130,76 buttons=1")
        focus = screenshot(qmp, root / "02-focus.ppm")
        assert pixel(focus, 120, 67) == (0x36, 0x37, 0x40)
        mouse(qmp, dx=70, dy=40)
        mouse(qmp, dx=30, dy=20)
        mouse(qmp, button=False)
        moved = guest.until("errors=0", timeout=30)
        contains(moved, "focus=0 window=130,124 pointer=230,136 buttons=0")
        after = screenshot(qmp, root / "03-drag.ppm")
        assert pixel(after, 220, 127) == (0x36, 0x37, 0x40)
        assert pixel(after, 35, 67) == wallpaper_pixel(35,67,width,height)
        assert pixel(after, 230, 136) == (4, 18, 27)
        # Compare the photographic lunar foreground itself, not merely black sky.
        photo_samples = [(i,700) for i in range(800,1200,19)]
        assert all(pixel(after,i,j)==wallpaper_pixel(i,j,width,height) for i,j in photo_samples)
        changed = sum(a != b for a, b in zip(before[2], after[2]))
        assert changed > 10000, changed
        # Colored controls and original geometric dock perform real window operations.
        move(qmp, -36, 8)
        mouse(qmp, button=True)
        mouse(qmp, button=False)
        guest.until("buttons=0 errors=0")
        zoomed = screenshot(qmp, root / "04-zoom.ppm")
        assert pixel(zoomed,110,51)==(0x36,0x37,0x40)
        move(qmp, 80-194,68-144)
        mouse(qmp,button=True)
        mouse(qmp,button=False)
        guest.until("buttons=0 errors=0")
        move(qmp,172-80,144-68)
        mouse(qmp,button=True)
        mouse(qmp,button=False)
        guest.until("buttons=0 errors=0")
        hidden = screenshot(qmp,root/"05-minimized.ppm")
        assert pixel(hidden,220,127)==wallpaper_pixel(220,127,width,height)
        move(qmp,width//2-78-172,height-70-144)
        mouse(qmp,button=True)
        mouse(qmp,button=False)
        contains(guest.until("buttons=0 errors=0"),"focus=0")
        restored=screenshot(qmp,root/"06-dock-restored.ppm")
        assert pixel(restored,220,127)==(0x36,0x37,0x40)
        key(qmp,"f11")
        guest.until("fullscreen=true frame complete")
        key(qmp,"right")
        fullscreen=screenshot(qmp,root/"07-fullscreen.ppm")
        assert pixel(fullscreen,110,3)==(0x36,0x37,0x40)
        assert pixel(fullscreen,800,700)==(0x20,0x21,0x27), "full screen must hide desktop and dock"
        key(qmp,"f11")
        contains(guest.until("fullscreen=false frame complete"),"window=130,124")
        assert pixel(screenshot(qmp,root/"08-fullscreen-restore.ppm"),220,127)==(0x36,0x37,0x40)
        key(qmp, "tab")
        contains(guest.until("errors=0"), "focus=1")
        key(qmp, "right")
        contains(guest.until("errors=0"), f"window={width - 368},128")
        key(qmp, "esc")
        contains(guest.until("minik> "), "minikwm: stopped")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("/data/minikwm --wallpaper"),"requires a native MWP1 file path")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("/data/minikwm --wallpaper /data/welcome.txt"),
                 "need exact MWP1 RGB565")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("/data/minikwm --wallpaper /data/oversized.mwp"),"input too large")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("/data/minikwm --wallpaper /data/truncated.mwp"),"need exact MWP1 RGB565")
        assert free_pages(guest.command("mem")) == baseline
        send(guest,"/data/minikwm --wallpaper /data/earthrise.mwp")
        guest.until("(ESC exits)",timeout=90)
        loaded=screenshot(qmp,root/"09-disk-wallpaper.ppm")
        assert all(pixel(loaded,i,j)==wallpaper_pixel(i,j,width,height) for i,j in photo_samples)
        # Actual red control closes the third window/desktop, including process-owned wallpaper.
        move(qmp,100-width//2,(height-320)-height//2)
        mouse(qmp,button=True)
        contains(guest.until("minik> ",timeout=90),"minikwm: stopped")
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
                       before_cursor=[x, y], after_cursor=[230, 136],
                       controls="real minimize/dock restore/zoom restore",
                       fullscreen="F11 full-display and exact prior Rect restore; dock/menu hidden",
                       disk_wallpaper="valid + invalid format/missing argument/truncation/oversize + exact recovery",
                       wallpaper_samples=len(photo_samples), wallpaper="NASA Apollo8 MWP1 RGB565",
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
