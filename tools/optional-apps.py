#!/usr/bin/env python3
"""Exercise optional native ELF apps through the actual loader on private disks."""
import argparse
import contextlib
import hashlib
import http.client
from pathlib import Path
import runpy
import re
import shutil
import socket
import subprocess
import sys
import tempfile
import time

sys.dont_write_bytecode = True
from smoke import Minik, ROOT, contains, free_pages

PROVISION = runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"]
UPGRADE = runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"]
RESTORE = "\x1b[0m\x1b[?25h\x1b[?1049l"
EDIT = "Ctrl-D delete"
PAGER = "/ search n next | q quit"
NOTES = "q/Ctrl-C quit | arrows"
GAMES = {
    "2048": "Arrows/WASD move | r restart | q/Ctrl-C quit",
    "sudoku": "Bold: given | red: conflict | q/Ctrl-C quit",
    "tetris": "600ms gravity, no wall kicks",
}
TEST_ISO = None


def send(guest, data):
    guest.process.stdin.write(data)
    guest.process.stdin.flush()


def start(guest, command, marker):
    send(guest, command.encode() + b"\r")
    output = guest.until(marker)
    contains(output, "\x1b[?1049h")
    assert "panic" not in output.lower(), output
    return output


def key(guest, data, marker):
    send(guest, data)
    return guest.until(marker, timeout=5)


def quit_app(guest, data=b"q"):
    output = key(guest, data, "minik> ")
    contains(output, RESTORE)
    assert "panic" not in output.lower(), output
    return output


@contextlib.contextmanager
def boot(disk, port=None, options=""):
    guest = Minik(
        disk=disk, disk_options=options, network=port is not None,
        iso=TEST_ISO,
        capture="optional-apps.pcap",
        netdev=f"user,id=net0,hostfwd=tcp:127.0.0.1:{port}-10.0.2.15:8080",
    )
    try:
        guest.until("minik> ")
        yield guest
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        guest.close()
        with (ROOT / "build/optional-apps-test.log").open("ab") as log:
            log.write(guest.transcript)


def fixtures(directory):
    contents = {
        "edit.txt": b"alpha\nbeta\n",
        "pager.txt": b"".join(f"line-{i:02d}\n".encode() for i in range(45)),
        "document.md": b"# Title\n- [site](https://example.test/)\n```\n# literal\n```\n\x1b[2J\n",
        "value.json": b'{"a":[1e+300,"\\uD83D\\uDE00",9007199254740993],"b":true}',
        "bad.json": b'{"a":1,"\\u0061":2}',
        "oversize": b"x" * 8193,
        "full.txt": b"x" * 8192,
        "index.html": b"<h1>Minik optional native HTTP</h1>\n",
    }
    result = []
    for name, body in contents.items():
        host = directory / name
        host.write_bytes(body)
        result.append(f"/data/fixtures/{name}={host}")
    return result


def provision(directory, source=None, published=False):
    additions = fixtures(directory)
    if source is None:
        # Format only a new explicitly provisioned disk in a real guest.
        source = directory / "empty.img"
        PROVISION(source)
        with boot(source) as guest:
            guest.halt()
        objcopy = shutil.which("x86_64-linux-gnu-objcopy") or shutil.which("objcopy")
        if not objcopy:
            raise RuntimeError("the existing toolchain objcopy is required")
        for line in (ROOT / "apps/manifest.tsv").read_text().splitlines():
            if line.startswith("#") or not line:
                continue
            name, binary = line.split()
            original = (
                ROOT / "docs/pkg" / f"{name}-0.1.0.elf" if published
                else ROOT / "target/x86_64-unknown-none/release" / binary
            )
            before = hashlib.sha256(original.read_bytes()).digest()
            staged = directory / f"{binary}.elf"
            if published:
                shutil.copyfile(original, staged)
                assert staged.read_bytes() == original.read_bytes()
            else:
                subprocess.run([objcopy, "--strip-all", original, staged], check=True)
            assert before == hashlib.sha256(original.read_bytes()).digest()
            assert staged.stat().st_size < 256 * 1024
            additions.append(f"/data/apps/{name}={staged}")
    target = directory / "apps.img"
    UPGRADE(source, target, additions=additions)
    return target


