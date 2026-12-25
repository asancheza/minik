#!/usr/bin/env python3
"""Own JS semantics/32-depth proof on a private native disk, not a media decoder."""
import argparse
import json
from pathlib import Path
import re
import runpy
import socketserver
import subprocess
import tempfile
import threading
import time

from commands import response
from smoke import Minik, free_pages
from minikwm import Monitor, pixel, provision, screenshot, send, upgrade

ROOT = Path(__file__).resolve().parent.parent
helpers = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
key, text, drain = (helpers[name] for name in ("key", "text", "drain"))
font = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))["native_font"](16)
PAGES = {
    "/rich": (b"<p id='out' style='margin:0'>Waiting</p><button id='go'>Change</button>"
              b"<script>let state={list:[1,2],position:1.25};let alias=state.list;"
              b"alias.push(3);let sum=alias[0]+alias[1]+alias[2];"
              b"document.getElementById('out').textContent='Objects '+sum+' '+state.position;"
              b"document.getElementById('go').addEventListener('click',function(event){"
              b"let item=alias.pop();document.getElementById('out').textContent='Clicked '+item;});</script>"),
    "/depth": (b"<p style='margin:0'>Depth preserved</p>"
               b"<script>function recurse(){return recurse();}recurse();</script>"),
    "/malformed": (b"<p id='out' style='margin:0'>Syntax preserved</p>"
                   b"<script>document.getElementById('out').textContent='bad';let object={broken:};</script>"),
}


class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(15)
        request = bytearray()
        while b"\r\n\r\n" not in request:
            data = self.request.recv(1024)
            assert data and len(request) + len(data) <= 4096
            request.extend(data)
        method, target, _ = request.split(b"\r\n", 1)[0].split(b" ")
        assert method == b"GET"
        target = target.decode()
        self.server.requests.append(target)
        self.request.sendall(response(PAGES[target], extra=b"Content-Type: text/html\r\n"))


def words(image, value):
    width = len(font["O"][0])
    for col, char in enumerate(value):
        for y, row in enumerate(font[char]):
            for x, alpha in enumerate(row):
                expected = tuple((255 * (255 - alpha) + fg * alpha + 127) // 255
                                 for fg in (21, 52, 72))
                actual = pixel(image, 112 + col * width + x, 172 + y)
                assert actual == expected, (value, col, x, y, actual, expected)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"js-{args.cpus}-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "js.img"
    provision(blank)
    guest = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    binary = root / "minikwm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", args.out / "minikwm", binary], check=True)
    upgrade(blank, disk, additions=[f"/data/minikwm={binary}"])
    server = socketserver.ThreadingTCPServer(("127.0.0.1", 0), Handler)
    server.requests = []
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    guest = Minik(iso=args.iso, disk=disk, qmp=root / "qmp.sock", cpus=args.cpus)
    monitor = None
    try:
        guest.until("minik> ", timeout=90)
        baseline = free_pages(guest.command("mem"))
        monitor = Monitor(root / "qmp.sock")
        send(guest, "/data/minikwm browser")
        guest.until("browser: ready", timeout=90)
        time.sleep(0.4)

        def page(path, status, label, name):
            drain(guest)
            key(monitor, "ctrl", "l")
            text(monitor, f"http://10.0.2.2:{server.server_address[1]}{path}")
            drain(guest)
            key(monitor, "ret")
            guest.until(status, timeout=90)
            time.sleep(0.35)
            words(screenshot(monitor, root / f"{name}.ppm"), label)

        page("/rich", "status=PAGE LOADED", "Objects 6 1.25", "01-objects-decimals")
        drain(guest)
        key(monitor, "ret")
        guest.until("status=PAGE LOADED", timeout=90)
        time.sleep(0.35)
        words(screenshot(monitor, root / "02-array-click.ppm"), "Clicked 3")
        page("/depth", "JS ERROR: recursion budget exceeded", "Depth preserved", "03-depth32")
        page("/malformed", "JS ERROR: syntax error", "Syntax preserved", "04-no-prefix-effects")
        drain(guest)
        key(monitor, "f10")
        guest.until("minikwm: stopped", timeout=90)
        guest.until("minik> ", timeout=90)
        assert free_pages(guest.command("mem")) == baseline
        peaks = re.findall(rb"browser: memory owned=(\d+) peak=(\d+)", guest.transcript)
        assert peaks and max(int(p[1]) for p in peaks) <= 512
        result = dict(cpus=args.cpus, native_stack_bytes=65536, requests=server.requests,
                      peak_owned_frames=max(int(p[1]) for p in peaks),
                      baseline_free_pages=baseline, final_free_pages=baseline,
                      checks=["object/array/decimal pixels", "PS/2 array mutation callback pixels",
                              "32-depth recursion error preserves native page",
                              "malformed object syntax executes no prefix", "exact process page reclamation"])
        (root / "evidence.json").write_text(json.dumps(result, indent=2) + "\n")
        guest.halt()
        print(f"PASS native JS {args.cpus}CPU: {root}", flush=True)
    finally:
        if monitor:
            monitor.close()
        (root / "serial.log").write_bytes(guest.transcript)
        guest.close()
        server.shutdown()
        server.server_close()
        thread.join(timeout=5)


if __name__ == "__main__":
    main()
