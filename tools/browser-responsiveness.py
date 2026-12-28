#!/usr/bin/env python3
"""Private-QEMU proof of owned loading, PS/2 responsiveness and exact reclamation."""
import argparse
import hashlib
import json
from pathlib import Path
import re
import runpy
import socketserver
import ssl
import subprocess
import tempfile
import threading
import time

from commands import response
from smoke import Minik, ROOT, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send, pixel, move, mouse

helpers = runpy.run_path(str(ROOT / "tools/graphical-browser.py"))
key, text, glyphs, matches = (helpers[name] for name in ("key", "text", "glyphs", "matches"))


class Fixture(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self, tls=False):
        self.requests = []
        self.slow = threading.Event()
        self.errors = []
        self.context = None
        if tls:
            from tls import FIXTURES
            self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            self.context.minimum_version = ssl.TLSVersion.TLSv1_2
            self.context.maximum_version = ssl.TLSVersion.TLSv1_2
            self.context.set_alpn_protocols(["http/1.1"])
            self.context.load_cert_chain(FIXTURES / "valid.pem", FIXTURES / "valid.key")
        super().__init__(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.serve_forever, daemon=True)
        self.thread.start()

    def handle_error(self, request, address):
        import sys
        self.errors.append(repr(sys.exc_info()[1]))


