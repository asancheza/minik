#!/usr/bin/env python3
"""Offline real HTTP/TLS, QMP->PS/2 and framebuffer proof on private disks."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import select
import socketserver
import ssl
import subprocess
import tempfile
import threading
import time

from commands import response
from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, provision, upgrade, screenshot, send, move, mouse, pixel


def key(qmp, *codes):
    qmp.command("send-key", {"keys": [{"type": "qcode", "data": code} for code in codes],
                             "hold-time": 30})
    time.sleep(0.075)


def text(qmp, value):
    names = {"/": "slash", "-": "minus", ".": "dot"}
    shifted = {":": "semicolon", "?": "slash", "&": "7", "=": None}
    for char in value:
        if char in shifted and shifted[char]:
            key(qmp, "shift", shifted[char])
        elif "A" <= char <= "Z":
            key(qmp, "shift", char.lower())
        else:
            key(qmp, "equal" if char == "=" else names.get(char, char))


class Fixture(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self, certificate=None):
        self.requests = []
        self.errors = []
        self.context = None
        if certificate:
            from tls import FIXTURES
            self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
            self.context.minimum_version = ssl.TLSVersion.TLSv1_2
            self.context.maximum_version = ssl.TLSVersion.TLSv1_2
            self.context.set_alpn_protocols(["http/1.1"])
            self.context.load_cert_chain(FIXTURES / f"{certificate}.pem",
                                         FIXTURES / f"{certificate}.key")
        super().__init__(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.serve_forever, daemon=True)
        self.thread.start()

    @property
    def port(self):
        return self.server_address[1]

    def handle_error(self, request, address):
        import sys
        self.errors.append(repr(sys.exc_info()[1]))

    def close(self):
        self.shutdown()
        self.server_close()
        self.thread.join(timeout=5)
        assert not self.errors, self.errors


class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        conn = self.request
        conn.settimeout(15)
        if self.server.context:
            try:
                conn = self.server.context.wrap_socket(conn, server_side=True)
            except ssl.SSLError:
                return  # Deliberate certificate-rejection controls.
        with conn:
            request = bytearray()
            while b"\r\n\r\n" not in request:
                data = conn.recv(1024)
                assert data, "incomplete real guest request"
                request.extend(data)
                assert len(request) <= 4096
            method, target, version = bytes(request).split(b"\r\n", 1)[0].split(b" ")
            assert method == b"GET" and version == b"HTTP/1.1"
            assert b"Accept-Encoding: identity\r\n" in request
            self.server.requests.append(target.decode())
            home = (b"<head>HIDDEN_HEAD<style>HIDDEN_STYLE</style></head>"
                    b"<h1>Native browser home</h1><p>Readable &amp; real page</p>"
                    b'<script>HIDDEN_SCRIPT</script><!-- HIDDEN_COMMENT -->'
                    b'<a href="next?x=1&amp;y=2">Follow real relative link</a>'
                    b'<a href="/bad">Broken response link</a>'
                    b'<a href="javascript:alert(1)">Unsupported JS link</a>'
                    b'<a href="mailto:test@example.com">Unsupported mail link</a>'
                    b'<p>Unsafe &#27;[2J label</p>' +
                    b"".join(f"<p>Scroll row {i:02}</p>".encode() for i in range(60)))
            routes = {
                b"/engine": response(
                    b"<style>body{background:#f4f7fb} .card{background:#e8eef8;padding:12px;border:2px solid #334466;margin:4px;width:420px}"
                    b".card p{color:#315080}#result{color:#123456;font-size:14px;padding:4px}button{font-size:14px}"
                    b"</style><div class='card'><h2>Own native web engine</h2>"
                    b"<p id='result' style='color:#804020'>Waiting</p>"
                    b"<button id='go'>Run DOM event</button><p><a href='/dir/next?x=1&amp;y=2'>Real relative link</a></p></div>"
                    b"<script>let total=0;function sum(n){let i=0;while(i<n){total=total+i;i++;}return total;}"
                    b"let result=sum(5);if(result===10){document.getElementById('result').textContent='Computed '+result;}"
                    b"let p=document.createElement('p');p.textContent='Created by JavaScript';document.body.appendChild(p);"
                    b"document.getElementById('go').addEventListener('click',function(target){total++;"
                    b"document.getElementById('result').textContent='Clicked '+total;"
                    b"document.getElementById('result').style.backgroundColor='#24a060';});</script>"
                    + b"".join(f"<p>Native scroll {i:02}</p>".encode() for i in range(40)),
                    extra=b"Content-Type: text/html\r\n"),
                b"/engine-malformed": response(b"<p id='result'>Unchanged by bad JS</p><script>document.getElementById('result').textContent='wrong';let = ;</script>"),
                b"/engine-loop": response(b"<h2>Budget preserved page</h2><script>while(true){}</script>"),
                b"/engine-recursion": response(b"<p>Recursion kept page</p><script>function f(){return f();} f();</script>"),
                b"/engine-css": response(b"<style>p{color:#123456}#specific{color:#ff0000}p{color:#0000ff;padding:10px}</style><p id='specific'>Specific cascade</p>"),
                b"/engine-external": response(b"<link href='/not-loaded.css'><script src='/not-loaded.js'></script><p>External explicitly omitted</p>"),
                b"/start": response(b"", b"302 Found", b"Location: /dir/home\r\n"),
                b"/dir/home": response(home, extra=b"Content-Type: text/html\r\n"),
                b"/dir/next?x=1&y=2": response(b"<h1>Relative native success</h1>"),
                b"/slow": response(b"<h1>Slow native success</h1>"),
                b"/plain": response(b"Plain <not markup>\nSecond &amp; literal line",
                                    extra=b"Content-Type: text/plain\r\n"),
                b"/bad": b"NOT HTTP\r\n\r\n",
                b"/short": b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nshort",
                b"/over": response(b"x" * 262145),
                b"/gzip": response(b"not gzip", extra=b"Content-Encoding: gzip\r\n"),
                b"/binary": response(b"\0\xff", extra=b"Content-Type: image/png\r\n"),
                b"/missing": response(b"<h1>Missing native page</h1>", b"404 Not Found"),
                b"/rows": response(b"<p>bounded row</p>" * 1100),
                b"/links": response(b'<a href="/missing">bounded link</a>' * 70),
                b"/cycle": response(b'<a href="/cycle">Again</a>'),
                b"/loop": response(b"", b"302 Found", b"Location: /loop\r\n"),
                b"/downgrade": response(b"", b"302 Found", b"Location: http://10.0.2.2/\r\n"),
            }
            assert target in routes, target
            if target == b"/slow":
                time.sleep(2)
            payload = routes[target]
            try:
                # Actual fragmented transport; never inject response data into the guest.
                for offset in range(0, min(128, len(payload)), 7):
                    conn.sendall(payload[offset:min(offset + 7, 128)])
                for offset in range(128, len(payload), 16384):
                    conn.sendall(payload[offset:offset + 16384])
                if self.server.context:
                    conn.unwrap().close()
                else:
                    conn.shutdown(1)
            except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
                pass  # Bounded bodies, redirects and failures close their real socket early.


def drain(guest):
    while select.select([guest.process.stdout], [], [], 0.05)[0]:
        data = os.read(guest.process.stdout.fileno(), 8192)
        assert data, f"QEMU exited: {guest.process.poll()}"
        guest.transcript.extend(data)
        guest.pending.extend(data)
    guest.pending.clear()


def glyphs():
    source = (ROOT / "apps/src/wm.rs").read_text()
    font = {}
    for char, numbers in re.findall(r"b'(.)'\s*=>\s*\[([0-9, ;]+)\]", source):
        if ";" in numbers:
            value, count = map(int, numbers.split(";"))
            font[char] = [value] * count
        else:
            font[char] = [int(n) for n in numbers.split(",")]
    return font


def matches(image, value, x, y, font, fg=(21, 52, 72), bg=(231, 238, 241)):
    for col, char in enumerate(value):
        for dy, bits in enumerate(font[char]):
            for dx in range(5):
                expected = fg if bits & (16 >> dx) else bg
                if pixel(image, x + col * 6 + dx, y + dy) != expected:
                    return False
    return True


def legacy_text_proof(args, root, iso, binary, server, tls=False, invalid=None):
    """Retained baseline pixel protocol; main runs the structured-engine proof."""
    blank, disk = root / "blank.img", root / "browser.img"
    provision(blank)
    guest = Minik(iso=iso, disk=blank, network=False, cpus=args.cpus)
    try:
        guest.until("minik> ", timeout=90)
        guest.halt()
    finally:
        (root / "format.log").write_bytes(guest.transcript)
        guest.close()
    stripped = root / "minikwm.elf"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", binary, stripped], check=True)
    upgrade(blank, disk, additions=[f"/data/minikwm={stripped}"])
    guest = Minik(iso=iso, disk=disk, qmp=root / "qmp.sock", cpus=args.cpus,
                  capture=str(root.relative_to(ROOT / "build") / "network.pcap"))
    qmp = None
    font = glyphs()
    results = {}
    base = f"{'https' if tls else 'http'}://10.0.2.2:{server.port}"
    try:
        guest.until("minik> ", timeout=90)
        baseline = free_pages(guest.command("mem"))
        qmp = Monitor(root / "qmp.sock")
        send(guest, "/data/minikwm browser")
        guest.until("browser: ready", timeout=90)
        time.sleep(0.4)

        def capture(name):
            time.sleep(0.3)
            return screenshot(qmp, root / f"{name}.ppm")

        def url(value, expected):
            drain(guest)
            key(qmp, "ctrl", "l")
            text(qmp, value)
            time.sleep(0.2)
            drain(guest)
            key(qmp, "ret")
            output = guest.until(expected, timeout=90)
            time.sleep(0.3)
            return output

        def action(codes, expected):
            drain(guest)
            key(qmp, *codes)
            return guest.until(expected, timeout=90)

        action(["esc"], "status=URL EDIT CANCELLED")
        action(["r"], "status=URL EDIT CANCELLED")
        assert not server.requests, "reload without a page must not fetch or report loading"
        url(base + "/start", "status=PAGE LOADED")
        home = capture("01-home")
        assert matches(home, "Native browser home", 76, 190, font), "page title missing from actual glyph pixels"
        assert matches(home, "Readable & real page", 76, 199, font), "decoded HTML text missing"
        assert matches(home, "[1:", 76, 217, font, (255, 255, 255), (22, 123, 128)), "actual selected link row not highlighted"
        assert server.requests[-2:] == ["/start", "/dir/home"], server.requests
        assert b"HIDDEN_SCRIPT" not in guest.transcript  # No page contents mirrored to UART.
        action(["ret"], "status=PAGE LOADED")
        linked = capture("02-follow")
        assert matches(linked, "Relative native success", 76, 190, font)
        assert server.requests[-1] == "/dir/next?x=1&y=2"
        requests = len(server.requests)
        action(["ret"], "status=PAGE LOADED")
        assert len(server.requests) == requests, "Enter without links must not fetch"
        assert matches(capture("02-no-links"), "PAGE LOADED", 76, 352, font, (176, 0, 0)), \
            "Enter without links left a false loading indicator"
        action(["b"], "history=0")
        assert matches(capture("03-back"), "Native browser home", 76, 190, font)
        before_reload = server.requests.count("/dir/home")
        action(["r"], "status=PAGE LOADED")
        assert server.requests.count("/dir/home") == before_reload + 1
        action(["pgdn"], "scroll=16")
        scrolled = capture("04-scroll")
        assert not matches(scrolled, "Native browser home", 76, 190, font)
        assert any(matches(scrolled, f"Scroll row {n:02}", 76, 190 + row * 9, font)
                   for row in range(16) for n in range(60)), "actual scrolled glyphs missing"
        action(["ret"], "status=PAGE LOADED")
        action(["b"], "scroll=16")
        restored = capture("04-back-scroll")
        for y in range(190, 190 + 16 * 9):
            for x in range(76, 76 + 76 * 6):
                assert pixel(restored, x, y) == pixel(scrolled, x, y), "back did not restore real viewport"
        action(["pgup"], "scroll=0")
        # Selected link follows the actual HTML line, including failure preserving the old page.
        action(["down"], "selected=1")
        action(["ret"], "status=ERROR (PAGE UNCHANGED)")
        failed = capture("05-link-error")
        assert matches(failed, "Native browser home", 76, 190, font)
        assert matches(failed, "ERROR (PAGE UNCHANGED)", 76, 352, font, (176, 0, 0))
        assert server.requests[-1] == "/bad"
        action(["up"], "selected=0")
        # Focus isolation: PS/2 text cannot enter URL editing while another client is focused.
        action(["f6"], "focus=0")
        drain(guest)
        key(qmp, "ctrl", "l")
        text(qmp, "forbidden")
        key(qmp, "ret")
        time.sleep(0.3)
        unfocused = capture("06-unfocused")
        assert pixel(unfocused, 550, 131) == (67, 93, 112)
        action(["f6"], "focus=1")
        action(["f6"], "focus=2")
        assert server.requests[-1] == "/bad"
        action(["r"], "status=PAGE LOADED")
        assert matches(capture("07-focus-restored"), "Native browser home", 76, 190, font)

        for path, diagnostic in [("/short", "truncated HTTP response"),
                                 ("/over", "budget exceeded"), ("/gzip", "unsupported HTTP"),
                                 ("/binary", "unsupported Content-Type"), ("/loop", "too many HTTP redirects")]:
            url(base + path, diagnostic)
            image = capture("error-" + path[1:])
            assert matches(image, "ERROR (PAGE UNCHANGED)", 76, 352, font, (176, 0, 0))
            assert matches(image, "Native browser home", 76, 190, font)
        url("file:///bad", "invalid URL")
        assert matches(capture("error-url"), "ERROR (PAGE UNCHANGED)", 76, 352, font, (176, 0, 0))
        if tls:
            url(base + "/downgrade", "refusing HTTPS to HTTP redirect")
            assert matches(capture("error-downgrade"), "ERROR (PAGE UNCHANGED)", 76, 352, font, (176, 0, 0))
            url(f"https://10.0.2.2:{invalid.port}/start", "certificate flags 0x00000001")
            assert not invalid.requests, "expired certificate must not send an HTTP request"
            assert matches(capture("error-expired"), "ERROR (PAGE UNCHANGED)", 76, 352, font, (176, 0, 0))
        url(base + "/missing", "status=HTTP ERROR 404")
        missing = capture("08-http404")
        assert matches(missing, "Missing native page", 76, 190, font)
        assert matches(missing, "HTTP ERROR 404", 76, 352, font, (176, 0, 0))
        url(base + "/plain", "status=PAGE LOADED")
        plain = capture("08-plain")
        assert matches(plain, "Plain <not markup>", 76, 190, font)
        assert matches(plain, "Second &amp; literal line", 76, 199, font)
        url(base + "/rows", "truncated=true")
        bounded = capture("09-row-limit")
        assert matches(bounded, "bounded row", 76, 190, font)
        assert any(matches(bounded, "TRUNCATED", 76 + col * 6, 392, font)
                   for col in range(68)), "row bound warning missing from framebuffer"
        url(base + "/links", "links=64")
        limit = capture("10-link-limit")
        assert matches(limit, "bounded link", 76, 190, font)
        assert any(matches(limit, "TRUNCATED", 76 + col * 6, 392, font)
                   for col in range(68)), "link bound warning missing from framebuffer"
        drain(guest)
        key(qmp, "ctrl", "l")
        text(qmp, base + "/slow")
        time.sleep(0.2)
        drain(guest)
        key(qmp, "ret")
        loading = capture("10-loading")
        assert matches(loading, "LOADING: SYNCHRONOUS HTTP/TLS", 76, 352, font, (176, 0, 0))
        guest.until("status=PAGE LOADED", timeout=90)
        assert matches(capture("10-loaded"), "Slow native success", 76, 190, font)
        # Start a fresh history and verify exact cap instead of silently evicting pages.
        action(["f10"], "minikwm: stopped")
        guest.until("minik> ", timeout=90)
        assert free_pages(guest.command("mem")) == baseline
        send(guest, "/data/minikwm browser")
        guest.until("browser: ready", timeout=90)
        url(base + "/cycle", "status=PAGE LOADED")
        for depth in range(1, 17):
            action(["ret"], f"history={depth} ")
        count = server.requests.count("/cycle")
        action(["ret"], "HISTORY FULL (16)")
        assert server.requests.count("/cycle") == count, "history full must not fetch"
        assert matches(capture("11-history-full"), "HISTORY FULL (16)", 76, 352, font, (176, 0, 0))
        action(["b"], "history=15 ")
        action(["f10"], "minikwm: stopped")
        guest.until("minik> ", timeout=90)
        assert free_pages(guest.command("mem")) == baseline
        # Display and process recovery, plus transport error followed by a successful reopen.
        send(guest, "/data/minikwm browser")
        guest.until("browser: ready", timeout=90)
        url("http://10.0.2.2:1/", "status=ERROR (PAGE UNCHANGED)")
        capture("error-connect")
        url(base + "/start", "status=PAGE LOADED")
        assert matches(capture("12-reopened"), "Native browser home", 76, 190, font)
        action(["f10"], "minikwm: stopped")
        guest.until("minik> ", timeout=90)
        assert free_pages(guest.command("mem")) == baseline
        # Kill a separate real browser owner, then prove display/PS2 reacquisition.
        send(guest, "/data/minikwm browser &")
        launched = guest.until("browser: ready", timeout=90)
        pid = int(re.search(r"display: acquired pid=(\d+)", launched)[1])
        time.sleep(0.3)
        drain(guest)
        guest.command(f"kill {pid}", timeout=90)
        assert free_pages(guest.command("mem")) == baseline
        send(guest, "/data/minikwm browser")
        guest.until("browser: ready", timeout=90)
        url(base + "/start", "status=PAGE LOADED")
        assert matches(capture("13-after-kill"), "Native browser home", 76, 190, font)
        action(["f10"], "minikwm: stopped")
        guest.until("minik> ", timeout=90)
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("cat /etc/motd"), "our own Rust kernel")
        contains(guest.command("probe irq"), "disk-line=")
        results = dict(cpus=args.cpus, tls=tls, baseline_free_pages=baseline,
                       final_free_pages=baseline, requests=server.requests,
                       real_framebuffer_glyphs=True, focused_ps2_url=True,
                       relative_links_back_reload_scroll=True,
                       explicit_failure_and_bounds=True, history_cap=16,
                       private_iso=str(iso), private_disk=str(disk))
        (root / "evidence.json").write_text(json.dumps(results, indent=2) + "\n")
        guest.halt()
        print(f"PASS graphical browser HTTP{'/TLS' if tls else ''}: {root}", flush=True)
    except Exception:
        print(guest.transcript.decode(errors="replace")[-18000:], flush=True)
        raise
    finally:
        if qmp:
            qmp.close()
        (root / "serial.log").write_bytes(guest.transcript)
        (root / "requests.json").write_text(json.dumps(server.requests, indent=2) + "\n")
        guest.close()
    return results


def main():
    from native_engine import proof
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--evidence", type=Path, required=True)
    parser.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    parser.add_argument("--tls-test", action="store_true", help="build a separate disposable-CA ISO and repeat TLS proof")
    args = parser.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    server = Fixture()
    try:
        root = Path(tempfile.mkdtemp(prefix="http-", dir=args.evidence)).resolve()
        proof(args, root, args.iso.resolve(), args.out.resolve() / "minikwm", server)
    finally:
        server.close()
    if args.tls_test:
        from tls import certificates, FIXTURES
        certificates()
        original = hashlib.sha256(args.iso.read_bytes()).hexdigest()
        env = dict(os.environ, MINIK_TLS_TEST_CA=str(FIXTURES / "ca.pem"),
                   CARGO_TARGET_DIR="target/browser-tls")
        flags = "-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes"
        with (args.evidence / "tls-build.log").open("w") as log:
            subprocess.run(["make", "-j2", "image", "OUT=target/browser-tls/x86_64-unknown-none/release",
                            "EMBEDDED_USER_DIR=target/browser-tls/embedded",
                            "ISO_ROOT=build/browser-tls-iso", "ISO=build/browser-tls.iso"],
                           env=env, check=True, stdout=log, stderr=subprocess.STDOUT)
            subprocess.run(["cargo", "build", "--offline", "--release", "--target",
                            "x86_64-unknown-none", "-p", "minik-apps", "--bin", "minikwm"],
                           env=dict(env, CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS=flags),
                           check=True, stdout=log, stderr=subprocess.STDOUT)
        assert hashlib.sha256(args.iso.read_bytes()).hexdigest() == original
        server, expired = Fixture("valid"), Fixture("expired")
        try:
            production = Minik(iso=args.iso.resolve(), capture="browser-untrusted.pcap", cpus=args.cpus)
            try:
                production.until("minik> ", timeout=90)
                baseline = free_pages(production.command("mem"))
                output = production.command(f"curl https://10.0.2.2:{server.port}/start", timeout=90)
                contains(output, "certificate flags 0x00000008")
                assert not server.requests, "production must not trust the disposable fixture CA"
                assert free_pages(production.command("mem")) == baseline
                production.halt()
            finally:
                (args.evidence / "production-untrusted.log").write_bytes(production.transcript)
                production.close()
            root = Path(tempfile.mkdtemp(prefix="tls-", dir=args.evidence)).resolve()
            proof(args, root, ROOT / "build/browser-tls.iso",
                  ROOT / "target/browser-tls/x86_64-unknown-none/release/minikwm",
                  server, tls=True, invalid=expired)
        finally:
            server.close()
            expired.close()


if __name__ == "__main__":
    main()
