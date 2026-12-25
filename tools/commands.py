#!/usr/bin/env python3
"""Exercise HTTP, text commands, and the ANSI explorer in the real guest."""

import re
import socket
import socketserver
import sys
import threading

from network import Fixtures, default_dns_fixture
from smoke import Minik, contains, free_pages, ROOT, USER_ELFS


LINES = b"Alpha one\nbeta TWO\nGamma three\nlast"
PAGE = (b'<!doctype html><html><head><title>PRIVATE_HEAD</title>'
        b'<style>PRIVATE_STYLE</style></head><body><h1>Minik web</h1>'
        b'<p>Hello &amp; welcome &#33;</p><script>PRIVATE_SCRIPT <b>ignore</b></script>'
        b'<a href="/length?x=1&amp;y=2" title="a > b">Next page</a>'
        b'<a >No target</a><!-- PRIVATE_COMMENT --><p>Control: &#27;[2J</p></body></html>')

LONG_TARGET = b"/length?long=" + b"x" * 400 + b"&end=preserved"
BROWSER = (b'<p>Browser fixture</p><a href="next?relative=yes">Relative destination</a>'
           b'<a href="' + LONG_TARGET + b'">Long destination</a>'
           b'<a href="/bad">Failed fetch</a>'
           b'<a href="javascript:alert(1)">Not selectable JS</a>'
           b'<a href="mailto:test@example.com">Not selectable mail</a>'
           b'<a href="/bad&#27;[2J">Not selectable control</a>'
           b'<a href="/bad\x1b[2J">Not selectable raw control</a>'
           b'<p>Unsafe label: &#27;[2J</p>'
           + b"".join(f"<p>Scroll row {i:02}</p>".encode() for i in range(60)))


def response(body, code=b"200 OK", extra=b""):
    return (b"HTTP/1.1 " + code + b"\r\nContent-Length: " + str(len(body)).encode()
            + b"\r\n" + extra + b"\r\n" + body)


class Dns(Fixtures):
    @staticmethod
    def dns_reply(query, tcp=False):
        return Fixtures.dns_reply(query, tcp).replace(bytes([10, 0, 2, 15]), bytes([10, 0, 2, 2]))


class Http(socketserver.ThreadingTCPServer):
    allow_reuse_address = True
    daemon_threads = True

    def __init__(self):
        self.errors = []
        self.requests = []
        super().__init__(("127.0.0.1", 0), Handler)

    def handle_error(self, request, client_address):
        self.errors.append(sys.exc_info()[1])


