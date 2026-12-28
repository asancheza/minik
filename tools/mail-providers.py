#!/usr/bin/env python3
"""Private native QEMU/HTTPS provider proof. Never contacts actual mail services."""
import argparse
import base64
from email import policy
from email.parser import BytesParser
import hashlib
import http.client
import json
import os
from pathlib import Path
import runpy
import socketserver
import socket
import ssl
import subprocess
import sys
import threading
from urllib.parse import parse_qs, urlsplit

sys.dont_write_bytecode = True
from commands import Dns, response
from network import default_dns_fixture
from smoke import Minik, ROOT, contains, free_pages
import tls

PRIVATE = ROOT / "build/mail-proof"
ISO = PRIVATE / "mail.iso"
ACCESS = "minik-disposable-fixture-access"
REFRESH = "minik-disposable-fixture-refresh"
HOSTS = ("minik.test", "gmail.googleapis.com", "oauth2.googleapis.com",
         "login.microsoftonline.com", "graph.microsoft.com")


def certificates():
    tls.FIXTURES = PRIVATE / "certificates"
    tls.certificates()
    config = tls.FIXTURES / "ca.cnf"
    text = config.read_text()
    text = text.replace("DNS:minik.test,IP:10.0.2.2",
                        ",".join("DNS:" + h for h in HOSTS) + ",IP:10.0.2.2")
    config.write_text(text)
    tls.openssl("req", "-new", "-newkey", "rsa:2048", "-nodes",
                "-keyout", "provider.key", "-out", "provider.csr", "-subj", "/CN=minik.test")
    tls.openssl("ca", "-batch", "-config", "ca.cnf", "-extensions", "leaf",
                "-startdate", "20200101000000Z", "-enddate", "20900101000000Z",
                "-in", "provider.csr", "-out", "provider.pem", "-notext")


def build():
    env = dict(os.environ, CARGO_BUILD_JOBS="2", CARGO_TARGET_DIR="target/mail-proof",
               MINIK_TLS_TEST_CA=str(tls.FIXTURES / "ca.pem"))
    with (PRIVATE / "build.log").open("w") as log:
        subprocess.run(["make", "image", "OUT=target/mail-proof/x86_64-unknown-none/release",
                        "EMBEDDED_USER_DIR=target/mail-proof/x86_64-unknown-none/release/embedded",
                        "MICROPYTHON_BUILD=" + str(PRIVATE / "micropython"),
                        "ISO_ROOT=build/mail-proof/iso", "ISO=build/mail-proof/mail.iso"],
                       cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, check=True)
        env["CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS"] = (
            "-C link-arg=-Tuser/linker.ld -C relocation-model=static "
            "-C code-model=small -C no-redzone=yes")
        subprocess.run(["cargo", "build", "--offline", "--release", "--target",
                        "x86_64-unknown-none", "-p", "minik-mail", "--features", "proof",
                        "--bin", "mailprobe"], cwd=ROOT, env=env, stdout=log,
                       stderr=subprocess.STDOUT, check=True)
    executable = ROOT / "target/mail-proof/x86_64-unknown-none/release/mailprobe"
    subprocess.run(["x86_64-linux-gnu-objcopy", "--strip-all", str(executable),
                    str(PRIVATE / "mailprobe")], check=True)
    return PRIVATE / "mailprobe"


def gmail_message(identifier="fixture-message", metadata=False):
    payload = {"headers": [{"name": "Subject", "value": "Fixture subject"},
                            {"name": "From", "value": "sender@example.test"}],
               "mimeType": "multipart/alternative",
               "parts": [{"mimeType": "text/html", "body": {"data": base64.urlsafe_b64encode(
                   b'<script>throw 1</script><img src="https://never-contact.invalid/">').decode().rstrip("=")}},
                         {"mimeType": "text/plain", "body": {"data": base64.urlsafe_b64encode(
                             b"Native fixture plain text.\n").decode().rstrip("=")}}]}
    if metadata:
        payload.pop("parts")
    return {"id": identifier, "snippet": "Fixture preview", "payload": payload}


