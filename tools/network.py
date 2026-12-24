#!/usr/bin/env python3
"""Verify Minik's real UDP, TCP, DNS, ownership, and retransmission behavior."""

from contextlib import contextmanager
from pathlib import Path
import socket
import struct
import sys
import threading

from smoke import Minik, ROOT, contains, free_pages


def exact(connection, count):
    data = bytearray()
    while len(data) < count:
        chunk = connection.recv(count - len(data))
        if not chunk:
            raise EOFError("fixture client disconnected")
        data.extend(chunk)
    return bytes(data)


class Fixtures:
    def __init__(self):
        self.stop = threading.Event()
        self.errors = []
        self.sockets = []
        self.threads = []
        self.dns_tcp_requests = 0
        self.dns = self.listen(socket.SOCK_DGRAM)
        self.dns_tcp = self.listen(socket.SOCK_STREAM, self.dns.getsockname()[1])
        self.udp = self.listen(socket.SOCK_DGRAM)
        self.tcp = self.listen(socket.SOCK_STREAM)
        self.bulk = self.listen(socket.SOCK_STREAM)
        for server, handler in [(self.dns, self.dns_udp), (self.udp, self.udp_echo),
                                (self.dns_tcp, self.tcp_dns), (self.tcp, self.tcp_echo),
                                (self.bulk, self.tcp_bulk)]:
            self.start(self.serve, server, handler)

    def listen(self, kind, port=0):
        server = socket.socket(socket.AF_INET, kind)
        server.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
        server.bind(("127.0.0.1", port))
        server.settimeout(0.1)
        if kind == socket.SOCK_STREAM:
            server.listen()
        self.sockets.append(server)
        return server

    def start(self, function, *args):
        thread = threading.Thread(target=self.guard, args=(function, *args), daemon=True)
        self.threads.append(thread)
        thread.start()

    def guard(self, function, *args):
        try:
            function(*args)
        except Exception as error:
            self.errors.append(error)

    def serve(self, server, handler):
        while not self.stop.is_set():
            try:
                if server.type == socket.SOCK_DGRAM:
                    data, peer = server.recvfrom(4096)
                    handler(server, data, peer)
                else:
                    connection, _ = server.accept()
                    connection.settimeout(10)
                    self.start(self.connection, handler, connection)
            except socket.timeout:
                continue

    @staticmethod
    def connection(handler, connection):
        with connection:
            handler(connection)

    @staticmethod
    def udp_echo(server, data, peer):
        server.sendto(data, peer)

    @staticmethod
    def tcp_echo(connection):
        data = connection.recv(4096)
        connection.sendall(b"echo:" + data)
        connection.shutdown(socket.SHUT_WR)
        while connection.recv(4096):
            pass

    @staticmethod
    def tcp_bulk(connection):
        count = struct.unpack("!I", exact(connection, 4))[0]
        assert count <= 4096
        data = exact(connection, count)
        for offset in range(0, len(data), 31):
            connection.sendall(data[offset:offset + 31])
        connection.shutdown(socket.SHUT_WR)
        while connection.recv(4096):
            pass

    @staticmethod
    def dns_reply(query, tcp=False):
        offset = 12
        labels = []
        while query[offset]:
            length = query[offset]
            labels.append(query[offset + 1:offset + 1 + length].decode().lower())
            offset += 1 + length
        question = query[12:offset + 5]
        name = ".".join(labels)
        flags = 0x8180
        count = 1
        answer = b"\xc0\x0c" + struct.pack("!HHIH", 1, 1, 60, 4) + bytes([10, 0, 2, 15])
        if name in ("truncated.test", "oversize.test", "tcp-eof.test") and not tcp:
            flags |= 0x200
            answer, count = b"", 0
        elif name == "missing.test":
            flags |= 3
            answer, count = b"", 0
        elif name == "servfail.test":
            flags |= 2
            answer, count = b"", 0
        elif name == "empty.test":
            answer, count = b"", 0
        elif name == "alias.test":
            target = b"\x06target\x04test\0"
            target_offset = 12 + len(question) + 12
            answer = b"\xc0\x0c" + struct.pack("!HHIH", 5, 1, 60, len(target)) + target
            answer += struct.pack("!H", 0xc000 | target_offset) + struct.pack("!HHIH", 1, 1, 60, 4) + bytes([10, 0, 2, 15])
            count = 2
        elif name in ("bad-pointer.test", "loop.test"):
            pointer = 0xc000 | (12 + len(question) + 12) if name == "bad-pointer.test" else 0xc00c
            answer = b"\xc0\x0c" + struct.pack("!HHIHH", 5, 1, 60, 2, pointer)
        elif name == "bad-length.test":
            answer = answer[:-1]
        elif name == "wrong-question.test":
            question = question.replace(b"wrong", b"other", 1)
        return query[:2] + struct.pack("!HHHHH", flags, 1, count, 0, 0) + question + answer

    def dns_udp(self, server, query, peer):
        if b"quiet" in query:
            return
        reply = self.dns_reply(query)
        if b"bad-id" in query:
            server.sendto(bytes([reply[0] ^ 1]) + reply[1:], peer)
        server.sendto(reply, peer)

    def tcp_dns(self, connection):
        query = exact(connection, struct.unpack("!H", exact(connection, 2))[0])
        self.dns_tcp_requests += 1
        if b"oversize" in query:
            connection.sendall(struct.pack("!H", 4097))
        elif b"tcp-eof" in query:
            connection.sendall(struct.pack("!H", 128) + b"\0\0")
        else:
            reply = self.dns_reply(query, tcp=True)
            framed = struct.pack("!H", len(reply)) + reply
            for offset in range(0, len(framed), 7):
                connection.sendall(framed[offset:offset + 7])
        connection.shutdown(socket.SHUT_WR)
        while connection.recv(4096):
            pass

    def close(self):
        self.stop.set()
        for thread in self.threads:
            thread.join(timeout=12)
            assert not thread.is_alive(), "fixture did not stop"
        for server in self.sockets:
            server.close()
        assert not self.errors, self.errors