class Handler(socketserver.BaseRequestHandler):
    def handle(self):
        self.request.settimeout(10)
        request = bytearray()
        while b"\r\n\r\n" not in request:
            data = self.request.recv(1024)
            assert data, "truncated guest request"
            request.extend(data)
            assert len(request) <= 4096
        line, rest = bytes(request).split(b"\r\n", 1)
        method, target, version = line.split(b" ")
        assert method == b"GET" and version == b"HTTP/1.1", line
        assert b"Connection: close\r\n" in rest, rest
        assert b"Accept-Encoding: identity\r\n" in rest, rest
        assert b"#" not in target, line
        assert f":{self.server.server_address[1]}\r\n".encode() in rest, rest
        self.server.requests.append((target, bytes(request)))
        path = target.split(b"?", 1)[0]
        port = str(self.server.server_address[1]).encode()
        routes = {
            b"/length": response(b"hello from HTTP\n"),
            b"/html": response(PAGE, extra=b"Content-Type: text/html\r\n"),
            b"/browser": response(b"", b"302 Found", b"Location: /dir/browser\r\n"),
            b"/dir/browser": response(BROWSER),
            b"/dir/next": response(b"Relative success"),
            b"/browser-limit": response(b"<p>line</p>" * 1100 + b'<a href="/length">omitted</a>'),
            b"/browser-links": response(b'<a href="/length">link</a>' * 70),
            b"/browser-cycle": response(b'<a href="/browser-cycle">Again</a>'),
            b"/plain": response(b"plain &amp; simple"),
            b"/lines": response(LINES),
            b"/trailing": response(LINES + b"\n"),
            b"/many": response(b"\n".join(f"row {i:02}".encode() for i in range(30))),
            b"/empty": response(b""),
            b"/exact-file": response(b"a" * 4096),
            b"/large-file": response(b"b" * 4097),
            b"/limit": response(b"z" * 32768),
            b"/over-limit": response(b"z" * 262145),
            b"/binary": response(b"before\x1b[2J\x00\xffafter"),
            b"/close": b"HTTP/1.0 200 OK\r\n\r\nEOF body",
            b"/keep": response(b"length without EOF"),
            b"/interim": b"HTTP/1.1 103 Early Hints\r\nLink: /html\r\n\r\n" + response(b"final response"),
            b"/no-content": response(b"", b"204 No Content"),
            b"/status": response(b"missing page", b"404 Not Found"),
            b"/redirect": response(b"", b"302 Found", b"Location: /html\r\n"),
            b"/dir/start": response(b"", b"307 Temporary Redirect", b"Location: ../length?from=relative\r\n"),
            b"/absolute": response(b"", b"301 Moved", b"Location: http://minik.test:" + port + b"/length\r\n"),
            b"/loop": response(b"", b"302 Found", b"Location: /loop\r\n"),
            b"/https": response(b"", b"302 Found", b"Location: https://minik.test:1/\r\n"),
            b"/bad": b"NOT HTTP\r\n\r\n",
            b"/duplicate": b"HTTP/1.1 200 OK\r\nContent-Length: 1\r\nContent-Length: 1\r\n\r\nx",
            b"/conflict": b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n0\r\n\r\n",
            b"/gzip": b"HTTP/1.1 200 OK\r\nContent-Encoding: gzip\r\n\r\nnot gzip",
            b"/short": b"HTTP/1.1 200 OK\r\nContent-Length: 20\r\n\r\nshort",
            b"/big-head": b"HTTP/1.1 200 OK\r\nX-Large: " + b"a" * 4096 + b"\r\n\r\n",
            b"/bad-chunk": b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\nxyz\r\n",
            b"/short-chunk": b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n5\r\nab",
            b"/trailer": b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n0\r\nContent-Length: 0\r\n\r\n",
        }
        if path == b"/chunked":
            payload = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n"
            for chunk in (b"chunked ", b"body\n", b"complete"):
                payload += f"{len(chunk):x};test=yes\r\n".encode() + chunk + b"\r\n"
            payload += b"0\r\nX-Test: yes\r\n\r\n"
        elif path == b"/query" and target != b"/query?new=yes":
            payload = response(b"", b"302 Found", b"Location: ?new=yes\r\n")
        elif path == b"/query":
            payload = response(b"query redirect")
        else:
            assert path in routes, target
            payload = routes[path]
        try:
            # Deliberately split status, header delimiters, and chunk metadata.
            for start in range(0, len(payload), 31):
                self.request.sendall(payload[start:start + 31])
            if path != b"/keep":
                self.request.shutdown(socket.SHUT_WR)
            while self.request.recv(1024):
                pass
        except (BrokenPipeError, ConnectionResetError):
            # Bounded/error responses and redirects may be closed before EOF.
            pass


def send(guest, data):
    guest.process.stdin.write(data)
    guest.process.stdin.flush()


def frame(guest):
    output = guest.until("no automatic refresh or resize")
    assert "MINIK EXPLORER" in output and "user panic:" not in output, output
    return output


def browser_frame(guest):
    output = guest.until("no JS/forms/login")
    contains(output, "MINIK BROWSER")
    assert "user panic:" not in output, output
    return output


