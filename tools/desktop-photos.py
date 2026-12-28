#!/usr/bin/env python3
"""Private native PS/2 Photos library, exact pixels and ownership proof."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import struct
import subprocess
import tempfile
import zlib

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, move, mouse, pixel, screenshot, send, provision, upgrade

keys = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))["keys"]


def bitmap(width=192, height=128):
    stride = (width * 3 + 3) & ~3
    length = 54 + stride * height
    data = bytearray(length)
    struct.pack_into("<2sIHHI", data, 0, b"BM", length, 0, 0, 54)
    struct.pack_into("<IiiHHIIiiII", data, 14, 40, width, height, 1, 24, 0,
                     stride * height, 0, 0, 0, 0)
    for y in range(height):
        for x in range(width):
            # Original synthetic scene, never a reference or personal image.
            rgb = (52, 174, 116) if x < width // 4 else (
                (218, 93, 69) if y < height // 2 else (61, 112, 201))
            at = 54 + (height - 1 - y) * stride + x * 3
            data[at:at + 3] = bytes(reversed(rgb))
    return data


def png():
    bmp = bitmap()
    lines = b"".join(b"\0" + b"".join(bytes(reversed(bmp[54 + (127-y)*576+x*3:57 + (127-y)*576+x*3]))
                                      for x in range(192)) for y in range(128))
    def chunk(tag, data):
        return struct.pack(">I", len(data)) + tag + data + struct.pack(">I", zlib.crc32(tag + data))
    return b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", 192, 128, 8, 2, 0, 0, 0)) + chunk(
        b"IDAT", zlib.compress(lines)) + chunk(b"IEND", b"")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--scale", type=int, choices=(1, 2), default=1)
    parser.add_argument("--empty", action="store_true")
    parser.add_argument("--index", type=int, default=9)
    parser.add_argument("--apps", type=int, default=10)
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix="photos-", dir=args.evidence)).resolve()
    blank, disk, binary = root / "blank.img", root / "desktop.img", root / "minikwm"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.binary, binary], check=True)
    assert binary.stat().st_size < 1024 * 1024
    fixtures = {"a-scene.bmp": bitmap(), "b-unsupported.webp": b"RIFF\0WEBP",
                "c-corrupt.bmp": b"BM\0\0", "d-oversize.bmp": bytes(512 * 1024 + 1),
                "e-portrait.bmp": bitmap(128, 192), "f-scene.bmp": bitmap()}
    fixtures["g-scene.png"] = png()
    fixtures["h-red.jpg"] = (ROOT / "apps/image/fixtures/red.jpg").read_bytes()
    corrupt_png = bytearray(png())
    corrupt_png[-5] ^= 1
    fixtures["i-corrupt.png"] = corrupt_png
    additions = [f"/data/minikwm={binary}",
                 f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
                 f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}"]
    for name, data in fixtures.items():
        path = root / name
        path.write_bytes(data)
        if not args.empty:
            additions.append(f"/data/photos/{name}={path}")
    hashes = {name: hashlib.sha256(data).hexdigest() for name, data in fixtures.items()}
    qemu_args = ["-vga", "std", "-global", "VGA.vgamem_mb=32",
                 "-global", "VGA.xres=2560", "-global", "VGA.yres=1600"] if args.scale == 2 else []
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus, qemu_args=qemu_args)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        guest.close()
    upgrade(blank, disk, version=4, additions=additions)
    guest = Minik(iso=args.iso, disk=disk, network=False, cpus=args.cpus,
                  qmp=root / "qmp.sock", qemu_args=qemu_args)
    qmp = None
    position = [640, 400]
    checks = []
    def disk_hash():
        digest = hashlib.sha256()
        with disk.open("rb") as stream:
            for chunk in iter(lambda: stream.read(1024 * 1024), b""):
                digest.update(chunk)
        return digest.hexdigest()

    def click(x, y):
        move(qmp, (x - position[0]) * args.scale, (y - position[1]) * args.scale)
        position[:] = [x, y]
        mouse(qmp, button=True)
        mouse(qmp, button=False)

    def image(name, wait=True):
        if wait:
            guest.until("minikwm: repaint complete", timeout=120)
        result = screenshot(qmp, root / f"{name}.ppm")
        assert result[:2] == (1280 * args.scale, 800 * args.scale)
        return result

    def expect(selected, viewing, width=0, height=0, zoom=1):
        guest.until(f"selected={selected} image={str(viewing).lower()} width={width} height={height} zoom={zoom}", timeout=120)

    def exact(shot, x, y, color):
        assert pixel(shot, x * args.scale, y * args.scale) == color, (
            x, y, pixel(shot, x * args.scale, y * args.scale), color)
        checks.append({"point": [x * args.scale, y * args.scale], "rgb": color})

    try:
        guest.until("minik> ", timeout=90)
        if args.empty:
            guest.command("mkdir /data/photos")
        baseline = free_pages(guest.command("mem"))
        disk_before = disk_hash()
        qmp = Monitor(root / "qmp.sock")
        qmp.socket.settimeout(120)
        send(guest, "/data/minikwm --loop apps --trace --desktop-profile" +
             (" --scale 2" if args.scale == 2 else ""))
        guest.until("(ESC exits)", timeout=120)
        image("application-grid", wait=False)
        keys(qmp, "home")
        for index in range(1, args.index + 1):
            keys(qmp, "right")
            guest.until(f"applications: menu=true selected={index}", timeout=120)
            guest.until("minikwm: repaint complete", timeout=120)
        keys(qmp, "ret")
        guest.until("applications: opened Photos existing=false", timeout=120)
        expect(0, False)
        library = image("local-library")
        if args.empty:
            contains(guest.transcript.decode(errors="replace"), "count=0")
        else:
            exact(library, 400, 230, (218, 93, 69))
            exact(library, 400, 320, (61, 112, 201))
            click(400, 250)
            expect(0, True, 192, 128)
            viewer = image("actual-bmp-fit")
            exact(viewer, 600, 300, (218, 93, 69))
            exact(viewer, 600, 520, (61, 112, 201))
            exact(viewer, 360, 300, (52, 174, 116))
            keys(qmp, "equal")
            expect(0, True, 192, 128, 2)
            image("bounded-zoom")
            keys(qmp, "f")
            expect(0, True, 192, 128)
            image("fit-restored")
            keys(qmp, "b")
            expect(0, False)
            image("back-to-library")
            for index, error in [(1, "Unsupported:"), (2, "Corrupt or truncated"), (3, "Too large:")]:
                keys(qmp, "right")
                expect(index, False)
                guest.until("minikwm: repaint complete", timeout=120)
                keys(qmp, "ret")
                guest.until(f"photos: {error}", timeout=120)
                expect(index, False)
                image(f"honest-error-{index}")
            keys(qmp, "right")
            expect(4, False)
            guest.until("minikwm: repaint complete", timeout=120)
            keys(qmp, "ret")
            expect(4, True, 128, 192)
            image("portrait-aspect-fit")
            keys(qmp, "b")
            expect(4, False)
            image("back-from-portrait")
            keys(qmp, "n")
            guest.until("photos-ui: path=/data/photos offset=6 count=3 selected=0", timeout=120)
            png_library = image("png-jpeg-library-page")
            exact(png_library, 400, 230, (218, 93, 69))
            keys(qmp, "ret")
            expect(0, True, 192, 128)
            png_viewer = image("actual-png-fit")
            exact(png_viewer, 600, 300, (218, 93, 69))
            exact(png_viewer, 600, 520, (61, 112, 201))
            keys(qmp, "right")
            expect(1, True, 16, 16)
            jpeg_viewer = image("actual-jpeg-fit")
            jpg = pixel(jpeg_viewer, 600 * args.scale, 300 * args.scale)
            assert 218 <= jpg[0] <= 222 and 28 <= jpg[1] <= 32 and 38 <= jpg[2] <= 42, jpg
            checks.append({"jpeg_rgb": jpg, "original_synthetic_rgb": [220, 30, 40]})
            keys(qmp, "right")
            guest.until("photos: Corrupt or unsupported JPEG/PNG image", timeout=120)
            expect(2, False)
            image("png-corruption-error")
            keys(qmp, "p")
            guest.until("photos-ui: path=/data/photos offset=0", timeout=120)
            image("previous-library-page")
            # Navigate to real /data through the sidebar, then back to the library.
            click(140, 245)
            guest.until("photos-ui: path=/data offset=0", timeout=120)
            image("real-directory-navigation")
            click(140, 205)
            guest.until("photos-ui: path=/data/photos offset=0", timeout=120)
            image("library-return")
        for cycle in range(2):
            click(116, 111)
            guest.until("photos-ui: closed; images/cache released", timeout=120)
            image(f"closed-{cycle}")
            step = min(76, (1280 - 24) // (args.apps + 1))
            click((1280 - step * (args.apps + 1)) // 2 +
                  (args.index + 1) * step + (step - 12) // 2, 708)
            guest.until("applications: opened Photos existing=false", timeout=120)
            expect(0, False)
            image(f"reopened-clean-{cycle}")
        keys(qmp, "f10")
        contains(guest.until("minik> ", timeout=120), "display: released")
        final = free_pages(guest.command("mem"))
        assert final == baseline, (baseline, final)
        guest.halt()
    finally:
        (root / "serial.log").write_bytes(guest.transcript)
        if qmp:
            qmp.close()
        guest.close()
    assert hashes == {name: hashlib.sha256((root / name).read_bytes()).hexdigest() for name in fixtures}
    disk_after = disk_hash()
    assert disk_after == disk_before, "Photos must not mutate even private filesystem metadata"
    proof = {"cpus": args.cpus, "physical": [1280 * args.scale, 800 * args.scale],
             "baseline_free": baseline, "final_free": final, "binary_bytes": binary.stat().st_size,
             "exact_photo_pixels": checks, "fixtures_sha256": hashes, "empty": args.empty,
             "disk_sha256_before": disk_before, "disk_sha256_after": disk_after,
             "formats": "PNG / JPEG shared bounded decoder; uncompressed 24/32-bit BMP"}
    (root / "proof.json").write_text(json.dumps(proof, indent=2) + "\n")
    print(f"PASS native Photos: {root}\n{json.dumps(proof)}")


if __name__ == "__main__":
    main()
