#!/usr/bin/env python3
"""Actual 128 MiB guest signed-package checks; disposable trust and v3 disks."""
import copy
import argparse
import hashlib
import importlib.util
import json
import os
from pathlib import Path
import re
import runpy
import shutil
import socketserver
import ssl
import subprocess
import sys
import tempfile
import threading
import time

sys.dont_write_bytecode = True
from smoke import Minik, ROOT, contains, free_pages
import tls

provision = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
spec = importlib.util.spec_from_file_location("publisher", ROOT / "tools/pkg-repository.py")
publisher = importlib.util.module_from_spec(spec)
spec.loader.exec_module(publisher)
LOG = ROOT / "build/packages-test.log"
TEST_ISO = ROOT / "build/pkg-test.iso"


def command(*args, **kwargs):
    subprocess.run(list(map(str, args)), check=True, stdout=subprocess.DEVNULL,
                   stderr=subprocess.PIPE, **kwargs)


class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(10)
        try:
            connection = self.server.context.wrap_socket(self.request, server_side=True)
        except ssl.SSLError:
            return
        with connection:
            request = bytearray()
            while b"\r\n\r\n" not in request:
                part = connection.recv(1024)
                if not part:
                    return
                request.extend(part)
                assert len(request) <= 4096
            path = bytes(request).split(b" ")[1].decode()
            assert path.startswith("/pkg/"), path
            name = path.removeprefix("/pkg/")
            data = self.server.files.get(name)
            status = b"200 OK" if data is not None else b"404 Not Found"
            data = data if data is not None else b"missing"
            size = len(data) + (1 if name == self.server.short else 0)
            response = b"HTTP/1.1 " + status + b"\r\nContent-Length: " + str(size).encode() + b"\r\nConnection: close\r\n\r\n" + data
            try:
                connection.sendall(response)
                connection.unwrap().close()
            except (BrokenPipeError, ConnectionResetError, ssl.SSLError):
                pass


class Server(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self):
        self.context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
        self.context.minimum_version = ssl.TLSVersion.TLSv1_2
        self.context.maximum_version = ssl.TLSVersion.TLSv1_2
        self.context.set_alpn_protocols(["http/1.1"])
        self.context.load_cert_chain(tls.FIXTURES / "valid.pem", tls.FIXTURES / "valid.key")
        self.files = {}
        self.short = None
        self.errors = []
        super().__init__(("127.0.0.1", 0), Handler)
        self.thread = threading.Thread(target=self.serve_forever, daemon=True)
        self.thread.start()

    def handle_error(self, request, address):
        self.errors.append(sys.exc_info()[1])

    def close(self):
        self.shutdown()
        self.server_close()
        self.thread.join(timeout=5)
        assert not self.errors, self.errors


def build_iso(server, key):
    production = ROOT / "build/minik.iso"
    original = hashlib.sha256(production.read_bytes()).digest()
    env = dict(os.environ, MINIK_TLS_TEST_CA=str(tls.FIXTURES / "ca.pem"),
               MINIK_PKG_TESTING="1", MINIK_PKG_TEST_KEY=str(key),
               MINIK_PKG_TEST_URL=f"https://10.0.2.2:{server.server_address[1]}/pkg/",
               CARGO_TARGET_DIR="target/pkg-test")
    with (ROOT / "build/pkg-test-build.log").open("w") as log:
        subprocess.run(["make", "image", "OUT=target/pkg-test/x86_64-unknown-none/release",
                        "ISO_ROOT=build/pkg-test-iso", "ISO=build/pkg-test.iso"],
                       cwd=ROOT, env=env, stdout=log, stderr=subprocess.STDOUT, check=True)
    assert hashlib.sha256(production.read_bytes()).digest() == original
    assert key.read_bytes() not in production.read_bytes(), "test package trust leaked"


def sign(server, catalog, key, work):
    data = (json.dumps(catalog, separators=(",", ":")) + "\n").encode()
    path = work / "catalog.json"
    path.write_bytes(data)
    command("openssl", "dgst", "-sha256", "-sign", key, "-out", work / "catalog.sig", path)
    server.files["catalog.json"] = data
    server.files["catalog.sig"] = (work / "catalog.sig").read_bytes()