def applications(guest, run):
    baseline = free_pages(guest.command("mem"))
    assert "42\n" in guest.command(run("calc", "6*7"))
    contains(guest.command(run("calc", "-(2+3)*4+19/3%4")), "-18\n")
    contains(guest.command(run("calc", "-9223372036854775808")), "-9223372036854775808\n")
    for expression, error in [("1/0", "DivideByZero"), ("9223372036854775807+1", "Overflow"),
                              ("2.5", "UnsupportedNumber"), ("2**4", "Syntax")]:
        contains(guest.command(run("calc", expression)), error)
    contains(guest.command(run("json", "/data/fixtures/value.json .a.2")), "9007199254740993\n")
    pretty = guest.command(run("json", "/data/fixtures/value.json"))
    contains(pretty, "1e+300")
    contains(pretty, r'"\uD83D\uDE00"')
    contains(guest.command(run("json", "/data/fixtures/bad.json")), "DuplicateKey")
    contains(guest.command(run("json", "/data/fixtures/value.json .a.9")), "index out of range")
    contains(guest.command(run("json", "/data/fixtures/value.json --check")), "valid JSON")
    md = guest.command(run("mdview", "/data/fixtures/document.md"))
    contains(md, "Title\n  * site <https://example.test/>")
    contains(md, "# literal")
    contains(md, "\\x1b[2J")
    assert "\x1b" not in md
    contains(guest.command(run("sysmon", "--once")), "no per-process CPU/RSS ABI")
    for app in ("json", "mdview", "less", "edit"):
        output = guest.command(run(app, "/data/fixtures/oversize"))
        contains(output, "exceeds 8192-byte")
        assert "\x1b" not in output

    # Console guards run before ANSI output, never hanging a pipeline.
    guest.command("touch /tmp/app-output")
    for app, args in [("edit", "/data/fixtures/edit.txt"), ("less", "/data/fixtures/edit.txt"),
                      ("notes", ""), ("sysmon", ""), ("2048", ""), ("tetris", ""), ("sudoku", "")]:
        for suffix in ("| cat", "> /tmp/app-output", "< /etc/motd"):
            output = guest.command(run(app, args) + " " + suffix)
            contains(output, "requires console")
            assert "\x1b" not in output
    contains(guest.command("cat /tmp/app-output"), "minik> ")

    start(guest, run("edit", "/data/fixtures/edit.txt"), EDIT)
    for byte in b"Z":
        key(guest, bytes([byte]), EDIT)
    contains(key(guest, b"\x13", EDIT), "Saved")
    quit_app(guest, b"\x11")
    contains(guest.command("cat /data/fixtures/edit.txt"), "Zalpha\nbeta\n")
    start(guest, run("edit", "/data/edit-new"), EDIT)
    for data in (b"a", b"b", b"c", b"\x1b[D", b"X", b"\x7f", b"\x04", b"\r", b"z",
                 b"\x1b[A", b"Y", b"\x01\x01", b"p"):
        key(guest, data, EDIT)
    contains(key(guest, b"\xc3", EDIT), "non-ASCII input rejected")
    key(guest, b"\x13", EDIT)
    quit_app(guest, b"\x11")
    contains(guest.command("cat /data/edit-new"), "paYb\nzminik> ")
    contains(guest.command(run("edit", "/data/fixtures/document.md")), "original file unchanged")
    contains(guest.command(run("notes", "/data/fixtures/value.json")), "invalid notes file")
    start(guest, run("edit", "/data/fixtures/edit.txt"), EDIT)
    key(guest, b"X", EDIT)
    contains(key(guest, b"\x11", EDIT), "UNSAVED")
    # A non-quit key cancels discard confirmation.
    key(guest, b"\x1b[C", EDIT)
    contains(key(guest, b"\x03", EDIT), "UNSAVED")
    quit_app(guest, b"\x1b[\x03")
    assert "XZalpha" not in guest.command("cat /data/fixtures/edit.txt")

    start(guest, run("edit", "/data/fixtures/full.txt"), EDIT)
    contains(key(guest, b"a", EDIT), "FULL: 8192-byte limit")
    quit_app(guest, b"\x11")
    contains(guest.command("wc -c /data/fixtures/full.txt"), "8192")

    # Backend capacity failure must not truncate an existing RAMFS file.
    guest.command("write /tmp/capacity original")
    start(guest, run("edit", "/data/fixtures/full.txt"), EDIT)
    # The buffer remains within its app capacity; a separate RAMFS fixture is
    # built using the guest Python runtime to exercise save preflight below.
    quit_app(guest, b"\x11")
    guest.command("python -c open('/tmp/capacity','w').write('a'*4096)")
    start(guest, run("edit", "/tmp/capacity"), EDIT)
    key(guest, b"b", EDIT)
    contains(key(guest, b"\x13", EDIT), "backend capacity")
    contains(key(guest, b"\x11", EDIT), "UNSAVED")
    quit_app(guest, b"\x11")
    contains(guest.command("wc -c /tmp/capacity"), "4096")

    start(guest, run("less", "/data/fixtures/pager.txt"), PAGER)
    contains(key(guest, b" ", PAGER), "line-19")
    send(guest, b"/")
    guest.until("Search (ASCII, Ctrl-C cancel): ")
    contains(key(guest, b"line-42\r", PAGER), "Match (n for next; wraps)")
    contains(key(guest, b"n", PAGER), "line-42")
    quit_app(guest, b"\x1b[q")
    output = start(guest, run("less", "/data/fixtures/document.md"), PAGER)
    contains(output, "\\x1b[2J")
    quit_app(guest)

    start(guest, run("notes"), NOTES)
    send(guest, b"a")
    guest.until("New task (1-160 ASCII; Ctrl-C cancel): ")
    key(guest, b"native persistent task\r", NOTES)
    key(guest, b" ", NOTES)
    contains(key(guest, b"\x13", NOTES), "Saved")
    quit_app(guest)
    contains(guest.command("cat /data/notes.db"), "[x] native persistent task")
    contains(start(guest, run("notes"), NOTES), "[x] native persistent task")
    quit_app(guest)

    # Read permission is present, write permission absent for a non-root identity.
    guest.command("control chmod 444 /data/fixtures/edit.txt")
    command = "control run 1000 1000 0 " + run("edit", "/data/fixtures/edit.txt")
    start(guest, command, EDIT)
    key(guest, b"x", EDIT)
    contains(key(guest, b"\x13", EDIT), "permission denied")
    contains(key(guest, b"\x11", EDIT), "UNSAVED")
    quit_app(guest, b"\x11")
    guest.command("control chmod 755 /data/fixtures/edit.txt")
    start(guest, "control run 1000 1000 0 " + run("notes"), NOTES)
    key(guest, b" ", NOTES)
    contains(key(guest, b"\x13", NOTES), "permission denied")
    contains(key(guest, b"q", NOTES), "UNSAVED")
    quit_app(guest)

    for app, footer in GAMES.items():
        for _ in range(3):
            output = start(guest, run(app), footer)
            contains(output, f"MINIK {app.upper()}")
            if app == "2048":
                key(guest, b"\x1b[D", footer)
                contains(key(guest, b"r", footer), "Score: 0")
            elif app == "sudoku":
                contains(key(guest, b"1", footer), "Given cells are protected")
                key(guest, b"d", footer)
                key(guest, b"d", footer)
                contains(key(guest, b"5", footer), "Conflict")
                key(guest, b"0", footer)
                key(guest, b"r", footer)
            else:
                def highest(frame):
                    rows = re.findall(r"\|([ \[\]]{20})\|", frame)
                    assert len(rows) == 18, frame
                    return next(i for i, row in enumerate(rows) if "[" in row)
                falling = guest.until(footer, timeout=3)
                assert highest(falling) == highest(output) + 1
                paused = key(guest, b"p", footer)
                contains(paused, "Paused")
                time.sleep(0.7)
                still = key(guest, b"\x1b[A", footer)
                assert highest(still) == highest(paused)
                key(guest, b"p", footer)
                key(guest, b"\x1b[A", footer)
                key(guest, b"r", footer)
                key(guest, b" ", footer)
            quit_app(guest, b"\x1b[\x03")
            assert free_pages(guest.command("mem")) == baseline, f"{app} resource leak"
    start(guest, run("sysmon"), "1 second interval")
    key(guest, b" ", "1 second interval")
    quit_app(guest, b"\x03")
    assert free_pages(guest.command("mem")) == baseline