def checksum(data):
    if len(data) % 2:
        data += b"\0"
    total = sum(struct.unpack("!" + "H" * (len(data) // 2), data))
    while total >> 16:
        total = (total & 0xffff) + (total >> 16)
    return total == 0xffff


def packets(name):
    capture = (ROOT / "build" / name).read_bytes()
    assert capture[:4] == b"\xd4\xc3\xb2\xa1"
    offset = 24
    while offset < len(capture):
        size = struct.unpack_from("<I", capture, offset + 8)[0]
        offset += 16
        frame = capture[offset:offset + size]
        offset += size
        if frame[12:14] != b"\x08\0":
            continue
        ip = frame[14:]
        header = (ip[0] & 15) * 4
        length = int.from_bytes(ip[2:4], "big")
        assert checksum(ip[:header]), "bad IPv4 checksum"
        protocol = ip[9]
        body = ip[header:length]
        if protocol not in (6, 17):
            continue
        pseudo = ip[12:20] + bytes([0, protocol]) + struct.pack("!H", len(body))
        assert protocol == 17 and body[6:8] == b"\0\0" or checksum(pseudo + body), "bad UDP/TCP checksum"
        yield protocol, ip[12:16], ip[16:20], body


@contextmanager
def default_dns_fixture(fixtures):
    # This file belongs to this disposable test container, never the host.
    if not (ROOT == Path("/work") and Path("/.dockerenv").exists()):
        raise RuntimeError("default DNS integration test must run inside the Docker /work container")
    resolver = Path("/etc/resolv.conf")
    original = resolver.read_bytes()
    udp = fixtures.listen(socket.SOCK_DGRAM, 53)
    tcp = fixtures.listen(socket.SOCK_STREAM, 53)
    fixtures.start(fixtures.serve, udp, fixtures.dns_udp)
    fixtures.start(fixtures.serve, tcp, fixtures.tcp_dns)
    try:
        resolver.write_text("nameserver 127.0.0.1\n")
        yield
    finally:
        resolver.write_bytes(original)


def main():
    fixtures = Fixtures()
    guest = None
    try:
        with default_dns_fixture(fixtures):
            guest = Minik(capture="transport-test.pcap")
            guest.until("minik> ")
            baseline = free_pages(guest.command("mem"))
            contains(guest.command("netprobe"), "ownership, stale handles and exit cleanup OK")
            contains(guest.command(f"udp 10.0.2.2 {fixtures.udp.getsockname()[1]} hello-udp"), "hello-udp")
            contains(guest.command(f"tcp 10.0.2.2 {fixtures.tcp.getsockname()[1]} hello-tcp"), "echo:hello-tcp\nTCP closed")
            contains(guest.command(f"netprobe {fixtures.bulk.getsockname()[1]}"), "TCP bulk data, partial reads and EOF OK")
            port = fixtures.dns.getsockname()[1]
            for name in ("minik.test", "MINIK.TEST.", "alias.test", "truncated.test", "bad-id.test"):
                contains(guest.command(f"nslookup {name} 10.0.2.2 {port}"), "Address: 10.0.2.15")
            for name, message in [
                ("missing.test", "DNS name or IPv4 record not found"),
                ("empty.test", "DNS name or IPv4 record not found"),
                ("servfail.test", "invalid DNS response"),
                ("bad-pointer.test", "invalid DNS response"),
                ("loop.test", "invalid DNS response"),
                ("bad-length.test", "invalid DNS response"),
                ("wrong-question.test", "invalid DNS response"),
                ("oversize.test", "input too large"),
                ("tcp-eof.test", "connection reset or premature EOF"),
                ("quiet.test", "network request timed out"),
            ]:
                contains(guest.command(f"nslookup {name} 10.0.2.2 {port}"), message)
            contains(guest.command("nslookup minik.test"), "Address: 10.0.2.15")
            contains(guest.command("ping minik.test 1"), "1 transmitted, 1 received, 0 lost")
            unused = fixtures.listen(socket.SOCK_STREAM)
            closed_port = unused.getsockname()[1]
            unused.close()
            contains(guest.command(f"tcp 10.0.2.2 {closed_port} refused"), "connection refused")
            contains(guest.command("udp 10.0.2.2 0 invalid"), "invalid argument")
            assert free_pages(guest.command("mem")) == baseline, "network user pages leaked"
            contains(guest.command("netprobe"), "exit cleanup OK")
            guest.halt()
            guest.close()
            guest = None
            captured = list(packets("transport-test.pcap"))
            assert any(proto == 17 for proto, *_ in captured)
            tcp = [body for proto, _, _, body in captured if proto == 6]
            assert any(body[13] & 0x12 == 0x12 for body in tcp), "SYN/ACK missing"
            assert any(body[13] & 1 for body in tcp), "FIN missing"
            assert fixtures.dns_tcp_requests >= 3, "DNS TCP fallback not exercised"

            guest = Minik(capture="retry-test.pcap", filters=(
                "-object", "filter-buffer,id=delay,netdev=net0,queue=tx,interval=600000",
            ))
            guest.until("minik> ")
            contains(guest.command(f"tcp 10.0.2.2 {fixtures.tcp.getsockname()[1]} delayed"), "echo:delayed\nTCP closed")
            guest.halt()
            guest.close()
            guest = None
            syns = [body for proto, source, _, body in packets("retry-test.pcap")
                    if proto == 6 and source == bytes([10, 0, 2, 15]) and body[13] == 2]
            assert len(syns) >= 2 and syns[0][4:8] == syns[1][4:8], "SYN retransmission missing"
            print("PASS: UDP/TCP sockets, DNS UDP/TCP fallback, malformed replies, ownership, cleanup and wire checksums/retransmission")
    except Exception:
        if guest:
            sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        if guest:
            guest.close()
        fixtures.close()


if __name__ == "__main__":
    main()