def rejected(guest, line, expected):
    output = guest.command(line)
    contains(output, expected)
    contains(output, "sh: exit status 1")
    return output


def boot(disk, options=""):
    guest = Minik(iso=TEST_ISO, disk=disk, disk_options=options, capture="packages-test.pcap")
    guest.until("minik> ")
    return guest


def close(guest):
    with LOG.open("ab") as log:
        log.write(guest.transcript)
    guest.close()


def checks(server, root, key, catalog, apps, installed_image):
    disk = root / "packages.img"
    provision(disk)
    guest = boot(disk)
    try:
        baseline = free_pages(guest.command("mem"))
        for _ in range(3):
            contains(guest.command("probe locks"), "advisory locks")
            assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("pkg update"), "updated signed catalog")
        contains(guest.command("pkg search fix"), "fixture 1.0.0")
        contains(guest.command("pkg install fixture"), "installed fixture 1.0.0")
        contains(guest.command("pkg list"), "fixture 1.0.0 installed")
        contains(guest.command("pkg run fixture native-package-ok"), "native-package-ok\n")
        contains(guest.command("/data/apps/fixture direct-disk-exec"), "direct-disk-exec\n")
        for _ in range(5):
            contains(guest.command("pkg install fixture"), "already installed")
            contains(guest.command("pkg run fixture repeat"), "repeat\n")
            assert free_pages(guest.command("mem")) == baseline, "pkg process pages leaked"
        rejected(guest, "control run 1001 77 0 pkg update", "requires uid 0")
        rejected(guest, "control run 1001 77 0 pkg install fresh", "requires uid 0")
        contains(guest.command("control run 1001 77 0 pkg run fixture unprivileged"), "unprivileged\n")
        guest.command("control chmod 777 /data/apps")
        rejected(guest, "pkg install fresh", "unsafe path")
        guest.command("control chmod 755 /data/apps")
        # Competing package processes share an inode lock, not a stale PID file.
        concurrent = guest.command("pkg update | pkg update")
        contains(concurrent, "would block")
        contains(guest.command("pkg update"), "updated signed catalog")
        good_signature = server.files["catalog.sig"]
        server.files["catalog.sig"] = bytes(70)
        rejected(guest, "pkg update", "signature rejected")
        server.files["catalog.sig"] = good_signature
        command("openssl", "genpkey", "-algorithm", "EC", "-pkeyopt",
                "ec_paramgen_curve:P-256", "-out", root / "wrong-key.pem")
        sign(server, catalog, root / "wrong-key.pem", root)
        rejected(guest, "pkg update", "signature rejected")
        sign(server, catalog, key, root)
        contains(guest.command("pkg search fixture"), "fixture 1.0.0")
        for field, value, expected in [
            ("arch", "aarch64", "Compatibility"),
            ("abi", 999, "Compatibility"),
            ("expires", 1, "Expired"),
            ("serial", 1, "rollback rejected"),
        ]:
            bad = copy.deepcopy(catalog)
            bad[field] = value
            sign(server, bad, key, root)
            rejected(guest, "pkg update", expected)
        bad = copy.deepcopy(catalog)
        bad["packages"][0]["path"] = "../fixture"
        sign(server, bad, key, root)
        rejected(guest, "pkg update", "Name")
        bad = copy.deepcopy(catalog)
        bad["packages"][1] = bad["packages"][0]
        sign(server, bad, key, root)
        rejected(guest, "pkg update", "Duplicate")
        sign(server, catalog, key, root)
        server.short = "catalog.json"
        rejected(guest, "pkg update", "truncated")
        server.short = None
        contains(guest.command("pkg update"), "updated signed catalog")
        # A signed digest/size is checked before any target file/reservation.
        artifact = "fresh-1.0.0.elf"
        original = server.files[artifact]
        server.files[artifact] = bytes(len(original))
        rejected(guest, "pkg install fresh", "SHA-256 mismatch")
        contains(guest.command("control stat /data/apps/fresh"), "not found")
        server.files[artifact] = original[:-1]
        rejected(guest, "pkg install fresh", "SHA-256 mismatch")
        server.files[artifact] = original
        server.short = artifact
        rejected(guest, "pkg install fresh", "truncated")
        server.short = None
        rejected(guest, "pkg install badelf", "Elf")
        guest.command("touch /data/apps/collision")
        rejected(guest, "pkg install collision", "unowned file")
        # Simulate interruption after a real pending reservation/partial payload.
        pending = next(p for p in catalog["packages"] if p["name"] == "pending")
        record = f"P pending 1.0.0 {pending['size']} {pending['sha256']}\\n"
        guest.command("python -c f=open('/data/apps/.state','a'); f.write('" + record + "'); f.close()")
        guest.command("write /data/apps/pending partial")
        contains(guest.command("pkg list"), "pending (not installed)")
        rejected(guest, "pkg run pending", "pending, retry")
        contains(guest.command("pkg install pending"), "installed pending")
        contains(guest.command("pkg run pending recovered"), "recovered\n")
        # Enforced memory quota must be a reported failure, never success metadata.
        contains(guest.command("control create 1"), "group=2")
        guest.command("control limit 2 300 4 0")
        output = guest.command("control run 0 0 2 pkg install fresh")
        contains(output, "quota")
        contains(output, "sh: exit status 1")
        contains(guest.command("control group 2"), "pages=0/300 tasks=0/4 processes=0")
        guest.command("control remove 2")
        assert free_pages(guest.command("mem")) == baseline
        for name in apps:
            contains(guest.command(f"pkg install {name}"), f"installed {name} 1.0.0")
            assert free_pages(guest.command("mem")) == baseline
        if apps:
            listing = guest.command("pkg list")
            for name in apps:
                contains(listing, f"{name} 1.0.0 installed")
        guest.halt()
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        close(guest)
    if installed_image is not None:
        # Exclusive destination; never mutate a supplied image or running disk.
        with installed_image.open("xb") as output, disk.open("rb") as source:
            shutil.copyfileobj(source, output)
            output.flush()
            os.fsync(output.fileno())
    full = root / "full.img"
    shutil.copyfile(disk, full)
    guest = boot(full)
    try:
        contains(guest.command(
            "python -c exec(\"for i in range(32):\\n try: open('/data/f'+str(i),'w').close()\\n"
            " except OSError: print('full'); break\")"), "full\n")
        rejected(guest, "pkg install fresh", "full")
        contains(guest.command("pkg list"), "fresh 1.0.0 pending (not installed)")
        contains(guest.command("control stat /data/apps/fresh"), "not found")
        guest.halt()
    finally:
        close(guest)
    # Actual reboot, no network needed for list/run.
    guest = boot(disk)
    try:
        contains(guest.command("pkg list"), "fixture 1.0.0 installed")
        contains(guest.command("pkg run pending after-reboot"), "after-reboot\n")
        guest.halt()
    finally:
        close(guest)
    guest = boot(None)
    try:
        rejected(guest, "pkg update", "storage device unavailable")
        guest.halt()
    finally:
        close(guest)
    readonly = root / "readonly.img"
    shutil.copyfile(disk, readonly)
    guest = boot(readonly, ",readonly=on")
    try:
        rejected(guest, "pkg update", "read-only")
        rejected(guest, "pkg install fresh", "read-only")
        contains(guest.command("pkg run fixture read-only-run"), "read-only-run\n")
        guest.halt()
    finally:
        close(guest)
    failure = root / "io-error.img"
    shutil.copyfile(disk, failure)
    original = hashlib.sha256(failure.read_bytes()).digest()
    config = root / "io-error.conf"
    config.write_text('[inject-error]\nevent = "pwritev"\niotype = "write"\nerrno = "5"\n'
                      'sector = "0"\nimmediately = "on"\n')
    guest = boot(f"blkdebug:{config}:{failure}", ",werror=report")
    try:
        rejected(guest, "pkg install fresh", "storage I/O failed")
        rejected(guest, "pkg list", "storage I/O failed")
        guest.halt()
    finally:
        close(guest)
    assert hashlib.sha256(failure.read_bytes()).digest() == original
    corrupt = root / "corrupt.img"
    shutil.copyfile(disk, corrupt)
    with corrupt.open("r+b") as output:
        output.write(b"!")
    guest = boot(corrupt)
    try:
        rejected(guest, "pkg update", "corrupt")
        guest.halt()
    finally:
        close(guest)
    guest = boot(disk)
    try:
        # Invalid metadata refuses unsigned reset or a false installed listing.
        guest.command("echo corrupt >> /data/apps/.state")
        rejected(guest, "pkg list", "State")
        rejected(guest, "pkg install fresh", "State")
        guest.halt()
    finally:
        close(guest)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--apps-dir", type=Path, help="directory with the 11 original app ELFs")
    parser.add_argument("--installed-image", type=Path, help="NEW disposable all-apps installed image")
    args = parser.parse_args()
    if bool(args.apps_dir) != bool(args.installed_image):
        parser.error("--apps-dir and --installed-image must be supplied together")
    if args.installed_image is not None and args.installed_image.exists():
        parser.error("--installed-image must be a NEW path")
    LOG.write_bytes(b"")
    tls.FIXTURES = ROOT / "build/pkg-tls-fixtures"
    tls.certificates()
    server = Server()
    try:
        with tempfile.TemporaryDirectory(prefix="pkg-test-", dir=ROOT / "build") as directory:
            root = Path(directory)
            publisher.init(type("Args", (), dict(directory=root / "private"))())
            key = root / "private/publisher.pem"
            public = root / "private/publisher.der"
            build_iso(server, public)
            binary = ROOT / "target/x86_64-unknown-none/release/echo"
            copied = root / "fixture.elf"
            shutil.copyfile(binary, copied)
            command("x86_64-linux-gnu-strip", "--strip-debug", "--strip-unneeded", copied)
            payload = copied.read_bytes()
            publisher.elf(payload)
            packages = []
            for name in ["fixture", "fresh", "pending", "collision", "badelf"]:
                data = bytes(len(payload)) if name == "badelf" else payload
                path = f"{name}-1.0.0.elf"
                server.files[path] = data
                packages.append(dict(name=name, version="1.0.0", path=path, size=len(data),
                                     sha256=hashlib.sha256(data).hexdigest()))
            apps = []
            if args.apps_dir is not None:
                for name, binary in [
                    ("edit", "edit"), ("calc", "calc"), ("less", "less"),
                    ("sysmon", "sysmon"), ("httpd", "httpd"), ("json", "json"),
                    ("notes", "notes"), ("mdview", "mdview"), ("2048", "game2048"),
                    ("tetris", "tetris"), ("sudoku", "sudoku"),
                ]:
                    destination = root / f"{name}.elf"
                    original = (args.apps_dir / binary).read_bytes()
                    destination.write_bytes(original)
                    command("x86_64-linux-gnu-strip", "--strip-debug", "--strip-unneeded", destination)
                    data = destination.read_bytes()
                    publisher.elf(data)
                    assert len(data) <= publisher.MAX_ARTIFACT
                    assert (args.apps_dir / binary).read_bytes() == original
                    path = f"{name}-1.0.0.elf"
                    server.files[path] = data
                    packages.append(dict(name=name, version="1.0.0", path=path, size=len(data),
                                         sha256=hashlib.sha256(data).hexdigest()))
                    apps.append(name)
            catalog = dict(format=1, arch="x86_64", abi=1, serial=100,
                           expires=int(time.time()) + 86400, packages=packages)
            sign(server, catalog, key, root)
            checks(server, root, key, catalog, apps, args.installed_image)
        print("PASS: real HTTPS signed update/search/install/list/run/reboot, strict trust/schema/"
              "digest/size/ELF/path/framing, lock competition, interrupted pending retry, "
              "permissions/RO/quota/injected-I/O/corrupt-disk errors and repeated page/process reclamation")
    finally:
        server.close()


if __name__ == "__main__":
    main()