def http_cases(guest, run, port):
    baseline = free_pages(guest.command("mem"))
    send(guest, (run("httpd", "/data/fixtures 8080") + "\r").encode())
    guest.until("plain HTTP, read-only, sequential)")
    for method in ("GET", "HEAD"):
        client = http.client.HTTPConnection("127.0.0.1", port, timeout=8)
        client.request(method, "/")
        response = client.getresponse()
        body = response.read()
        assert response.status == 200
        expected = b"<h1>Minik optional native HTTP</h1>\n"
        assert int(response.getheader("Content-Length")) == len(expected)
        assert body == (expected if method == "GET" else b"")
        client.close()
    client = http.client.HTTPConnection("127.0.0.1", port, timeout=8)
    client.request("GET", "/full.txt")
    response = client.getresponse()
    assert response.status == 200 and response.read() == b"x" * 8192
    client.close()
    cases = [
        (b"GET /../notes.db HTTP/1.1\r\nHost: test\r\n\r\n", 403),
        (b"GET /%2e%2e/notes.db HTTP/1.1\r\nHost: test\r\n\r\n", 403),
        (b"GET /%2fetc/motd HTTP/1.1\r\nHost: test\r\n\r\n", 403),
        (b"GET /%00 HTTP/1.1\r\nHost: test\r\n\r\n", 403),
        (b"GET /%252e%252e/notes.db HTTP/1.1\r\nHost: test\r\n\r\n", 403),
        (b"GET /" + b"x" * 140 + b" HTTP/1.1\r\nHost: test\r\n\r\n", 414),
        (b"GET /%zz HTTP/1.1\r\nHost: test\r\n\r\n", 400),
        (b"GET /missing HTTP/1.1\r\nHost: test\r\n\r\n", 404),
        (b"POST / HTTP/1.1\r\nHost: test\r\n\r\n", 405),
        (b"GET / HTTP/1.1\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked\r\n\r\n", 400),
        (b"GET / HTTP/1.1\r\nHost: a\r\nX: " + b"a" * 2100 + b"\r\n\r\n", 431),
    ]
    for request, status in cases:
        with socket.create_connection(("127.0.0.1", port), timeout=8) as client:
            client.settimeout(8)
            client.sendall(request)
            reply = http.client.HTTPResponse(client)
            reply.begin()
            assert reply.status == status, (request[:80], reply.status)
            assert reply.read()
    with socket.create_connection(("127.0.0.1", port), timeout=8) as client:
        client.settimeout(8)
        client.sendall(b"GET / HTTP/1.1\r\n")
        reply = http.client.HTTPResponse(client)
        reply.begin()
        assert reply.status == 408 and reply.read()
    send(guest, b"\x03")
    guest.until("minik> ")
    assert free_pages(guest.command("mem")) == baseline, "HTTP descriptor/page leak"


