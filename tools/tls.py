#!/usr/bin/env python3
"""Offline, real-guest TLS verification; test trust never replaces production."""
import hashlib
import os
from pathlib import Path
import socket
import socketserver
import ssl
import subprocess
import sys
import threading
import time

from commands import Dns, PAGE, response, send, browser_frame
from network import default_dns_fixture
from smoke import Minik, ROOT, contains, free_pages

FIXTURES = ROOT / "build/tls-fixtures"
TEST_ISO = ROOT / "build/tls-test.iso"


def openssl(*args):
    subprocess.run(["openssl", *map(str, args)], cwd=FIXTURES, check=True,
                   stdout=subprocess.DEVNULL, stderr=subprocess.PIPE)


def certificates():
    FIXTURES.mkdir(parents=True, exist_ok=True)
    openssl("req", "-x509", "-newkey", "rsa:2048", "-nodes", "-keyout", "ca.key",
            "-out", "ca.pem", "-subj", "/CN=Minik disposable test CA", "-days", "3650",
            "-addext", "basicConstraints=critical,CA:TRUE",
            "-addext", "keyUsage=critical,keyCertSign,cRLSign")
    (FIXTURES / "index").write_text("")
    (FIXTURES / "serial").write_text("01\n")
    (FIXTURES / "ca.cnf").write_text("""
[ca]
default_ca = fixture
[fixture]
database = index
serial = serial
new_certs_dir = .
certificate = ca.pem
private_key = ca.key
default_md = sha256
policy = policy
[policy]
commonName = supplied
[leaf]
basicConstraints = critical,CA:FALSE
keyUsage = critical,digitalSignature
extendedKeyUsage = serverAuth
subjectAltName = DNS:minik.test,IP:10.0.2.2
""")
    for name, start, end in [
        ("valid", "20200101000000Z", "20900101000000Z"),
        ("expired", "20200101000000Z", "20210101000000Z"),
        ("future", "20910101000000Z", "20920101000000Z"),
    ]:
        openssl("req", "-new", "-newkey", "rsa:2048", "-nodes", "-keyout", f"{name}.key",
                "-out", f"{name}.csr", "-subj", f"/CN={name}.minik.test")
        openssl("ca", "-batch", "-config", "ca.cnf", "-extensions", "leaf",
                "-startdate", start, "-enddate", end, "-in", f"{name}.csr",
                "-out", f"{name}.pem", "-notext")


def build_test_iso():
    production = ROOT / "build/minik.iso"
    original = hashlib.sha256(production.read_bytes()).digest()
    env = dict(os.environ, MINIK_TLS_TEST_CA=str(FIXTURES / "ca.pem"),
               CARGO_TARGET_DIR="target/tls-test")
    with (ROOT / "build/tls-test-build.log").open("w") as log:
        subprocess.run(["make", "image", "OUT=target/tls-test/x86_64-unknown-none/release",
                        "EMBEDDED_USER_DIR=target/tls-test/x86_64-unknown-none/release/embedded",
                        "ISO_ROOT=build/tls-test-iso", "ISO=build/tls-test.iso"],
                       cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, check=True)
    assert hashlib.sha256(production.read_bytes()).digest() == original, "production ISO changed"


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self, certificate="valid"):
        self.errors = []
        self.requests = []
        self.sni = []
        self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.context.minimum_version = ssl.TLSVersion.TLSv1_2
        self.context.maximum_version = ssl.TLSVersion.TLSv1_2
        self.context.set_alpn_protocols(["h2", "http/1.1"])
        self.context.load_cert_chain(FIXTURES / f"{certificate}.pem",
                                     FIXTURES / f"{certificate}.key")
        self.context.set_servername_callback(lambda conn, name, ctx: self.sni.append(name))
        super().__init__(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.serve_forever, daemon=True)
        self.thread.start()

    def handle_error(self, request, address):
        self.errors.append(sys.exc_info()[1])

    @property
    def port(self):
        return self.server_address[1]

    def close(self):
        self.shutdown()
        self.server_close()
        self.thread.join(timeout=5)
        assert not self.errors, self.errors