def graph_message(identifier="fixture-message", html=False):
    return {"id": identifier, "subject": "Fixture subject", "bodyPreview": "Fixture preview",
            "from": {"emailAddress": {"address": "sender@example.test"}},
            "body": {"contentType": "html" if html else "text",
                     "content": "<script>throw 1</script>" if html else "Native fixture plain text.\n"}}


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self):
        self.errors = []
        self.visits = []
        self.device_polls = 0
        self.sends = 0
        self.callbacks = 0
        self.callback_threads = []
        self.pkce_challenge = None
        self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.context.minimum_version = ssl.TLSVersion.TLSv1_2
        self.context.maximum_version = ssl.TLSVersion.TLSv1_2
        self.context.set_alpn_protocols(["http/1.1"])
        self.context.load_cert_chain(tls.FIXTURES / "provider.pem", tls.FIXTURES / "provider.key")
        super().__init__(("127.0.0.1", 443), Handler)
        self.thread = threading.Thread(target=self.serve_forever, daemon=True)
        self.thread.start()

    def handle_error(self, request, address):
        # Do not include raw requests, headers, tokens or callback targets in logs.
        error = sys.exc_info()
        trace = error[2]
        while trace.tb_next:
            trace = trace.tb_next
        self.errors.append(f"fixture {error[0].__name__} at line {trace.tb_lineno}")

    def close(self):
        self.shutdown()
        self.server_close()
        self.thread.join(timeout=5)
        for thread in self.callback_threads:
            thread.join(timeout=10)

    def callback(self, port, path, state):
        connection = http.client.HTTPConnection("127.0.0.1", port, timeout=10)
        try:
            connection.request("GET", path + "?state=" + state
                               + "&code=minik-disposable-fixture-code")
            answer = connection.getresponse()
            assert answer.status == 200
            assert b"Return to Minik" in answer.read()
            self.callbacks += 1
        except Exception as error:
            self.errors.append("private callback " + type(error).__name__)
        finally:
            connection.close()