class Handler(socketserver.BaseRequestHandler):
    def setup(self):
        if self.server.context:
            self.request = self.server.context.wrap_socket(self.request, server_side=True)

    def finish(self):
        if self.server.context:
            self.request.close()

    def handle(self):
        self.request.settimeout(10)
        data = bytearray()
        while b"\r\n\r\n" not in data:
            part = self.request.recv(1024)
            if not part:
                return
            data.extend(part)
            assert len(data) < 4096
        path = bytes(data).split(b" ")[1].decode()
        self.server.requests.append(path)
        try:
            if path in ("/slow", "/deadline"):
                self.server.slow.set()
                self.request.sendall(b"HTTP/1.1 200 OK\r\nX-Slow: ")
                # Actual TCP progress prevents the 3s operation timeout; the
                # whole-job deadline and cooperative cancellation must still win.
                for _ in range(500):
                    self.request.sendall(b"x")
                    time.sleep(0.1)
                self.request.sendall(b"\r\nContent-Length: 0\r\n\r\n")
            elif path == "/bad":
                self.request.sendall(b"NOT HTTP\r\n\r\n")
            elif path == "/eof":
                self.request.sendall(b"HTTP/1.1 200 OK\r\nContent-Length: 10\r\n\r\nxy")
            elif path == "/home":
                self.request.sendall(response(
                    b"<div style='width:80px;height:40px;background:#1264ab'></div>"
                    b"<a href='/next'>Real next</a>"
                    b"<div style='height:1200px'></div>"
                    b"<script>document.body.style.color='#010203'</script>",
                    extra=b"Content-Type: text/html\r\n"))
            elif path == "/next":
                self.request.sendall(response(
                    b"<div style='width:80px;height:40px;background:#ab6412'></div>Actual link",
                    extra=b"Content-Type: text/html\r\n"))
            elif path == "/resource":
                self.request.sendall(response(
                    b"<link rel='stylesheet' href='/slow'><p>Slow CSS resource</p>",
                    extra=b"Content-Type: text/html\r\n"))
            else:
                raise AssertionError(path)
        except (BrokenPipeError, ConnectionResetError, ssl.SSLEOFError):
            pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", required=True, type=Path)
    parser.add_argument("--binary", required=True, type=Path)
    parser.add_argument("--probe", required=True, type=Path)
    parser.add_argument("--evidence", required=True, type=Path)
    parser.add_argument("--cpus", required=True, type=int, choices=(2, 4))
    parser.add_argument("--live-document", action="store_true",
                        help="GET only exact authorized public URL; no subresources")
    parser.add_argument("--live-browser", action="store_true",
                        help="GET exact authorized URL and its public subresources")
    parser.add_argument("--document-only", action="store_true",
                        help="run only the exact live document diagnostic, not graphical fixtures")
    parser.add_argument("--tls", action="store_true",
                        help="use isolated disposable-CA HTTPS fixtures, never a production trust build")
    parser.add_argument("--default-profile", action="store_true",
                        help="prove the unchanged 512-page profile with a non-web-fonts ELF")
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"responsive-{args.cpus}-", dir=args.evidence)).resolve()
    blank, disk = root / "blank.img", root / "desktop.img"
    provision(blank)
    guest = Minik(iso=args.iso.resolve(), disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=120)
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    additions = []
    for name, source in (("minikwm", args.binary), ("browser-request", args.probe)):
        stripped = root / f"{name}.elf"
        subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", source, stripped], check=True)
        additions.append(f"/data/{name}={stripped}")
    for name in ("mono-large.bin", "inter-gray-32.bin", "browser-sans.ttf",
                 "browser-sans-bold.ttf", "browser-serif.ttf", "browser-serif-bold.ttf"):
        additions.append(f"/data/{name}={ROOT / 'apps/assets' / name}")
    upgrade(blank, disk, additions=additions, version=4)
    server = Fixture(args.tls)
    guest = Minik(iso=args.iso.resolve(), disk=disk, cpus=args.cpus, qmp=root / "qmp.sock",
                  capture=str(root.relative_to(ROOT / "build") / "network.pcap"))
    qmp = None
    results = {"cpus": args.cpus, "ram_mib": 128, "private_disk": str(disk),
               "binary_sha256": hashlib.sha256(args.binary.read_bytes()).hexdigest()}
    results["process_page_cap"] = 512 if args.default_profile else 2048
    base = f"{'https' if args.tls else 'http'}://10.0.2.2:{server.server_address[1]}"
    results["fixture_transport"] = "TLS disposable test CA" if args.tls else "HTTP"
    font = glyphs()
    try:
        guest.until("minik> ", timeout=120)
        baseline = free_pages(guest.command("mem"))
        results["baseline_free_pages"] = baseline
        if args.live_document or args.document_only:
            results["live_document"] = guest.command(
                "/data/browser-request https://www.engineergame.com", timeout=90)
            assert "request: finish" in results["live_document"]
            assert free_pages(guest.command("mem")) == baseline
            if args.document_only:
                results["final_free_pages"] = free_pages(guest.command("mem"))
                guest.halt()
                (root / "evidence.json").write_text(json.dumps(results, indent=2) + "\n")
                print(f"PASS exact guest document diagnostic: {root}", flush=True)
                return
        qmp = Monitor(root / "qmp.sock")

        def capture(name, accepts=lambda image: True):
            started = time.monotonic()
            deadline = time.monotonic() + 15
            while True:
                time.sleep(0.25)
                image = screenshot(qmp, root / f"{name}.ppm")
                if accepts(image):
                    results.setdefault("frame_wait_seconds", {})[name] = time.monotonic() - started
                    return image
                assert time.monotonic() < deadline, f"framebuffer did not reach {name}"

        def launch(background=False):
            send(guest, "/data/minikwm browser --trace" +
                 ("" if args.default_profile else " --desktop-profile") +
                 (" &" if background else ""))
            guest.until("browser: ready", timeout=120)
            time.sleep(0.3)

        def address(url):
            key(qmp, "ctrl", "l")
            text(qmp, url)
            key(qmp, "ret")

        def close(background=False):
            key(qmp, "f10")
            if background:
                deadline = time.monotonic() + 10
                while True:
                    output = guest.command("mem")
                    if "processes=3" in output and free_pages(output) == baseline:
                        return
                    assert time.monotonic() < deadline, output
                    time.sleep(0.1)
            guest.until("minik> ", timeout=60)
            for _ in range(30):
                current = free_pages(guest.command("mem"))
                if current == baseline:
                    return
                time.sleep(0.1)
            raise AssertionError((baseline, current))

        def color_count(image, color):
            return sum(pixel(image, x, y) == color
                       for y in range(172, 300) for x in range(112, 300))

        launch()
        address(base + "/home")
        guest.until("edit=false status=PAGE", timeout=90)
        home = capture("01-home", lambda image: color_count(image, (18, 100, 171)) >= 2800)
        assert color_count(home, (18, 100, 171)) >= 2800, "native CSS block pixels missing"
        key(qmp, "ret")
        guest.until("edit=false status=PAGE", timeout=90)
        linked = capture("02-link", lambda image: color_count(image, (171, 100, 18)) >= 2800)
        assert color_count(linked, (171, 100, 18)) >= 2800
        assert server.requests[-1] == "/next"
        key(qmp, "b")
        guest.until("edit=false status=PAGE", timeout=90)
        assert color_count(capture("03-back", lambda image: color_count(image, (18, 100, 171)) >= 2800), (18, 100, 171)) >= 2800
        address(base + "/bad")
        guest.until("status=ERROR", timeout=90)
        failed = capture("04-error", lambda image: matches(image, "ERROR", 112, 624, font, (176, 0, 0), (231, 238, 241)))
        assert matches(failed, "ERROR", 112, 624, font, (176, 0, 0), (231, 238, 241))
        assert color_count(failed, (18, 100, 171)) >= 2800
        address(base + "/eof")
        guest.until("status=ERROR", timeout=90)
        assert server.requests[-1] == "/eof"
        capture("04b-premature-eof", lambda image: matches(image, "ERROR", 112, 624, font, (176, 0, 0), (231, 238, 241)))
        server.slow.clear()
        address(base + "/slow")
        guest.until("request: stage=HTTP HEADERS", timeout=60)
        assert server.slow.wait(5)
        busy = capture("05-loading", lambda image: matches(image, "LOADING ASYNC", 116, 184, font, (176, 0, 0), (255, 255, 255)))
        assert matches(busy, "LOADING ASYNC", 116, 184, font, (176, 0, 0), (255, 255, 255))
        start = time.monotonic()
        # Genuine PS/2 title drag while the real server is still trickling.
        move(qmp, 300 - 640, 110 - 400)
        mouse(qmp, button=True)
        mouse(qmp, dx=30, dy=20)
        mouse(qmp, button=False)
        guest.until("window=130,112", timeout=20)
        guest.until("buttons=0 errors=0", timeout=20)
        results["loading_drag_elapsed_seconds"] = time.monotonic() - start
        moved = capture("06-loading-moved", lambda image: matches(image, "LOADING ASYNC", 146, 200, font, (176, 0, 0), (255, 255, 255)))
        assert matches(moved, "LOADING ASYNC", 146, 200, font, (176, 0, 0), (255, 255, 255))
        assert pixel(moved, 110, 150) != pixel(busy, 110, 150)
        started = time.monotonic()
        key(qmp, "esc")
        guest.until("browser: cancelled worker retired", timeout=10)
        results["escape_retirement_seconds"] = time.monotonic() - started
        time.sleep(0.4)
        cancelled = capture("07-cancelled", lambda image: matches(image, "CANCELLED", 142, 640, font, (176, 0, 0), (231, 238, 241)))
        assert matches(cancelled, "CANCELLED", 142, 640, font, (176, 0, 0), (231, 238, 241))
        # Queue a newer actual URL while a previous owned request is pending.
        address(base + "/slow")
        guest.until("request: stage=HTTP HEADERS", timeout=60)
        address(base + "/next")
        guest.until("browser: cancelled worker retired", timeout=20)
        guest.until("edit=false status=PAGE", timeout=90)
        assert server.requests[-1] == "/next"
        newer = capture("08-new-navigation", lambda image: sum(pixel(image, x, y) == (171, 100, 18) for y in range(192, 310) for x in range(142, 330)) >= 2800)
        assert sum(pixel(newer, x, y) == (171, 100, 18)
                   for y in range(192, 310) for x in range(142, 330)) >= 2800
        # F10 must not wait for the slow server, and all tasks/pages must retire.
        address(base + "/slow")
        guest.until("request: stage=HTTP HEADERS", timeout=60)
        start = time.monotonic()
        close()
        results["loading_close_elapsed_seconds"] = time.monotonic() - start
        assert results["loading_close_elapsed_seconds"] < 5
        launch()
        address(base + "/resource")
        guest.until("request: stage=HTTP HEADERS", timeout=60)
        # First headers belong to the document; wait for its actual CSS request.
        deadline = time.monotonic() + 10
        while (not server.requests or server.requests[-1] != "/slow") and time.monotonic() < deadline:
            time.sleep(0.1)
        assert server.requests[-1] == "/slow"
        capture("09-css-loading")
        close()
        launch()
        address(base + "/deadline")
        guest.until("request: stage=HTTP HEADERS", timeout=60)
        started = time.monotonic()
        guest.until("status=ERROR", timeout=50)
        results["deadline_observed_seconds"] = time.monotonic() - started
        assert results["deadline_observed_seconds"] < 40
        timeout_image = capture("10-deadline", lambda image: matches(image, "ERROR", 112, 624, font, (176, 0, 0), (231, 238, 241)))
        assert matches(timeout_image, "ERROR", 112, 624, font, (176, 0, 0), (231, 238, 241))
        address(base + "/home")
        guest.until("edit=false status=PAGE", timeout=90)
        assert color_count(capture("11-recovered", lambda image: color_count(image, (18, 100, 171)) >= 2800), (18, 100, 171)) >= 2800
        previous_requests = server.requests.count("/home")
        key(qmp, "r")
        guest.until("edit=false status=PAGE", timeout=90)
        capture("11b-reloaded", lambda image: color_count(image, (18, 100, 171)) >= 2800)
        assert server.requests.count("/home") == previous_requests + 1
        key(qmp, "pgdn")
        output = guest.until("edit=false status=PAGE", timeout=30)
        assert re.search(r"scroll=[1-9]\d* document=", output), output
        capture("11c-scrolled", lambda image: matches(image, "HTTP", 112, 674, font)
                and color_count(image, (18, 100, 171)) == 0)
        key(qmp, "pgup")
        guest.until("scroll=0 document=", timeout=30)
        capture("11d-scroll-restored", lambda image: color_count(image, (18, 100, 171)) >= 2800)
        results["physical_scroll_and_reload"] = True
        if args.live_browser:
            address("https://www.engineergame.com")
            guest.until("request: stage=", timeout=60)
            time.sleep(0.4)
            capture("12-exact-live-loading")
            for _ in range(3):
                key(qmp, "f6")
            guest.until("focus=", timeout=20)
            start = time.monotonic()
            guest.until("browser: state HTTP=", timeout=90)
            results["live_completion_wait_seconds"] = time.monotonic() - start
            capture("13-exact-live-result", lambda image: matches(image, "HTTP", 112, 674, font))
        close()
        # Closing just the browser must retire its worker while the same WM
        # process and display lease remain live. A process-exit check alone
        # would hide a leaked page or a dangling TLS arena.
        launch(background=True)
        key(qmp, "f1")
        key(qmp, "esc")
        pointer = [640, 400]

        def click_at(x, y):
            move(qmp, x - pointer[0], y - pointer[1])
            pointer[:] = [x, y]
            mouse(qmp, button=True)
            mouse(qmp, button=False)

        def manager_pages():
            # A foreground serial child cannot take the live display owner's
            # console. This diagnostic needs no input and can run in background.
            send(guest, "/data/browser-request --memory &")
            output = guest.until("browser-memory: ") + guest.until("\n")
            match = re.search(r"browser-memory: free=(\d+) processes=(\d+)", output)
            assert match and int(match[2]) == 4, output
            return int(match[1])

        click_at(120, 110)
        guest.until("browser-ui: closed; resources retire with last owner", timeout=30)
        time.sleep(0.5)
        manager_baseline = manager_pages()
        click_at(368, 716)
        guest.until("applications: opened Browser existing=false", timeout=60)
        address(base + "/slow")
        guest.until("request: stage=HTTP HEADERS", timeout=60)
        started = time.monotonic()
        click_at(120, 110)
        guest.until("browser-ui: closed; resources retire with last owner", timeout=10)
        results["window_close_active_wm_seconds"] = time.monotonic() - started
        assert results["window_close_active_wm_seconds"] < 5
        # No shell commands, other app mappings, display owner or VM were reset.
        deadline = time.monotonic() + 10
        while True:
            retired = manager_pages()
            if retired == manager_baseline:
                break
            assert time.monotonic() < deadline, (manager_baseline, retired)
            time.sleep(0.1)
        results["same_wm_closed_free_pages"] = [manager_baseline, retired]
        capture("14-window-closed-wm-alive")
        click_at(368, 716)
        guest.until("applications: opened Browser existing=false", timeout=60)
        address(base + "/home")
        guest.until("edit=false status=PAGE", timeout=90)
        capture("15-reopened", lambda image: color_count(image, (18, 100, 171)) >= 2800)
        close(background=True)
        results.update(final_free_pages=free_pages(guest.command("mem")),
                       requests=server.requests, real_ps2=True, exact_framebuffer_glyphs=True,
                       slow_network_drag_cancel_close=True, queued_navigation=True,
                       bounded_total_deadline=True)
        stages = re.findall(r"request: stage=([A-Z ]+) host=(\S+) ms=(\d+)", guest.transcript.decode(errors="replace"))
        maxima = {}
        for (stage, host, start), (following, next_host, end) in zip(stages, stages[1:]):
            if host == next_host and (
                stage == "CONNECT" and following in ("TLS", "HTTP SEND")
                or stage == "HTTP SEND" and following == "HTTP HEADERS"
                or stage == "TLS" and following == "HTTP SEND"
            ):
                maxima[stage] = max(maxima.get(stage, 0), int(end) - int(start))
        results["observed_stage_max_ms"] = maxima
        assert results["final_free_pages"] == baseline
        assert not server.errors, server.errors
        guest.halt()
        (root / "evidence.json").write_text(json.dumps(results, indent=2) + "\n")
        print(f"PASS browser responsiveness: {root}", flush=True)
    except Exception:
        if qmp:
            screenshot(qmp, root / "failure.ppm")
        print(guest.transcript.decode(errors="replace")[-14000:], flush=True)
        raise
    finally:
        if qmp:
            qmp.close()
        (root / "serial.log").write_bytes(guest.transcript)
        (root / "requests.json").write_text(json.dumps(server.requests, indent=2) + "\n")
        guest.close()
        server.shutdown()
        server.server_close()


if __name__ == "__main__":
    main()