class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(15)
        try:
            connection = self.server.context.wrap_socket(self.request, server_side=True)
        except ssl.SSLError:
            # The negative tests abort the handshake on certificate validation.
            return
        with connection:
            data = bytearray()
            while b"\r\n\r\n" not in data:
                part = connection.recv(1024)
                if not part:
                    return
                data.extend(part)
                assert len(data) <= 4096
            assert connection.selected_alpn_protocol() == "http/1.1"
            path = bytes(data).split(b" ")[1]
            assert b"Host: " in data
            assert b"Accept-Encoding: identity\r\n" in data
            self.server.requests.append((path, bytes(data)))
            if path == b"/redirect":
                payload = response(b"", b"302 Found", b"Location: /html\r\n")
            elif path == b"/scheme":
                payload = response(b"", b"302 Found",
                                   f"Location: //minik.test:{self.server.port}/html\r\n".encode())
            elif path == b"/loop":
                payload = response(b"", b"302 Found", b"Location: /loop\r\n")
            elif path == b"/downgrade":
                payload = response(b"", b"302 Found", b"Location: http://minik.test/\r\n")
            elif path == b"/html":
                payload = response(PAGE)
            elif path.startswith(b"/length?"):
                payload = response(b"Secure link success")
            elif path == b"/browser":
                payload = response(b'<a href="/html">Verified page</a>'
                                   b'<a href="/downgrade">Rejected downgrade</a>')
            elif path == b"/chunked":
                payload = (b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"
                           b"7\r\nsecure \r\n4\r\nbody\r\n0\r\nX-Verified: yes\r\n\r\n")
            elif path == b"/eof" or path == b"/raw-eof":
                payload = b"HTTP/1.0 200 OK\r\n\r\nauthenticated EOF"
            elif path == b"/short":
                payload = b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nshort"
            elif path == b"/large":
                payload = response(b"z" * 262144)
            elif path == b"/over":
                payload = response(b"z" * 262145)
            elif path in (b"/plain", b"/thread"):
                payload = response(b"saved secure bytes\n")
            else:
                raise AssertionError(path)
            try:
                # The first records split headers and chunk syntax into tiny
                # independent authenticated TLS records; the rest exercise 16K records.
                for offset in range(0, min(len(payload), 128), 7):
                    if path == b"/thread":
                        time.sleep(0.03)
                    connection.sendall(payload[offset:min(offset + 7, 128)])
                for offset in range(128, len(payload), 16384):
                    connection.sendall(payload[offset:offset + 16384])
                if path == b"/raw-eof":
                    connection.shutdown(socket.SHUT_WR)
                else:
                    connection.unwrap().close()
            except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
                # Redirects, overflow, and deliberate truncation close early.
                pass