def browser_tui(guest, base):
    send(guest, f"browse {base}/browser\r".encode())
    output = browser_frame(guest)
    contains(output, "\x1b[?1049h\x1b[?25l")
    contains(output, "/dir/browser")
    contains(output, "Link 1/3")
    assert "\x1b[2J" not in output.split("MINIK BROWSER", 1)[1], output
    send(guest, b"\r")
    contains(browser_frame(guest), "Relative success")
    for _ in range(12):
        send(guest, b"\x1b[D")
        contains(browser_frame(guest), "/dir/browser")
        send(guest, b"\r")
        contains(browser_frame(guest), "Relative success")
    send(guest, b"b")
    browser_frame(guest)
    send(guest, b"\x1b[B")
    contains(browser_frame(guest), "Link 2/3")
    send(guest, b"\r")
    contains(browser_frame(guest), "hello from HTTP")
    send(guest, b"\x7f")
    contains(browser_frame(guest), "Link 2/3")
    send(guest, b"\x1b[B")
    contains(browser_frame(guest), "Link 3/3")
    send(guest, b"\r")
    output = browser_frame(guest)
    contains(output, "Error: malformed")
    contains(output, "/dir/browser")
    send(guest, b"\x1b[6~")
    output = browser_frame(guest)
    contains(output, "Scroll row")
    assert "Lines 1-" not in output, output
    send(guest, b"\x1b[5~")
    browser_frame(guest)
    send(guest, b"\x1b[A")
    contains(browser_frame(guest), "Link 2/3")
    send(guest, b"d")
    contains(browser_frame(guest), "Lines 2-")
    send(guest, b"u")
    contains(browser_frame(guest), "Lines 1-")
    send(guest, b"\x1b[")
    send(guest, b"q")
    contains(guest.until("minik> "), "\x1b[0m\x1b[?25h\x1b[?1049l")
    for path in ("/empty", "/browser-limit", "/browser-links"):
        send(guest, f"browse {base}{path}\r".encode())
        output = browser_frame(guest)
        if path == "/empty":
            contains(output, "No supported links")
        else:
            contains(output, "TRUNCATED")
            contains(output, "Link 1/64" if path == "/browser-links" else "/1024")
        send(guest, b"\x1bO\x03")
        contains(guest.until("minik> "), "\x1b[0m\x1b[?25h\x1b[?1049l")
    send(guest, f"browse {base}/browser-cycle\r".encode())
    browser_frame(guest)
    for _ in range(16):
        send(guest, b"\r")
        browser_frame(guest)
    send(guest, b"\r")
    contains(browser_frame(guest), "History limit (16)")
    send(guest, b"b")
    contains(browser_frame(guest), "History 15/16")
    for _ in range(12):
        send(guest, b"r")
        contains(browser_frame(guest), "History 15/16")
    send(guest, b"q")
    guest.until("minik> ")
    send(guest, f"browse {base}/status\r".encode())
    contains(browser_frame(guest), "HTTP error 404")
    send(guest, b"q")
    output = guest.until("minik> ")
    contains(output, "\x1b[0m\x1b[?25h\x1b[?1049l")
    contains(output, "browse: HTTP status 404")
    contains(output, "sh: exit status 22")


def ramfs_nodes(guest):
    count = 1  # The root itself is not a directory entry.
    pending = ["/"]
    while pending:
        path = pending.pop()
        for line in guest.command(f"ls {path}").splitlines():
            match = re.fullmatch(r"(\S+)  \d+", line)
            if not match:
                continue
            name = match[1]
            count += 1
            child = path.rstrip("/") + "/" + name.rstrip("/")
            if name.endswith("/") and child != "/data":
                pending.append(child)
    return count


def tui(guest, base):
    files = min(20, 64 - ramfs_nodes(guest) - 1)
    assert files > 16, f"explorer scroll fixture needs more than 16 files; available={files}"
    assert guest.command("mkdir /tmp/ui") == "minik> "
    for i in range(files):
        assert guest.command(f"touch /tmp/ui/file{i:02}") == "minik> "
    nodes = ramfs_nodes(guest)
    assert nodes <= 64, f"explorer fixture overflowed RAMFS: {nodes}"
    print(f"Explorer fixture: {nodes}/64 RAMFS nodes; all {files} files created")
    contains(guest.command("explore /missing"), "not found")
    send(guest, b"explore /tmp/ui\r")
    output = frame(guest)
    contains(output, "\x1b[?1049h")
    contains(output, "Directory: /tmp/ui")
    contains(output, "q: quit")
    contains(output, "file15")
    send(guest, b"\x1b[6~")
    contains(frame(guest), f"file{files - 1:02}")
    send(guest, b"\x1b[A")
    contains(frame(guest), "\x1b[7mFILE")
    send(guest, b"\t")
    output = frame(guest)
    contains(output, "[Processes]")
    contains(output, "running")
    contains(output, "explore")
    send(guest, b"r")
    contains(frame(guest), "Process snapshot")
    send(guest, b"\t")
    contains(frame(guest), "Directory: /tmp/ui")
    send(guest, b"\x7f")
    contains(frame(guest), "Directory: /tmp")
    send(guest, b"q")
    output = guest.until("minik> ")
    contains(output, "\x1b[?25h\x1b[?1049l")
    send(guest, b"explore /tmp\r")
    frame(guest)
    # notes is the first file created in this guest, before the ui directory.
    send(guest, b"\r")
    output = frame(guest)
    contains(output, "Preview: /tmp/notes")
    contains(output, "Alpha one")
    contains(output, "beta TWO")
    send(guest, b"\x7f")
    contains(frame(guest), "Directory: /tmp")
    for _ in range(3):
        send(guest, b"j")
        frame(guest)
    send(guest, b"\r")
    contains(frame(guest), "Directory: /tmp/ui")
    send(guest, b"\x7f")
    contains(frame(guest), "Directory: /tmp")
    send(guest, b"\x1bq")
    contains(guest.until("minik> "), "\x1b[?1049l")
    guest.command(f"curl -o /tmp/notes {base}/many")
    send(guest, b"explore /tmp\r")
    frame(guest)
    send(guest, b"\r")
    contains(frame(guest), "row 00")
    send(guest, b"\x1b[6~")
    output = frame(guest)
    contains(output, "row 29")
    assert "row 00" not in output
    send(guest, b"\x1b[5~")
    contains(frame(guest), "row 00")
    send(guest, b"q")
    guest.until("minik> ")
    send(guest, b"explore /bin\r")
    frame(guest)
    send(guest, b"\r")
    contains(frame(guest), "first 4096 bytes; truncated")
    send(guest, b"q")
    guest.until("minik> ")
    send(guest, b"explore --processes\r")
    contains(frame(guest), "[Processes]")
    send(guest, b"\x03")
    contains(guest.until("minik> "), "\x1b[?1049l")