class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(10)
        with self.server.context.wrap_socket(self.request, server_side=True) as connection:
            request = bytearray()
            while b"\r\n\r\n" not in request:
                part = connection.recv(2048)
                assert part
                request.extend(part)
                assert len(request) <= 16384
            head, body = bytes(request).split(b"\r\n\r\n", 1)
            line, *headers = head.decode().split("\r\n")
            method, target, version = line.split(" ")
            assert version == "HTTP/1.1"
            fields = dict(h.split(": ", 1) for h in headers)
            length = int(fields.get("Content-Length", "0"))
            assert length <= 32768
            while len(body) < length:
                part = connection.recv(min(4096, length - len(body)))
                assert part
                body += part
            assert len(body) == length
            host = fields["Host"]
            assert host in HOSTS
            parsed = urlsplit(target)
            path, query = parsed.path, parse_qs(parsed.query)
            self.server.visits.append((host, method, path))
            assert "client_secret" not in body.decode(errors="replace")
            if path.endswith("/token"):
                assert method == "POST" and "Authorization" not in fields
                form = parse_qs(body.decode())
                assert form["client_id"] == ["minik-disposable-fixture-client"]
                grant = form["grant_type"][0]
                if grant.endswith("device_code"):
                    assert form["device_code"] == ["minik-disposable-fixture-device"]
                    self.server.device_polls += 1
                    if self.server.device_polls == 1:
                        payload = response(b'{"error":"authorization_pending"}', b"400 Bad Request")
                    else:
                        payload = response(json.dumps({"token_type": "Bearer", "access_token": ACCESS,
                                                       "refresh_token": REFRESH, "expires_in": 3600,
                                                       "scope": "Mail.Read Mail.Send"}).encode())
                else:
                    if grant == "authorization_code":
                        assert form["code"] == ["minik-disposable-fixture-code"]
                        assert len(form["code_verifier"][0]) == 43
                        assert base64.urlsafe_b64encode(hashlib.sha256(
                            form["code_verifier"][0].encode()).digest()).decode().rstrip("=") == self.server.pkce_challenge
                        assert form["redirect_uri"][0].startswith("http://127.0.0.1:")
                    else:
                        assert grant == "refresh_token" and form["refresh_token"] == [REFRESH]
                    payload = response(json.dumps({"token_type": "Bearer", "access_token": ACCESS,
                                                   "refresh_token": REFRESH, "expires_in": 3600}).encode())
            elif path.endswith("/devicecode"):
                assert "Authorization" not in fields and method == "POST"
                payload = response(json.dumps({"device_code": "minik-disposable-fixture-device",
                                               "user_code": "TEST-CODE",
                                               "verification_uri": "https://microsoft.com/devicelogin",
                                               "expires_in": 120, "interval": 1}).encode())
            elif path == "/native-handoff":
                assert "Authorization" not in fields and method == "POST"
                authorization = urlsplit(json.loads(body)["url"])
                assert authorization.hostname == "accounts.google.com"
                parameters = parse_qs(authorization.query)
                redirect = urlsplit(parameters["redirect_uri"][0])
                assert redirect.hostname == "127.0.0.1"
                assert parameters["code_challenge_method"] == ["S256"]
                assert len(parameters["code_challenge"][0]) == 43
                self.server.pkce_challenge = parameters["code_challenge"][0]
                thread = threading.Thread(target=self.server.callback, args=(
                    redirect.port, redirect.path, parameters["state"][0]), daemon=True)
                self.server.callback_threads.append(thread)
                thread.start()
                payload = response(b"callback scheduled")
            elif path in ("/redirect", "/legacy"):
                assert "Authorization" not in fields and method == "GET"
                payload = (response(b"", b"302 Found", b"Location: /legacy\r\n")
                           if path == "/redirect" else response(b"legacy get preserved"))
            else:
                assert fields["Authorization"] == "Bearer " + ACCESS
                if path in ("/api-redirect",) or path.endswith("/fixture-redirect"):
                    payload = response(b"", b"302 Found", b"Location: https://untrusted.invalid/stolen\r\n")
                elif path.endswith("/fixture-error"):
                    payload = response(b'{"error":{"code":"Forbidden"}}', b"403 Forbidden")
                elif path.endswith("/fixture-unauthorized"):
                    payload = response(b'{"error":{"code":"InvalidAuthenticationToken"}}', b"401 Unauthorized")
                elif path == "/api":
                    assert method == "POST" and json.loads(body) == {"native": "post"}
                    payload = response(b"native post verified")
                elif path.endswith("/labels"):
                    payload = response(b'{"labels":[{"id":"INBOX","name":"Fixture inbox"}]}')
                elif path.endswith("/mailFolders"):
                    payload = response(b'{"value":[{"id":"inbox","displayName":"Fixture inbox"}]}')
                elif path.endswith("/messages/send") or path.endswith("/sendMail"):
                    assert method == "POST"
                    mail = json.loads(body)
                    if host == "gmail.googleapis.com":
                        raw = mail["raw"]
                        mime = BytesParser(policy=policy.default).parsebytes(
                            base64.urlsafe_b64decode(raw + "=" * (-len(raw) % 4)))
                        assert str(mime["Subject"]) == "Native fixture"
                        assert mime.get_content() == "Fixture body.\n"
                        payload = response(b'{"id":"fixture-sent"}')
                    else:
                        assert mail["message"]["body"]["contentType"] == "Text"
                        assert mail["message"]["body"]["content"] == "Fixture body.\n"
                        payload = response(b"", b"202 Accepted")
                    self.server.sends += 1
                elif path.endswith("/messages"):
                    if host == "gmail.googleapis.com":
                        data = ({"messages": []} if "pageToken" in query else
                                {"messages": [{"id": "fixture-message"}], "nextPageToken": "fixture-page"})
                    else:
                        data = ({"value": []} if "$skip" in query else
                                {"value": [graph_message()], "@odata.nextLink":
                                 "https://graph.microsoft.com/v1.0/me/mailFolders/inbox/messages?$skip=12"})
                    payload = response(json.dumps(data).encode())
                else:
                    assert path.endswith(("/fixture-message", "/fixture-html"))
                    if host == "gmail.googleapis.com":
                        data = gmail_message(metadata=query.get("format") == ["metadata"])
                        if path.endswith("/fixture-html"):
                            data["payload"] = {"mimeType": "text/html", "body": {"data": "PHNjcmlwdD4"}}
                    else:
                        if not path.endswith("/fixture-html") and "body" in query.get("$select", [""])[0]:
                            assert fields["Prefer"] == 'outlook.body-content-type="text"'
                        data = graph_message(html=path.endswith("/fixture-html"))
                    payload = response(json.dumps(data).encode())
            try:
                # Fragmentation covers native partial headers and response body reads.
                for offset in range(0, len(payload), 97):
                    connection.sendall(payload[offset:offset + 97])
                connection.unwrap().close()
            except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
                pass


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--skip-build", action="store_true")
    args = parser.parse_args()
    if ROOT != Path("/work") or not Path("/.dockerenv").exists():
        raise RuntimeError("Run only in a new private Docker /work container.")
    PRIVATE.mkdir(parents=True, exist_ok=True)
    if not args.skip_build:
        certificates()
        executable = build()
    else:
        tls.FIXTURES = PRIVATE / "certificates"
        executable = PRIVATE / "mailprobe"
    provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
    upgrade = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]
    blank = PRIVATE / "blank.img"
    if not blank.exists():
        provision(blank)
    guest = Minik(iso=ISO, disk=blank, network=False)
    try:
        guest.until("minik> ")
        guest.halt()
    finally:
        guest.close()
    disk = PRIVATE / "proof.img"
    disk.unlink(missing_ok=True)
    upgrade(blank, disk, additions=[f"/data/mailprobe={executable}"])
    server, dns = Server(), Dns()
    port_reservation = socket.socket()
    port_reservation.bind(("127.0.0.1", 0))
    host_port = port_reservation.getsockname()[1]
    port_reservation.close()
    guest = None
    try:
        with default_dns_fixture(dns):
            guest = Minik(iso=ISO, disk=disk, capture="mail-proof/private.pcap",
                          netdev=f"user,id=net0,hostfwd=tcp:127.0.0.1:{host_port}-:8088")
            guest.until("minik> ")
            baseline = free_pages(guest.command("mem"))
            for mode in ("http", "outlook", "gmail"):
                result = guest.command(f"/data/mailprobe {mode} {host_port}", timeout=90)
                contains(result, "legacy GET preserved" if mode == "http" else "private fixtures only")
                assert "sh: exit status" not in result, result
                print(result.strip())
            assert free_pages(guest.command("mem")) == baseline, "proof process pages leaked"
            guest.halt()
        assert not server.errors, server.errors
        assert server.sends == 2
        assert server.callbacks == 1
        assert not any("untrusted" in host for host, _, _ in server.visits)
        print("PASS: native Gmail PKCE host-loopback forwarded callback/token exchange, Outlook device flow, HTTPS list/read/send/refresh, "
              "pagination and redirect safety; private fixtures, not live account proof.")
    finally:
        if guest:
            (PRIVATE / "guest.log").write_bytes(guest.transcript)
            guest.close()
        if server.errors:
            print("Private fixture failures:", server.errors, file=sys.stderr)
        server.close()
        dns.close()


if __name__ == "__main__":
    main()