def main():
    global TEST_ISO
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--pkg-image", type=Path,
                        help="read-only SOURCE image with all eleven packages installed; tests use a new copy")
    parser.add_argument("--install-packages", action="store_true",
                        help="first install all eleven packages over signed test HTTPS into a new private image")
    parser.add_argument("--published-apps", action="store_true",
                        help="copy unchanged published 0.1.0 ELFs into a private image to test old installed apps")
    parser.add_argument("--apps-dir", type=Path,
                        default=ROOT / "target/x86_64-unknown-none/release",
                        help="original debug ELF directory for --install-packages")
    parser.add_argument("--iso", type=Path, help="override guest ISO (pkg mode defaults to build/pkg-test.iso)")
    args = parser.parse_args()
    if sum(bool(mode) for mode in (args.pkg_image, args.install_packages, args.published_apps)) > 1:
        parser.error("--pkg-image, --install-packages and --published-apps are mutually exclusive")
    TEST_ISO = args.iso or (ROOT / "build/pkg-test.iso" if args.pkg_image or args.install_packages else None)
    (ROOT / "build/optional-apps-test.log").write_bytes(b"")
    with tempfile.TemporaryDirectory(prefix="optional-apps-", dir=ROOT / "build") as temp:
        directory = Path(temp)
        installed = args.pkg_image
        if args.install_packages:
            installed = directory / "installed.img"
            subprocess.run([sys.executable, ROOT / "tools/packages.py",
                            "--apps-dir", args.apps_dir, "--installed-image", installed], check=True)
        original = hashlib.sha256(installed.read_bytes()).digest() if installed else None
        image = provision(directory, installed, args.published_apps)
        run = lambda name, arguments="": (
            (f"pkg run {name}" if installed else f"/data/apps/{name}")
            + (f" {arguments}" if arguments else "")
        )
        with socket.socket() as reserve:
            reserve.bind(("127.0.0.1", 0))
            port = reserve.getsockname()[1]
        with boot(image, port) as guest:
            applications(guest, run)
            http_cases(guest, run, port)
            guest.halt()
        # A real reboot reads the task data, not a process-local copy.
        with boot(image, options=",readonly=on") as guest:
            contains(start(guest, run("notes"), NOTES), "native persistent task")
            key(guest, b" ", NOTES)
            contains(key(guest, b"\x13", NOTES), "read-only")
            contains(key(guest, b"q", NOTES), "UNSAVED")
            quit_app(guest)
            start(guest, run("edit", "/data/fixtures/edit.txt"), EDIT)
            key(guest, b"x", EDIT)
            contains(key(guest, b"\x13", EDIT), "read-only")
            contains(key(guest, b"\x11", EDIT), "UNSAVED")
            quit_app(guest, b"\x11")
            guest.halt()
        # Genuine device-write rejection after apps load must preserve both
        # modified buffers, never report saved, and leave the source intact.
        for app, path, footer, modify, quitting in (
            ("edit", "/data/fixtures/edit.txt", EDIT, b"x", b"\x11"),
            ("notes", "", NOTES, b" ", b"q"),
        ):
            failure = directory / f"io-{app}.img"
            shutil.copyfile(image, failure)
            before = hashlib.sha256(failure.read_bytes()).digest()
            config = directory / f"io-{app}.conf"
            config.write_text('[inject-error]\nevent = "pwritev"\niotype = "write"\n'
                              'errno = "5"\nsector = "0"\nimmediately = "on"\n')
            with boot(f"blkdebug:{config}:{failure}", options=",werror=report") as guest:
                start(guest, run(app, path), footer)
                key(guest, modify, footer)
                output = key(guest, b"\x13", footer)
                contains(output, "storage I/O failed")
                contains(output, "MODIFIED")
                assert "Saved" not in output
                contains(key(guest, quitting, footer), "UNSAVED")
                quit_app(guest, quitting)
                guest.halt()
            assert before == hashlib.sha256(failure.read_bytes()).digest()
        # Full node table must preserve both writing applications' buffers.
        with boot(image) as guest:
            for n in range(32):
                guest.command(f"touch /data/fill{n}")
            start(guest, run("notes", "/data/unavailable.db"), NOTES)
            send(guest, b"a")
            guest.until("New task (1-160 ASCII; Ctrl-C cancel): ")
            key(guest, b"retained after full disk\r", NOTES)
            contains(key(guest, b"\x13", NOTES), "full")
            contains(key(guest, b"q", NOTES), "UNSAVED")
            quit_app(guest)
            start(guest, run("edit", "/data/unavailable.txt"), EDIT)
            key(guest, b"x", EDIT)
            contains(key(guest, b"\x13", EDIT), "full")
            contains(key(guest, b"\x11", EDIT), "UNSAVED")
            quit_app(guest, b"\x11")
            guest.halt()
        if installed:
            assert original == hashlib.sha256(installed.read_bytes()).digest(), "source image changed"
    print("optional-apps: eleven actual native disk ELFs, TUI/file safety, reboot, HTTP and resources OK")


if __name__ == "__main__":
    main()
