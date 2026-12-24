#!/usr/bin/env python3
"""Real RTL8139 passive-open checks: hostfwd streams and injected wire packets."""

import socket
import re
import struct
import sys
import time

from smoke import Minik, ROOT, contains, free_pages
from network import exact, packets

LOCAL = bytes([10, 0, 2, 15])
PEER = bytes([10, 0, 2, 2])


def command(guest, text):
    guest.process.stdin.write(text.encode() + b"\r")
    guest.process.stdin.flush()


def unused_port():
    with socket.socket() as reserve:
        reserve.bind(("127.0.0.1", 0))
        return reserve.getsockname()[1]


def sum16(data):
    data += b"\0" if len(data) % 2 else b""
    total = sum(struct.unpack("!" + "H" * (len(data) // 2), data))
    while total >> 16:
        total = (total & 0xffff) + (total >> 16)
    return (~total) & 0xffff


class Wire:
    def __init__(self, capture):
        self.capture = capture
        self.listener = socket.socket()
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen(1)
        self.listener.settimeout(10)
        port = self.listener.getsockname()[1]
        self.guest = Minik(capture=capture, netdev=f"socket,id=net0,connect=127.0.0.1:{port}")
        self.connection, _ = self.listener.accept()
        self.connection.settimeout(3)
        self.guest.until("minik> ")

    def send(self, port, seq, ack=0, flags=2, data=b"", options=b"", corrupt=False,
             destination=42000, offset=None):
        assert len(options) % 4 == 0
        tcp = bytearray(struct.pack("!HHIIBBHHH", port, destination, seq & 0xffffffff,
                                   ack & 0xffffffff, (5 + len(options) // 4) << 4,
                                   flags, 4096, 0, 0) + options + data)
        if offset is not None:
            tcp[12] = offset
        pseudo = PEER + LOCAL + struct.pack("!BBH", 0, 6, len(tcp))
        struct.pack_into("!H", tcp, 16, sum16(pseudo + tcp) ^ int(corrupt))
        ip = bytearray(struct.pack("!BBHHHBBH4s4s", 0x45, 0, 20 + len(tcp),
                                   0, 0x4000, 64, 6, 0, PEER, LOCAL))
        struct.pack_into("!H", ip, 10, sum16(ip))
        frame = bytes.fromhex("5254001234565254001234570800") + ip + tcp
        self.connection.sendall(struct.pack("!I", len(frame)) + frame)

    def receive(self, port, flags, timeout=3):
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            self.connection.settimeout(max(0.01, deadline - time.monotonic()))
            frame = exact(self.connection, struct.unpack("!I", exact(self.connection, 4))[0])
            if frame[12:14] != b"\x08\0":
                continue
            ip = frame[14:]
            if ip[9] != 6:
                continue
            body = ip[(ip[0] & 15) * 4:int.from_bytes(ip[2:4], "big")]
            if int.from_bytes(body[2:4], "big") != port or body[13] != flags:
                continue
            assert sum16(ip[:20]) == 0
            assert sum16(LOCAL + PEER + struct.pack("!BBH", 0, 6, len(body)) + body) == 0
            return (int.from_bytes(body[4:8], "big"), int.from_bytes(body[8:12], "big"),
                    body[(body[12] >> 4) * 4:])
        raise AssertionError(f"no TCP flags {flags:#x} for {port}")

    def start(self, mode):
        command(self.guest, f"netprobe server {mode}")
        self.guest.until(f"serverprobe: {mode} ready")

    def close(self):
        (ROOT / "build" / f"{self.capture.removesuffix('.pcap')}-{self.guest.cpus}.log").write_bytes(self.guest.transcript)
        self.guest.close()
        self.connection.close()
        self.listener.close()


def host_forwarding():
    port = unused_port()
    guest = Minik(capture="server-hostfwd.pcap",
                  netdev=f"user,id=net0,hostfwd=tcp:127.0.0.1:{port}-10.0.2.15:42000")
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("netprobe server"), "server bounds, pointers, ownership, duplex, lifetime and cleanup OK")
        command(guest, "tcp --listen 42000 3")
        guest.until("TCP listening on 10.0.2.15:42000 (3 connections)")
        for n in range(3):
            with socket.create_connection(("127.0.0.1", port), timeout=5) as client:
                client.settimeout(5)
                guest.until("TCP accepted ")
                # Read and write alternate before either endpoint sends FIN.
                for payload in [b"host-to-guest", bytes(range(256)) * 12, f"round-{n}".encode()]:
                    client.sendall(payload)
                    assert exact(client, len(payload)) == payload
                client.shutdown(socket.SHUT_WR)
                assert client.recv(1) == b"", "guest FIN/EOF missing"
        contains(guest.until("minik> "), "TCP server closed")
        assert free_pages(guest.command("mem")) == baseline, "server page leak"
        guest.halt()
        stacks = re.findall(rb"dispatch stack used=(\d+) budget=65536 margin=(\d+)", guest.transcript)
        assert len(stacks) == guest.cpus and all(int(margin) >= 8192 for _, margin in stacks), stacks
        print(f"PASS: CPUs={guest.cpus} nested TCP/async stack max={max(int(used) for used, _ in stacks)} "
              f"margin={min(int(margin) for _, margin in stacks)} bytes")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        (ROOT / f"build/server-hostfwd-{guest.cpus}.log").write_bytes(guest.transcript)
        guest.close()
    capture = [body for proto, _, _, body in packets("server-hostfwd.pcap") if proto == 6]
    assert sum(body[13] == 2 for body in capture) >= 3, "host SYNs missing"
    assert sum(body[13] == 18 for body in capture) >= 3, "guest SYN/ACKs missing"
    assert sum(bool(body[13] & 1) for body in capture) >= 6, "duplex FINs missing"


def stream_wire(early=False):
    wire = Wire("server-early.pcap" if early else "server-wire.pcap")
    try:
        wire.start("wire")
        port, seq = 43000, 0xfffffff0
        wire.send(port, seq, options=b"\x02\x04\x00\x10")
        syn, ack, _ = wire.receive(port, 18)
        assert ack == seq + 1
        # A lost SYN/ACK and then a duplicate SYN must retain the original ISN.
        assert wire.receive(port, 18)[:2] == (syn, ack)
        wire.send(port, seq, options=b"\x02\x04\x00\x10")
        assert wire.receive(port, 18)[:2] == (syn, ack)
        wire.send(port, seq + 1, syn + 2, 16)  # invalid final acknowledgement
        wire.send(port, seq + 2, syn + 1, 16)  # invalid final sequence
        wire.send(port, seq + 1, syn + 1, 25 if early else 16, b"hello" if early else b"")
        wire.guest.until("serverprobe: wire accepted")
        if not early:
            wire.send(port, seq + 8, syn + 1, 24, b"future")
            assert wire.receive(port, 16)[1] == seq + 1, "out-of-order data advanced ACK"
            wire.send(port, seq + 1, syn + 1, 24, b"hello")
        reply_seq, reply_ack, reply = wire.receive(port, 24)
        assert reply == b"reply" and reply_ack == seq + (7 if early else 6)
        assert wire.receive(port, 24) == (reply_seq, reply_ack, reply), "data retry differs"
        if early:
            wire.send(port, seq + 7, syn + 6, 16)
        else:
            wire.send(port, seq + 1, syn + 6, 24, b"hello")  # duplicate payload, ACK reply
            assert wire.receive(port, 16)[1] == seq + 6, "duplicate data consumed twice"
            wire.send(port, seq + 6, syn + 6, 17)
        fin_seq, fin_ack, _ = wire.receive(port, 17)
        assert fin_ack == seq + 7
        wire.send(port, seq + 7, fin_seq + 1, 16)
        contains(wire.guest.until("minik> "), "serverprobe: wire complete")
        wire.guest.halt()
    except Exception:
        sys.stderr.write(wire.guest.transcript.decode(errors="replace"))
        raise
    finally:
        wire.close()


def pending_wire(mode):
    wire = Wire(f"server-{mode}.pcap")
    try:
        wire.start(mode)
        # Malformed options/headers/checksums must not allocate a backlog entry.
        for kwargs in [dict(options=b"\x02\x00\0\0"), dict(options=b"\x02\x04\0\0"),
                       dict(options=b"\x03\x08\0\0"), dict(offset=0x40),
                       dict(offset=0xf0), dict(corrupt=True), dict(destination=0)]:
            wire.send(43100, 100, **kwargs)
        wire.send(0, 100)
        wire.send(43100, 100, flags=3)  # invalid SYN+FIN is refused, not queued
        wire.receive(43100, 20)
        wire.send(43101, 100)
        syn, ack, _ = wire.receive(43101, 18)
        assert ack == 101
        if mode == "reset":
            wire.send(43101, 101, syn + 1, 16)
            wire.guest.until("serverprobe: reset accepted")
            wire.send(43101, 101, syn + 1, 20)
        elif mode == "idle":
            wire.send(43101, 101, syn + 1, 16)
        else:
            wire.send(43102, 200)
            second, _, _ = wire.receive(43102, 18)
            wire.send(43103, 300)
            wire.receive(43103, 20)  # bounded backlog includes SYN-received
            if mode == "close":
                wire.send(43102, 201, second + 1, 16)  # queued established child
            else:
                wire.send(43101, 102, syn + 1, 20)  # off-sequence reset ignored
                wire.send(43101, 101, syn + 2, 16)  # wrong ACK cannot finish
                assert wire.receive(43101, 18)[:2] == (syn, ack)
                wire.send(43102, 201, second + 1, 20)  # valid reset frees one entry
                wire.send(43104, 400)
                wire.receive(43104, 18)
                time.sleep(1.5)
                wire.send(43101, 100)  # late duplicate must not restart the deadline
                assert wire.receive(43101, 18)[:2] == (syn, ack)
        if mode in ("pending", "close", "idle"):
            wire.receive(43101, 20, timeout=7)  # expiry/close releases peer explicitly
        contains(wire.guest.until("minik> "), f"serverprobe: {mode} reclaimed")
        wire.guest.halt()
    except Exception:
        sys.stderr.write(wire.guest.transcript.decode(errors="replace"))
        raise
    finally:
        wire.close()


def main():
    host_forwarding()
    stream_wire()
    stream_wire(early=True)
    for mode in ("pending", "close", "idle", "reset"):
        pending_wire(mode)
    for name in ("wire", "early", "pending", "close", "idle", "reset"):
        capture = (ROOT / "build" / f"server-{name}.pcap").read_bytes()
        offset, outgoing, corrupt = 24, 0, 0
        while offset < len(capture):
            size = struct.unpack_from("<I", capture, offset + 8)[0]
            frame = capture[offset + 16:offset + 16 + size]
            offset += 16 + size
            if frame[12:14] != b"\x08\0":
                continue
            ip = frame[14:]
            assert sum16(ip[:20]) == 0
            tcp = ip[20:int.from_bytes(ip[2:4], "big")]
            valid = sum16(ip[12:20] + struct.pack("!BBH", 0, 6, len(tcp)) + tcp) == 0
            if ip[12:16] == LOCAL:
                assert valid, "invalid guest TCP checksum"
                outgoing += 1
            else:
                corrupt += not valid
        assert outgoing > 0
        assert corrupt == (0 if name in ("wire", "early") else 1), "malformed fixture mismatch"
    print("PASS: native TCP listen/accept, real localhost hostfwd duplex/FIN, malformed/duplicate/retried handshakes, backlog, timeout, reset and cleanup")


if __name__ == "__main__":
    main()