def text_commands(guest, base):
    contains(guest.command(f"curl -o /tmp/notes {base}/lines"), f"saved {len(LINES)} bytes")
    contains(guest.command("wc /tmp/notes"), f"3 7 {len(LINES)} /tmp/notes")
    contains(guest.command("wc -lw /tmp/notes"), "3 7 /tmp/notes")
    contains(guest.command("wc -c /tmp/notes"), f"{len(LINES)} /tmp/notes")
    assert guest.command("head -n 2 /tmp/notes") == "Alpha one\nbeta TWO\nminik> "
    assert guest.command("tail -n2 /tmp/notes") == "Gamma three\nlast\nminik> "
    for command in ("head", "tail"):
        assert guest.command(f"{command} -n 0 /tmp/notes") == "minik> "
        contains(guest.command(f"{command} -n 100 /tmp/notes"), LINES.decode())
        contains(guest.command(f"{command} -n nope /tmp/notes"), "usage:")
        contains(guest.command(f"{command} /missing"), "not found")
    assert guest.command("grep -ni TWO /tmp/notes") == "2:beta TWO\nminik> "
    assert guest.command("grep -iv A /tmp/notes") == "sh: exit status 1\nminik> "
    contains(guest.command("grep -- . /tmp/notes"), "sh: exit status 1")
    contains(guest.command("grep -n three /tmp/notes"), "3:Gamma three")
    contains(guest.command("grep -z x /tmp/notes"), "sh: exit status 2")
    contains(guest.command(f"curl -o /tmp/empty {base}/empty"), "saved 0 bytes")
    contains(guest.command("wc /tmp/empty"), "0 0 0 /tmp/empty")
    assert guest.command("tail /tmp/empty") == "minik> "
    contains(guest.command(f"curl -o /tmp/full {base}/exact-file"), "saved 4096 bytes")
    contains(guest.command("wc /tmp/full"), "0 1 4096")
    contains(guest.command("wc -c /bin/python"),
             f"{(USER_ELFS / 'python').stat().st_size} /bin/python")
    contains(guest.command(f"curl -o /tmp/notes {base}/large-file"), "4096-byte file limit")
    contains(guest.command("wc /tmp/notes"), f"3 7 {len(LINES)}")
    contains(guest.command(f"curl -o /tmp/full {base}/trailing"), "saved")
    assert guest.command("tail -n1 /tmp/full") == "last\nminik> "
    contains(guest.command(f"curl -i -o /tmp/full {base}/length"), "saved")
    contains(guest.command("head -n1 /tmp/full"), "HTTP/1.1 200 OK")
    output = guest.command("free")
    match = re.search(r"Mem:\s+(\d+)\s+(\d+)\s+(\d+)", output)
    assert match and int(match[1]) == int(match[2]) + int(match[3]), output
    assert all(int(value) % 4 == 0 for value in match.groups()), output
    contains(output, "no swap")


