#!/usr/bin/env python3
"""Own format fixtures through actual native HTTP, raster paint and private QEMU."""
import argparse
import json
from pathlib import Path
import re
import runpy
import socketserver
import subprocess
import struct
import tempfile
import threading
import zlib

from commands import response
from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send, pixel

helpers = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
key, text = helpers["key"], helpers["text"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--binary", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    parser.add_argument("--profile", action="store_true")
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"images-{args.cpus}-", dir=args.evidence)).resolve()
    page = (
        b"<div><picture><source media='(max-width:200px)' srcset='/wrong.png'>"
        b"<source media='(min-width:201px) and (max-height:800px)' "
        b"srcset='/red.png 1x, /wrong.png 2x'>"
        b"<img src='/wrong.png' width='32' height='16'></picture></div>"
        b"<div><img src='/red.jpg' width='32' height='16'></div>"
        b"<div><svg width='32' height='16' viewBox='0 0 32 16'>"
        b"<path fill='#0000ff' d='M0 0h32v16H0z'/></svg></div>"
        b"<img src='file:///data/minikwm' width='16' height='16'>"
    )
    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(
            ">I", zlib.crc32(kind + data))
    compressor = zlib.compressobj()
    compressed = bytearray()
    row = b"\0" + bytes([220, 30, 40, 255]) * 4096
    for _ in range(2048):
        compressed.extend(compressor.compress(row))
    compressed.extend(compressor.flush())
    huge = b"\x89PNG\r\n\x1a\n" + chunk(
        b"IHDR", struct.pack(">IIBBBBB", 4096, 2048, 8, 6, 0, 0, 0))
    huge += chunk(b"IDAT", compressed) + chunk(b"IEND", b"")

    class Handler(socketserver.BaseRequestHandler):
        def handle(self):
            self.request.settimeout(15)
            request = bytearray()
            while b"\r\n\r\n" not in request:
                data = self.request.recv(1024)
                if not data:
                    return
                request.extend(data)
                assert len(request) <= 4096
            target = bytes(request).split(b" ", 2)[1].decode()
            self.server.requests.append(target)
            if target == "/":
                payload = response(page, extra=b"Content-Type: text/html\r\n")
            elif target in ("/red.png", "/red.jpg"):
                suffix = target.rsplit(".", 1)[1]
                body = (ROOT / f"apps/image/fixtures/red.{suffix}").read_bytes()
                mime = b"image/png" if suffix == "png" else b"image/jpeg"
                payload = response(body, extra=b"Content-Type: " + mime + b"\r\n")
            elif target == "/reset":
                payload = response(b"<p>Cache reset</p>", extra=b"Content-Type: text/html\r\n")
            elif target == "/arcs":
                payload = response(
                    b"<div><svg width='32' height='32' viewBox='0 0 32 32'>"
                    b"<path fill='#0000ff' d='M16 4 A12 12 0 1 1 16 28 A12 12 0 1 1 16 4z'/></svg></div>"
                    b"<div><svg width='32' height='32' viewBox='0 0 32 32'>"
                    b"<path fill='#00ff00' d='M23.071068 23.071068 A10 5 45 0 1 8.928932 8.928932 "
                    b"A10 5 45 0 1 23.071068 23.071068z'/></svg></div>",
                    extra=b"Content-Type: text/html\r\n")
            elif target == "/errors":
                payload = response(
                    b"<img src='/huge.png' width='16' height='16'>"
                    b"<img src='/bad.png' width='16' height='16'>"
                    b"<img src='/mime.jpg' width='16' height='16'>"
                    b"<svg width='32' height='32' viewBox='0 0 32 32'>"
                    b"<path stroke='red' d='M0 0L32 32'/></svg>"
                    b"<svg width='32' height='32' viewBox='0 0 32 32'>"
                    b"<path d='M0 0C0 1000000 1000000 1000000 1000000 0'/></svg>",
                    extra=b"Content-Type: text/html\r\n")
            elif target == "/curves":
                payload = response(
                    b"<div><svg width='32' height='32' viewBox='0 0 32 32'>"
                    b"<path fill='#ff00ff' d='M0 0Q16 48 32 0z'/></svg></div>"
                    b"<div><svg width='32' height='32' viewBox='0 0 32 32'>"
                    b"<path fill='#ffff00' d='M0 0C0 32 32 32 32 0z'/></svg></div>",
                    extra=b"Content-Type: text/html\r\n")
            elif target == "/huge.png":
                payload = response(huge, extra=b"Content-Type: image/png\r\n")
            elif target == "/bad.png":
                body = bytearray((ROOT / "apps/image/fixtures/red.png").read_bytes())
                body[45] ^= 1
                payload = response(body, extra=b"Content-Type: image/png\r\n")
            elif target == "/mime.jpg":
                payload = response((ROOT / "apps/image/fixtures/red.jpg").read_bytes(),
                                   extra=b"Content-Type: image/png\r\n")
            else:
                payload = response(b"Missing", b"404 Not Found")
            try:
                self.request.sendall(payload)
            except (BrokenPipeError, ConnectionResetError):
                pass

    server = socketserver.ThreadingTCPServer(("127.0.0.1", 0), Handler)
    server.daemon_threads = True
    server.requests = []
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    blank, disk = root / "blank.img", root / "browser.img"
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        guest.close()
    binary = root / "minikwm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.binary, binary], check=True)
    upgrade(blank, disk, additions=[f"/data/minikwm={binary}"])
    guest = Minik(iso=args.iso, disk=disk, cpus=args.cpus, qmp=root / "qmp.sock",
                  capture=str(root.relative_to(ROOT / "build") / "network.pcap"))
    qmp = None
    try:
        guest.until("minik> ", timeout=90)
        baseline = free_pages(guest.command("mem"))
        qmp = Monitor(root / "qmp.sock")
        send(guest, "/data/minikwm browser --trace" +
             (" --desktop-profile" if args.profile else ""))
        guest.until("browser: ready", timeout=90)

        def load(path, name):
            key(qmp, "ctrl", "l")
            guest.until("edit=true status=ENTER", timeout=60)
            guest.until("minikwm: repaint complete", timeout=60)
            address = f"http://10.0.2.2:{server.server_address[1]}{path}"
            for char in address:
                text(qmp, char)
                guest.until("minikwm: repaint complete", timeout=60)
            key(qmp, "ret")
            status = guest.until("edit=false status=PAGE", timeout=90)
            guest.until("minikwm: repaint complete", timeout=60)
            return status, screenshot(qmp, root / f"{name}.ppm")

        status, image = load("/", "decoded")
        assert "200" in status, status
        blue = sum(pixel(image, x, y) == (0, 0, 255)
                   for y in range(172, 300) for x in range(112, 200))
        red = sum(all(abs(a-b) <= 2 for a, b in zip(pixel(image, x, y), (220, 30, 40)))
                  for y in range(172, 300) for x in range(112, 200))
        assert blue == 32 * 16, blue
        if args.profile:
            assert red == 2 * 32 * 16, red
            assert "/red.png" in server.requests and "/red.jpg" in server.requests
        assert "/wrong.png" not in server.requests, server.requests
        assert all(not target.startswith("file:") for target in server.requests)
        _, image = load("/reset", "reset")
        assert not any(pixel(image, x, y) == (0, 0, 255)
                       for y in range(172, 300) for x in range(112, 200))
        _, image = load("/errors", "bounded-errors")
        assert b"image memory or input budget exceeded" in guest.transcript
        assert b"invalid or unsupported image" in guest.transcript
        assert b"invalid or unsupported SVG" in guest.transcript
        assert b"SVG input, geometry, raster or work budget exceeded" in guest.transcript
        assert b"unsupported HTTP transfer/content encoding" not in guest.transcript
        assert not any(pixel(image, x, y) == (0, 0, 255)
                       for y in range(172, 300) for x in range(112, 200))
        _, image = load("/arcs", "elliptical-arcs")
        arc_blue = arc_green = 0
        for y in range(32):
            for x in range(32):
                dx, dy = x + .5 - 16, y + .5 - 16
                p = pixel(image, 112 + x, 172 + y)
                if dx * dx + dy * dy < 11.5 * 11.5:
                    assert p == (0, 0, 255), (x, y, p)
                    arc_blue += 1
                if dx * dx + dy * dy > 12 * 12:
                    assert p == (255, 255, 255), (x, y, p)
                u, v = (dx + dy) * 2 ** -.5, (dy - dx) * 2 ** -.5
                ellipse = u * u / 100 + v * v / 25
                p = pixel(image, 112 + x, 204 + y)
                if ellipse < .8:
                    assert p == (0, 255, 0), (x, y, p)
                    arc_green += 1
                if ellipse > 1.2:
                    assert p == (255, 255, 255), (x, y, p)
        _, image = load("/curves", "adaptive-beziers")
        quadratic_pixels = cubic_pixels = 0
        for x in range(32):
            t = (x + .5) / 32
            quadratic_boundary = 96 * t * (1 - t)
            low, high = 0., 1.
            for _ in range(32):
                t = (low + high) / 2
                if 32 * (3 * (1 - t) * t * t + t * t * t) < x + .5:
                    low = t
                else:
                    high = t
            t = (low + high) / 2
            cubic_boundary = 96 * t * (1 - t)
            for y in range(32):
                p = pixel(image, 112 + x, 172 + y)
                if y + .5 < quadratic_boundary - .5:
                    assert p == (255, 0, 255), (x, y, p)
                    quadratic_pixels += 1
                if y + .5 > quadratic_boundary + .5:
                    assert p == (255, 255, 255), (x, y, p)
                p = pixel(image, 112 + x, 204 + y)
                if y + .5 < cubic_boundary - .5:
                    assert p == (255, 255, 0), (x, y, p)
                    cubic_pixels += 1
                if y + .5 > cubic_boundary + .5:
                    assert p == (255, 255, 255), (x, y, p)
        load("/", "redecoded")
        key(qmp, "f10")
        guest.until("minik> ", timeout=90)
        final = free_pages(guest.command("mem"))
        assert final == baseline, (baseline, final)
        owned = [int(n) for n in re.findall(rb"owned=(\d+) name=minikwm ", guest.transcript)]
        assert owned and max(owned) <= (2048 if args.profile else 512), owned
        assert len(owned) >= 4 and owned[1] - owned[2] == 3, owned
        result = dict(cpus=args.cpus, profile=args.profile, red_pixels=red, blue_pixels=blue,
                      analytic_arc_blue_pixels=arc_blue, analytic_arc_green_pixels=arc_green,
                      analytic_quadratic_pixels=quadratic_pixels, analytic_cubic_pixels=cubic_pixels,
                      requests=server.requests, owned=owned, baseline=baseline, final=final)
        (root / "evidence.json").write_text(json.dumps(result, indent=2) + "\n")
        guest.halt()
        print(f"PASS native image pixels: {root}", flush=True)
    finally:
        if qmp:
            qmp.close()
        (root / "serial.log").write_bytes(guest.transcript)
        guest.close()
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)


if __name__ == "__main__":
    main()
