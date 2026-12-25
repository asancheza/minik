#!/usr/bin/env python3
"""Offline DHCP wire exchange, configuration policy and exact HTTP downloads."""
import socket
import struct
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

from network import packets, exact
from smoke import Minik, ROOT, contains


def checksum(data):
    if len(data) % 2:
        data += b"\0"
    total = sum(struct.unpack("!" + "H" * (len(data) // 2), data))
    while total >> 16:
        total = (total & 65535) + (total >> 16)
    return (~total) & 65535


def options(body):
    result = {}
    offset = 240
    while offset < len(body):
        code = body[offset]
        offset += 1
        if code == 255:
            return result
        if not code:
            continue
        size = body[offset]
        offset += 1
        assert code not in result and offset + size <= len(body)
        result[code] = body[offset:offset + size]
        offset += size
    raise AssertionError("DHCP end option missing")


class Link:
    """Private length-prefixed QEMU Ethernet peer, no host/public interface."""
    def __init__(self, mode="valid", seconds=60):
        self.mode = mode
        self.seconds = seconds
        self.address = bytes([10, 23, 0, 42])
        self.server = bytes([10, 23, 0, 1])
        self.mac = bytes([2, 0, 0, 0, 0, 1])
        self.requests = []
        self.held_reply = None
        self.request_ready = threading.Event()
        self.discovery_ready = threading.Event()
        self.errors = []
        self.connection = None
        self.stop = threading.Event()
        self.listener = socket.socket()
        self.listener.bind(("127.0.0.1", 0))
        self.listener.listen()
        self.listener.settimeout(.1)
        self.thread = threading.Thread(target=self.run, daemon=True)
        self.thread.start()

    @property
    def netdev(self):
        return f"socket,id=net0,connect=127.0.0.1:{self.listener.getsockname()[1]}"

    def run(self):
        try:
            while not self.stop.is_set():
                try:
                    self.connection, _ = self.listener.accept()
                    break
                except socket.timeout:
                    continue
            if self.connection is None:
                return
            while not self.stop.is_set():
                size = struct.unpack("!I", exact(self.connection, 4))[0]
                assert 14 <= size <= 1514
                self.receive(exact(self.connection, size))
        except (EOFError, ConnectionResetError, OSError) as error:
            if not self.stop.is_set() and not isinstance(error, EOFError):
                self.errors.append(error)
        except Exception as error:
            self.errors.append(error)

    def receive(self, frame):
        if frame[12:14] != b"\x08\0":
            return
        ip = frame[14:]
        header = (ip[0] & 15) * 4
        body = ip[header:int.from_bytes(ip[2:4], "big")]
        if ip[9] != 17 or body[:4] != struct.pack("!HH", 68, 67):
            return
        request = body[8:]
        opts = options(request)
        kind = opts[53][0]
        self.requests.append((kind, request, ip))
        if kind == 1:
            self.discovery_ready.set()
        if self.mode == "quiet":
            return
        if kind == 1:
            reply_kind = 2
        elif kind == 3:
            reply_kind = 6 if self.mode == "nak" else 5
            if request[12:16] == b"\0" * 4:
                assert opts[50] == self.address and opts[54] == self.server
            else:
                assert request[12:16] == self.address
                assert 50 not in opts and 54 not in opts
        else:
            raise AssertionError(f"unexpected DHCP message {kind}")
        response = bytearray(240)
        response[:3] = bytes([2, 1, 6])
        response[4:8] = request[4:8]
        response[16:20] = self.address if reply_kind != 6 else bytes(4)
        response[28:34] = request[28:34]
        response[236:240] = bytes([99, 130, 83, 99])
        response += bytes([53, 1, reply_kind, 54, 4]) + self.server
        response += bytes([1, 4, 255, 255, 0, 0, 3, 4]) + self.server
        response += bytes([6, 4, 10, 23, 0, 53, 51, 4]) + struct.pack("!I", self.seconds)
        if self.mode == "hold" and kind == 3:
            self.held_reply = response + b"\xff"
            self.request_ready.set()
            return
        if self.mode == "malformed":
            wrong = response.copy()
            wrong[4] ^= 1
            self.send(wrong + b"\xff")
            self.send(response + bytes([53, 1, reply_kind, 255]))
            self.send(response + bytes([58, 4, 0, 0, 0]))
            self.send(response[:-1])
            self.send(response + b"\xff", bad_checksum=True)
            self.send(response + b"\xff", bad_length=True)
        self.send(response + b"\xff")
        # Duplicate replies must never overwrite a selected offer or committed lease.
        self.send(response + b"\xff")

    def send(self, response, bad_checksum=False, bad_length=False):
        udp = bytearray(struct.pack("!HHHH", 67, 68, 8 + len(response), 0) + response)
        destination = bytes([255] * 4)
        pseudo = self.server + destination + bytes([0, 17]) + struct.pack("!H", len(udp))
        struct.pack_into("!H", udp, 6, checksum(pseudo + udp) or 65535)
        if bad_checksum:
            udp[6] ^= 1
        if bad_length:
            struct.pack_into("!H", udp, 4, len(udp) + 1)
        ip = bytearray(struct.pack("!BBHHHBBH4s4s", 0x45, 0, 20 + len(udp), 1,
                                  0, 64, 17, 0, self.server, destination))
        struct.pack_into("!H", ip, 10, checksum(ip))
        frame = bytes([255] * 6) + self.mac + b"\x08\0" + ip + udp
        self.connection.sendall(struct.pack("!I", len(frame)) + frame)

    def close(self):
        self.stop.set()
        if self.connection:
            self.connection.close()
        self.listener.close()
        self.thread.join(5)
        assert not self.thread.is_alive(), "DHCP fixture did not stop"
        assert not self.errors, self.errors


class Http(BaseHTTPRequestHandler):
    body = b"real private download\nline two\n"

    def do_GET(self):
        self.send_response(404 if self.path == "/missing" else 200)
        body = b"\0\xff\r\nbinary\n" if self.path == "/binary" else self.body
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_):
        pass


def user_network():
    server = ThreadingHTTPServer(("127.0.0.1", 0), Http)
    thread = threading.Thread(target=server.serve_forever, daemon=True)
    thread.start()
    guest = Minik(capture="dhcp-user.pcap")
    try:
        guest.until("minik> ")
        contains(guest.command("ip"), "configuration=static")
        contains(guest.command("ip dhcp"), "configuration=bound")
        contains(guest.command("ip"), "inet 10.0.2.15/24")
        contains(guest.command("ip renew"), "configuration=bound")
        contains(guest.command("netprobe config"), "ownership diagnostics OK")
        contains(guest.command("ping 10.0.2.2 1"), "1 transmitted, 1 received")
        url = f"http://10.0.2.2:{server.server_port}"
        contains(guest.command("curl --help"), "Maximum response body 256 KiB")
        contains(guest.command(f"curl {url}/file --output /tmp/download --fail"), "saved 31 bytes")
        assert guest.command("cat /tmp/download") == Http.body.decode() + "minik> "
        contains(guest.command(f"curl -f -o /tmp/download {url}/missing"), "HTTP status 404")
        assert guest.command("cat /tmp/download") == Http.body.decode() + "minik> "
        contains(guest.command(f"curl -o relative {url}/file"), "absolute output path")
        contains(guest.command(f"curl --output /tmp/binary {url}/binary"), "saved 11 bytes")
        contains(guest.command("python -c print(list(open('/tmp/binary','rb').read()))"),
                 "[0, 255, 13, 10, 98, 105, 110, 97, 114, 121, 10]")
        contains(guest.command("ip static"), "configuration=static")
        contains(guest.command("ip"), "dropped=0")
        guest.halt()
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        (ROOT / "build/dhcp-user.txt").write_bytes(guest.transcript)
        guest.close()
        server.shutdown()
        server.server_close()
        thread.join()
    messages = [options(body[8:])[53][0] for proto, _, _, body in packets("dhcp-user.pcap")
                if proto == 17 and body[:4] in (struct.pack("!HH", 67, 68), struct.pack("!HH", 68, 67))]
    assert all(kind in messages for kind in (1, 2, 3, 5)), messages


def private_link(mode, seconds=60):
    link = Link(mode, seconds)
    guest = Minik(netdev=link.netdev, capture=f"dhcp-{mode}-{seconds}.pcap")
    try:
        guest.until("minik> ")
        output = guest.command("ip dhcp 1500")
        if mode == "quiet":
            contains(output, "network request timed out")
            contains(guest.command("ip"), "configuration=static")
            assert len(link.requests) >= 2
            contains(guest.command("netprobe transaction"), "serialized config and independent jobs OK")
        elif mode == "nak":
            contains(output, "DHCP server rejected")
            contains(guest.command("ip"), "configuration=static")
        else:
            contains(output, "configuration=bound")
            contains(output, "inet 10.23.0.42/16")
            contains(output, "dns 10.23.0.53")
            if seconds == 4:
                contains(guest.command("netprobe expiry"), "without endpoint corruption OK")
                contains(guest.command("ip"), "configuration=expired")
                contains(guest.command("ip renew"), "network interface unavailable")
            elif seconds == 8:
                contains(guest.command("netprobe rebind"), "rebind deadline reached")
                contains(guest.command("ip renew"), "configuration=bound")
                assert any(kind == 3 and request[12:16] == link.address
                           and ip[16:20] == bytes([255] * 4)
                           for kind, request, ip in link.requests), "broadcast T2 rebind missing"
            else:
                contains(guest.command("netprobe config"), "ownership diagnostics OK")
                contains(guest.command("ip renew"), "configuration=bound")
                assert any(kind == 3 and ip[16:20] == link.server for kind, _, ip in link.requests)
                link.mode = "quiet"
                contains(guest.command("ip renew 1000"), "network request timed out")
                contains(guest.command("ip"), "configuration=bound")
                link.mode = "nak"
                contains(guest.command("ip renew"), "DHCP server rejected")
                contains(guest.command("ip"), "configuration=expired")
                link.mode = mode
                link.address = bytes([10, 23, 0, 43])
                contains(guest.command("ip dhcp"), "inet 10.23.0.43/16")
            contains(guest.command("ip static"), "inet 10.0.2.15/24")
        link.stop.set()
        guest.halt()
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        (ROOT / f"build/dhcp-{mode}-{seconds}.txt").write_bytes(guest.transcript)
        link.stop.set()
        guest.close()
        link.close()
    name = f"dhcp-{mode}-{seconds}.pcap"
    if mode != "malformed":
        list(packets(name))
    else:
        capture = (ROOT / "build" / name).read_bytes()
        offset = 24
        corrupted = 0
        while offset < len(capture):
            size = struct.unpack_from("<I", capture, offset + 8)[0]
            frame = capture[offset + 16:offset + 16 + size]
            offset += 16 + size
            if frame[12:14] != b"\x08\0":
                continue
            ip = frame[14:]
            header = (ip[0] & 15) * 4
            assert checksum(ip[:header]) == 0
            udp = ip[header:int.from_bytes(ip[2:4], "big")]
            pseudo = ip[12:20] + bytes([0, 17]) + struct.pack("!H", len(udp))
            if udp[6:8] != b"\0\0" and checksum(pseudo + udp) != 0:
                assert ip[12:16] == link.server, "guest emitted corrupt UDP"
                corrupted += 1
        assert corrupted >= 4, "malformed UDP fixture not exercised"


def cancellation():
    link = Link()
    guest = Minik(netdev=link.netdev, capture="dhcp-cancel.pcap")
    try:
        guest.until("minik> ")
        for renew, mode in ((False, "quiet"), (False, "hold"), (True, "hold")):
            if renew:
                link.mode = "valid"
                contains(guest.command("ip dhcp"), "configuration=bound")
            link.mode = mode
            link.held_reply = None
            link.request_ready.clear()
            link.discovery_ready.clear()
            guest.process.stdin.write(
                ("netprobe cancel-config" + (" renew" if renew else "") + "\r").encode())
            guest.process.stdin.flush()
            guest.until("netprobe: DHCP cancellation ready")
            ready = link.discovery_ready if mode == "quiet" else link.request_ready
            assert ready.wait(2), "DHCP transaction did not reach private fixture"
            requests = len(link.requests)
            guest.process.stdin.write(b"k")
            guest.process.stdin.flush()
            guest.until("netprobe: DHCP kill accepted")
            if mode == "hold":
                reply = bytearray(link.held_reply)
                if renew:
                    reply[16:20] = bytes([10, 23, 0, 43])
                link.send(reply)
            output = guest.until("minik> ")
            contains(output, "state and frames unchanged, no busy leak")
            assert len(link.requests) == requests, "cancelled DHCP retransmitted"
        link.mode = "valid"
        contains(guest.command("ip dhcp"), "configuration=bound")
        link.stop.set()
        guest.halt()
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        (ROOT / "build/dhcp-cancel.txt").write_bytes(guest.transcript)
        link.stop.set()
        guest.close()
        link.close()
    list(packets("dhcp-cancel.pcap"))
    print("PASS: native DHCP acquisition/renewal kill reaps in <250 ms, rejects late ACK, preserves lease/frames and releases config")


def main():
    subprocess.run(["rustc", "--edition=2021", "--test", "kernel/src/dhcp_packet.rs",
                    "-o", "/tmp/minik-dhcp-packet-test"], cwd=ROOT, check=True)
    subprocess.run(["/tmp/minik-dhcp-packet-test"], check=True)
    cancellation()
    user_network()
    for mode, seconds in [("valid", 60), ("malformed", 60), ("quiet", 60), ("nak", 60), ("valid", 4), ("valid", 8)]:
        private_link(mode, seconds)
    guest = Minik(network=False)
    try:
        guest.until("minik> ")
        contains(guest.command("ip dhcp"), "network interface unavailable")
        guest.halt()
    finally:
        guest.close()
    print("PASS: DHCP user network, wire checksums, malformed/duplicate/timeout/NAK/expiry, configuration ownership and exact downloads")


if __name__ == "__main__":
    main()