def main():
    http = Http()
    thread = threading.Thread(target=http.serve_forever, daemon=True)
    thread.start()
    dns = Dns()
    guest = Minik(capture="commands-test.pcap")
    base = f"http://10.0.2.2:{http.server_address[1]}"
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("control group"), "tasks=3/0 processes=3")
        with default_dns_fixture(dns):
            for path, expected in (("/length", "hello from HTTP"), ("/chunked", "chunked body\ncomplete"),
                                   ("/close", "EOF body"), ("/keep", "length without EOF"),
                                   ("/interim", "final response"), ("/dir/start", "hello from HTTP"),
                                   ("/query?old=yes", "query redirect"), ("/absolute", "hello from HTTP")):
                contains(guest.command(f"curl {base}{path}"), expected)
            contains(guest.command(f"curl -i {base}/length#fragment"), "Content-Length:")
            contains(guest.command(f"curl http://minik.test:{http.server_address[1]}/length"), "hello from HTTP")
            output = guest.command(f"browse --dump {base}/redirect")
            contains(output, "Hello & welcome !")
            contains(output, f"Next page [{base}/length?x=1&y=2]")
            contains(output, "No target")
            contains(output, r"Control: \x1b[2J")
            assert "PRIVATE_" not in output, output
            contains(guest.command(f"browse --dump {base}/plain"), "plain & simple")
            for command in (f"browse {base}/html | cat",
                            f"echo ignored | browse {base}/html",
                            f"browse --dump {base}/html"):
                output = guest.command(command)
                contains(output, "Hello & welcome !")
                assert "\x1b" not in output, output
            contains(guest.command(f"browse {base}/bad"), "sh: exit status 1")
            contains(guest.command(f"browse --dump {base}/status"), "sh: exit status 22")
            output = guest.command(f"browse --dump {base}/browser-limit")
            assert output.count("line\n") == 1100, "dump unexpectedly truncated"
            assert "\x1b" not in output and "TRUNCATED" not in output, output
            contains(guest.command(f"curl {base}/binary"), r"before\x1b[2J\x00\xffafter")
            contains(guest.command(f"curl {base}/status"), "sh: exit status 22")
            contains(guest.command(f"curl -i {base}/no-content"), "204 No Content")
            contains(guest.command(f"curl {base}/limit"), "z" * 32768)
            for path, error in (("/bad", "malformed"), ("/duplicate", "malformed"),
                                ("/conflict", "malformed"), ("/gzip", "encoding"),
                                ("/short", "truncated"), ("/big-head", "budget exceeded"),
                                ("/over-limit", "budget exceeded"), ("/bad-chunk", "malformed"),
                                ("/short-chunk", "truncated"), ("/trailer", "malformed"),
                                ("/loop", "too many HTTP redirects"), ("/https", "connection refused")):
                output = guest.command(f"curl {base}{path}")
                contains(output, error)
                contains(output, "sh: exit status 1")
            for url in ("http://user:pass@example.com/", "http://host:0/",
                        "http://[::1]/", "http://host:99999/", "ftp://example.com/"):
                contains(guest.command(f"curl {url}"), "sh: exit status 1")
            text_commands(guest, base)
            guest.command(f"browse {base}/plain > /tmp/notes")
            output = guest.command("cat /tmp/notes")
            contains(output, "plain & simple")
            assert "\x1b" not in output, output
            browser_tui(guest, base)
            assert any(target == LONG_TARGET for target, _ in http.requests), "long URL clipped"
            assert any(target == b"/dir/next?relative=yes" for target, _ in http.requests)
            assert free_pages(guest.command("mem")) == baseline, "command process pages leaked"
            contains(guest.command("control group"), "tasks=3/0 processes=3")
        guest.halt()
        guest.close()
        # All 20 explorer entries fit without retaining unrelated HTTP fixtures.
        guest = Minik(capture="explorer-test.pcap")
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("control group"), "tasks=3/0 processes=3")
        print(f"Explorer guest boot: {ramfs_nodes(guest)}/64 RAMFS nodes; mem free={baseline}")
        contains(guest.command(f"curl -o /tmp/notes {base}/lines"), f"saved {len(LINES)} bytes")
        tui(guest, base)
        assert free_pages(guest.command("mem")) == baseline, "explorer process pages leaked"
        contains(guest.command("control group"), "tasks=3/0 processes=3")
        guest.halt()
        assert not http.errors, http.errors
        print("PASS: HTTP framing/redirects/limits, HTML text, file tools, free, "
              "interactive browser navigation/limits/reuse/restoration and ANSI explorer")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        guest.close()
        http.shutdown()
        http.server_close()
        thread.join(timeout=5)
        dns.close()


if __name__ == "__main__":
    main()