class Upgrade(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(10)
        request = bytearray()
        while b"\r\n\r\n" not in request:
            data = self.request.recv(1024)
            assert data
            request.extend(data)
        self.request.sendall(response(
            b"", b"302 Found",
            f"Location: https://minik.test:{self.server.tls_port}/plain\r\n".encode()))


class BrokenHandshake(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.sendall(b"\x16\x03\x03\x00\x10\x01")


def guest_checks(server, expired, future, iso, upgrade, broken):
    guest = Minik(iso=iso, capture="tls-test.pcap")
    dns = Dns()
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("probe security"), "entropy and pointer bounds OK")
        with default_dns_fixture(dns):
            base = f"https://minik.test:{server.port}"
            contains(guest.command(f"probe threads-tls {base}/thread"),
                     "concurrent TLS rejected, owner preserved and arena reusable OK")
            contains(guest.command(f"curl http://minik.test:{upgrade}/"),
                     "saved secure bytes")
            output = guest.command(f"curl https://minik.test:{broken}/")
            contains(output, "TLS")
            contains(output, "sh: exit status 1")
            for path, expected in [
                ("/html", "Minik web"), ("/chunked", "secure body"),
                ("/eof", "authenticated EOF"), ("/redirect", "Hello & welcome !"),
                ("/scheme", "Hello & welcome !"),
            ]:
                output = guest.command(f"browse --dump {base}{path}")
                contains(output, expected)
                assert "exit status" not in output, output
                contains(output, f"HTTP 200 | https://minik.test:{server.port}/")
            contains(guest.command(f"curl -i {base}/plain"), "Content-Length: 19")
            contains(guest.command(f"curl -o /tmp/secure {base}/plain"), "saved 19 bytes")
            contains(guest.command("cat /tmp/secure"), "saved secure bytes")
            send(guest, f"browse {base}/redirect\r".encode())
            contains(browser_frame(guest), "Link 1/1")
            for _ in range(12):
                send(guest, b"\r")
                contains(browser_frame(guest), "Secure link success")
                send(guest, b"b")
                contains(browser_frame(guest), "Link 1/1")
            send(guest, b"\x03")
            contains(guest.until("minik> "), "\x1b[0m\x1b[?25h\x1b[?1049l")
            send(guest, f"browse {base}/browser\r".encode())
            browser_frame(guest)
            send(guest, b"j")
            browser_frame(guest)
            send(guest, b"\r")
            contains(browser_frame(guest), "refusing HTTPS to HTTP redirect")
            send(guest, b"k")
            browser_frame(guest)
            send(guest, b"\r")
            contains(browser_frame(guest), "Hello & welcome !")
            send(guest, b"q")
            guest.until("minik> ")
            contains(guest.command(f"curl https://10.0.2.2:{server.port}/plain"), "saved secure bytes")
            output = guest.command(f"curl {base}/large")
            contains(output, "z" * 262144)
            assert "budget exceeded" not in output, output[-1000:]
            for url, expected in [
                (f"{base}/raw-eof", "TLS failed"),
                (f"{base}/short", "truncated"),
                (f"{base}/over", "budget exceeded"),
                (f"{base}/downgrade", "refusing HTTPS to HTTP redirect"),
                (f"{base}/loop", "too many HTTP redirects"),
                (f"https://wrong.test:{server.port}/plain", "certificate flags 0x00000004"),
                (f"https://minik.test:{expired.port}/plain", "certificate flags 0x00000001"),
                (f"https://minik.test:{future.port}/plain", "certificate flags 0x00000200"),
            ]:
                output = guest.command(f"curl {url}")
                contains(output, expected)
                contains(output, "sh: exit status 1")
            # Repeated success/failure plus next success checks socket/arena release.
            for _ in range(8):
                contains(guest.command(f"curl https://wrong.test:{server.port}/plain"),
                         "certificate flags 0x00000004")
                contains(guest.command(f"curl {base}/plain"), "saved secure bytes")
            assert free_pages(guest.command("mem")) == baseline, "TLS process pages leaked"
        guest.halt()
        assert "minik.test" in server.sni
    finally:
        (ROOT / "build/tls-test.log").write_bytes(guest.transcript)
        guest.close()
        dns.close()


def production_rejection(server):
    # The same controlled CA is deliberately NOT trusted by the production ISO.
    guest = Minik(capture="tls-untrusted.pcap")
    try:
        guest.until("minik> ")
        output = guest.command(f"curl https://10.0.2.2:{server.port}/plain")
        contains(output, "certificate flags 0x00000008")
        contains(output, "sh: exit status 1")
        assert "TEST TRUST" not in output
        guest.halt()
    finally:
        guest.close()


def platform_failures(server, iso):
    for options, message in [
        ({"cpu": "qemu64,+nx,-rdrand"}, "entropy or socket I/O: required platform service unavailable"),
        ({"rtc": "base=1990-01-01T00:00:00"}, "UTC clock: required platform service unavailable"),
    ]:
        guest = Minik(iso=iso, **options)
        try:
            guest.until("minik> ")
            output = guest.command(f"curl https://10.0.2.2:{server.port}/plain")
            contains(output, message)
            contains(output, "sh: exit status 1")
            contains(guest.command("echo still-running"), "still-running")
            guest.halt()
        finally:
            guest.close()


def main():
    certificates()
    build_test_iso()
    servers = [Server(name) for name in ("valid", "expired", "future")]
    plain = []
    for handler in (Upgrade, BrokenHandshake):
        fixture = socketserver.ThreadingTCPServer(("127.0.0.1", 0), handler)
        fixture.daemon_threads = True
        fixture.tls_port = servers[0].port
        threading.Thread(target=fixture.serve_forever, daemon=True).start()
        plain.append(fixture)
    try:
        production_rejection(servers[0])
        guest_checks(*servers, TEST_ISO, *(s.server_address[1] for s in plain))
        platform_failures(servers[0], TEST_ISO)
        print("PASS: verified TLS, SNI, roots/hostname/expiry/future rejection, authenticated EOF, "
              "fragmentation, redirects, exact 256KiB bound, cleanup and platform failures")
    except Exception:
        log = ROOT / "build/tls-test.log"
        if log.exists():
            sys.stderr.write(log.read_text(errors="replace")[-12000:])
        raise
    finally:
        for server in servers:
            server.close()
        for server in plain:
            server.shutdown()
            server.server_close()
        # Disposable private keys do not belong in an ISO or persistent artifacts.
        for key in FIXTURES.glob("*.key"):
            key.unlink()


if __name__ == "__main__":
    main()
