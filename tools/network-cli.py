#!/usr/bin/env python3
"""Exercise native network CLIs on a disposable v4 guest and loopback fixtures."""
import argparse
from pathlib import Path
import re
import runpy
import socket
import struct
import tempfile
import time

from network import Fixtures, exact, checksum
from smoke import Minik, ROOT, USER_ELFS, contains, free_pages


def wire_name(text):
    return b"".join(bytes([len(part)]) + part.encode() for part in text.split(".")) + b"\0"


class Servers(Fixtures):
    def __init__(self):
        super().__init__()
        self.requests = []
        self.stream_inputs = []
        self.stream = self.listen(socket.SOCK_STREAM)
        self.telnet = self.listen(socket.SOCK_STREAM)
        self.http = self.listen(socket.SOCK_STREAM)
        self.other = self.listen(socket.SOCK_STREAM)
        for server, handler in [(self.stream, self.after_fin), (self.telnet, self.telnet_session),
                                (self.http, self.http_session), (self.other, self.http_session)]:
            self.start(self.serve, server, handler)

    @staticmethod
    def dns_reply(query, tcp=False):
        if b"records" not in query and b"_service" not in query:
            return Fixtures.dns_reply(query, tcp)
        kind = struct.unpack("!H", query[-4:-2])[0]
        name = wire_name("mail.example.test")
        payload = {
            1: bytes([198, 51, 100, 42]),
            28: bytes.fromhex("20010db8000000000000000000000001"),
            2: name, 5: name, 12: name, 15: b"\0\x0a" + name,
            6: name + wire_name("hostmaster.example.test") + struct.pack("!IIIII", 7, 60, 30, 600, 10),
            16: b"\x0aalpha beta\x02\x1b\xff",
            33: struct.pack("!HHH", 1, 2, 443) + name,
            257: b"\0\x05issueexample.test",
        }[kind]
        answer = b"\xc0\x0c" + struct.pack("!HHIH", kind, 1, 123, len(payload)) + payload
        authority = b"\xc0\x0c" + struct.pack("!HHIH", 2, 1, 321, len(name)) + name
        return query[:2] + struct.pack("!HHHHH", 0x8180, 1, 1, 1, 0) + query[12:] + answer + authority

    def after_fin(self, connection):
        connection.sendall(b"ready\n")
        data = bytearray()
        while chunk := connection.recv(4096):
            data.extend(chunk)
            assert len(data) <= 8192
        self.stream_inputs.append(bytes(data))
        connection.sendall(b"post-fin:" + data + b"\0\xff")
        connection.shutdown(socket.SHUT_WR)

    @staticmethod
    def telnet_session(connection):
        for byte in b"\xff\xfb\x01\xff\xfb\x03\xff\xfd\x18\xff\xfd\x03Prompt\r\0!\r\n":
            connection.sendall(bytes([byte]))
            time.sleep(0.005)
        data = bytearray()
        required = [b"\xff\xfd\x01", b"\xff\xfd\x03", b"\xff\xfc\x18", b"\xff\xfb\x03", b"hello\r\n"]
        while not all(part in data for part in required):
            data.extend(connection.recv(4096))
            assert len(data) <= 4096
        connection.sendall(b"literal:\xff\xff\r\n")
        connection.shutdown(socket.SHUT_WR)
        while connection.recv(4096):
            pass

    def http_session(self, connection):
        data = bytearray()
        while not data.endswith(b"\r\n\r\n"):
            data.extend(exact(connection, 1))
            assert len(data) <= 8192
        lines = bytes(data).decode("ascii").split("\r\n")
        method, path, _ = lines[0].split(" ")
        headers = dict(line.split(":", 1) for line in lines[1:] if line)
        headers = {key.lower(): value.strip() for key, value in headers.items()}
        body = exact(connection, int(headers.get("content-length", 0)))
        self.requests.append((method, path, headers, body))
        if path == "/slow":
            while connection.recv(1024):
                pass
            return
        status, extra = "200 OK", b""
        payload = method.encode() + b":" + body + b":" + headers.get("x-tag", "").encode()
        if path == "/error":
            status, payload = "404 Not Found", b"missing"
        elif path == "/redirect":
            status = "302 Found"
            extra = f"Location: http://10.0.2.2:{self.other.getsockname()[1]}/final\r\n".encode()
        elif path == "/mutate":
            status, extra = "307 Temporary Redirect", b"Location: /must-not-replay\r\n"
        length = 99999 if method == "HEAD" else len(payload)
        connection.sendall(f"HTTP/1.1 {status}\r\nContent-Length: {length}\r\n".encode()
                           + extra + b"Connection: close\r\n\r\n" + (b"" if method == "HEAD" else payload))
        connection.shutdown(socket.SHUT_WR)
        while connection.recv(4096):
            pass


def check_status(output, code=0):
    codes = re.findall(r"^sh: exit status (\d+)$", output, re.M)
    assert (all(int(value) == code for value in codes) and bool(codes) == bool(code)), output


def trace_packets():
    data = (ROOT / "build/network-cli.pcap").read_bytes()
    offset = 24
    result = []
    while offset < len(data):
        length = struct.unpack_from("<I", data, offset + 8)[0]
        offset += 16
        frame = data[offset:offset + length]
        offset += length
        if frame[12:14] != b"\x08\0":
            continue
        ip = frame[14:]
        header = (ip[0] & 15) * 4
        if ip[9] == 1 and ip[header] == 8:
            assert checksum(ip[:header])
            assert checksum(ip[header:int.from_bytes(ip[2:4], "big")])
            result.append(ip)
    return result


def run(iso, cpus):
    with tempfile.TemporaryDirectory(prefix="network-cli-", dir=ROOT / "build") as directory:
        root = Path(directory)
        source, disk = root / "blank.img", root / "network.img"
        runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"](source, version=4)
        formatter = Minik(network=False, cpus=cpus, disk=source, iso=iso)
        try:
            contains(formatter.until("minik> ", timeout=120), "/data mounted (v4")
            formatter.halt()
        finally:
            formatter.close()
        additions = [f"/data/bin/{name}={USER_ELFS / name}"
                     for name in ["dig", "nc", "telnet", "ss", "traceroute", "cp", "ifconfig", "route"]]
        runpy.run_path(str(ROOT / "tools/upgrade-image.py"))["upgrade"](
            source, disk, version=4, additions=additions)
        servers = Servers()
        guest = Minik(cpus=cpus, disk=disk, iso=iso, capture="network-cli.pcap")
        try:
            guest.until("minik> ", timeout=120)
            check_status(guest.command("export PATH=/bin:/data/bin"))
            baseline = free_pages(guest.command("mem"))

            def command(text, code=0):
                result = guest.command(text, timeout=60)
                check_status(result, code)
                assert free_pages(guest.command("mem")) == baseline, text
                return result

            dns_port = servers.dns.getsockname()[1]
            for kind, expected in [("A", "198.51.100.42"), ("AAAA", "2001:db8:0:0:0:0:0:1"),
                                   ("MX", "10 mail.example.test"), ("TXT", '"alpha beta" "\\027\\255"'),
                                   ("SOA", "7 60 30 600 10"), ("NS", "mail.example.test"),
                                   ("PTR", "mail.example.test"), ("SRV", "1 2 443 mail.example.test")]:
                result = command(f"dig @10.0.2.2 records.test {kind} -p {dns_port}")
                contains(result, "status: NOERROR")
                contains(result, f"ANSWER records.test 123 IN {kind}")
                contains(result, expected)
                contains(result, "AUTHORITY records.test 321 IN NS")
            contains(command(f"dig @10.0.2.2 _service.records.test SRV -p {dns_port} +tcp"), "(TCP)")
            contains(command(f"dig @10.0.2.2 truncated.test -p {dns_port}"), "(TCP)")
            contains(command(f"dig @10.0.2.2 missing.test -p {dns_port}", 3), "NXDOMAIN")
            for name in ["bad-pointer.test", "bad-length.test", "wrong-question.test", "oversize.test"]:
                command(f"dig @10.0.2.2 {name} -p {dns_port}", 1)

            command("write /tmp/input hello")
            port = servers.stream.getsockname()[1]
            command(f"cat /tmp/input | nc -n -w 1000 10.0.2.2 {port} > /tmp/stream")
            contains(command("python -c print(open('/tmp/stream','rb').read()==b'ready\\npost-fin:hello\\x00\\xff')"), "True")
            contains(command(f"nc -vz -w 1000 10.0.2.2 {port}"), "connected")
            assert servers.stream_inputs == [b"hello", b""], servers.stream_inputs
            udp = servers.udp.getsockname()[1]
            command(f"cat /tmp/input | nc -u -w 100 10.0.2.2 {udp} > /tmp/udp")
            contains(command("cat /tmp/udp"), "hello")
            port = servers.telnet.getsockname()[1]
            command(f"echo hello | telnet -w 2000 10.0.2.2 {port} > /tmp/telnet")
            contains(command("python -c print(open('/tmp/telnet','rb').read()==b'Prompt\\r!\\nliteral:\\xff\\n')"), "True")
            command("nc -n not-numeric.test 80", 1)
            command("nc -u -z 10.0.2.2 80", 1)
            contains(command("ss -antup"), "PROTO STATE RX-BYTES")
            check_status(guest.command("nc -l -w 5000 4242 > /tmp/accepted &"))
            contains(guest.command("ss -lnt"), "LISTEN")
            check_status(guest.command("echo client | nc -w 1000 10.0.2.15 4242"))
            guest.command("jobs")
            assert free_pages(guest.command("mem")) == baseline
            contains(command("cat /tmp/accepted"), "client")
            contains(command("traceroute -m 2 -w 100 10.0.2.2"), "10.0.2.2")
            contains(command("traceroute -m 2 -w 100 198.51.100.1", 1), "!unreachable")
            contains(command("traceroute -f 2 -m 2 -w 100 198.51.100.1", 1), "!unreachable")
            contains(command("ping 10.0.2.2 1"), "1 received")
            contains(command("arp"), "10.0.2.2")
            configuration(command, guest)

            url = f"http://10.0.2.2:{servers.http.getsockname()[1]}"
            contains(command(f"curl -I {url}/head"), "Content-Length: 99999")
            result = command(f'curl -X PATCH -H "X-Tag: alpha beta" -d "hello world" {url}/echo')
            contains(result, "PATCH:hello world:alpha beta")
            contains(command(f'curl -H "X-Tag: private" {url}/redirect'), "GET::")
            final = [request for request in servers.requests if request[1] == "/final"]
            assert len(final) == 1 and "x-tag" not in final[0][2], final
            command(f"curl -X POST -d hello {url}/mutate", 1)
            assert not any(request[1] == "/must-not-replay" for request in servers.requests)
            command(f'curl -H "Content-Length: 99" {url}/echo', 1)
            command(f"curl -m 0.05 {url}/slow", 1)
            assert "curl:" not in command(f"curl -s -m 0.05 {url}/slow", 1)
            contains(command(f"curl -sS -m 0.05 {url}/slow", 1), "curl:")
            command("write /tmp/keep ORIGINAL")
            command(f"curl -fsSL -o /tmp/keep {url}/error", 22)
            contains(command("cat /tmp/keep"), "ORIGINAL")

            contains(command("ls -1 --sort=name /data/bin"), "dig\n")
            contains(command("ls -d1 /data/bin"), "/data/bin/\n")
            command("cp --verbose /tmp/input /tmp/copied")
            contains(command("cat /tmp/copied"), "hello")
            command("cp -nv /tmp/input /tmp/copied")
            command("cp -n /tmp/missing /tmp/copied", 1)
            command("mkdir /data/tree")
            command("cp --recursive /data/tree /data/copied")
            contains(command("ls -d1 /data/copied"), "/data/copied/")
            contains(command("ip sockets --all"), "PID HANDLE")
            result = command("ip sockets --all")
            assert len(result.splitlines()) == 2, result
            guest.halt()
            trace = trace_packets()
            configuration_packets()
            ttl = {ip[8] for ip in trace}
            assert {1, 2, 64} <= ttl, ttl
            assert not servers.errors, servers.errors
        except Exception:
            print(guest.transcript.decode(errors="replace"))
            raise
        finally:
            guest.close()
            servers.close()
    print("PASS: native DNS records/fallback/errors, post-FIN TCP, UDP, Telnet IAC/NVT, "
          "socket diagnostics, wire TTL/ping, curl methods/headers/deadlines/redirect policy, "
          "IPv4/link/route/neighbor configuration, file flags and exact page/socket reclamation")


def configuration(command, guest):
    contains(command("ifconfig -a"), "inet 10.0.2.15 netmask 255.255.255.0")
    contains(command("ip -4 addr show dev eth0"), "inet 10.0.2.15/24")
    contains(command("ip link show eth0"), "state UP")
    contains(command("route -n"), "0.0.0.0 10.0.2.2 0.0.0.0 UG")
    contains(command("ip route"), "10.0.2.0/24 dev eth0 proto kernel")
    contains(command("ip route get 198.51.100.7"), "via 10.0.2.2")
    contains(command("netprobe config"), "ownership diagnostics OK")

    for text in ["ip link set eth1 down", "ifconfig eth0 10.0.2.0/24",
                 "ifconfig eth0 10.0.2.20 netmask 255.0.255.0",
                 "ip route add 198.51.100.7/24 via 10.0.2.2",
                 "ip route add 198.51.100.0/24 via 10.8.0.1",
                 "ip route del 10.0.2.0/24", "ip route add default via 10.0.2.2",
                 "ip route add 198.51.100.0/33 dev eth0",
                 "ip neigh add 10.0.2.90 lladdr 01:00:00:00:00:01 dev eth0",
                 "arp -s 198.51.100.1 02:00:00:00:00:01",
                 "arp -s 10.0.2.90 02:00:00:00:00",
                 "ip addr add 10.0.2.16/24 dev eth0"]:
        command(text, 1)
    contains(command("ip addr"), "10.0.2.15/24")

    for text in ["ip link set eth0 down", "ip addr flush dev eth0",
                 "ip route flush", "ip neigh flush dev eth0"]:
        contains(command("control run 1000 1000 0 " + text, 1), "permission denied")
    for text in ["ip link show", "ip route show", "ip neigh show"]:
        contains(command("control jail /bin 1000 1000 0 /" + text, 1), "permission denied")

    command("ip route add 198.51.100.0/24 via 10.0.2.2 metric 50")
    contains(command("ip route get 198.51.100.7"), "via 10.0.2.2 dev eth0 src 10.0.2.15 metric 50")
    command("ip route add 198.51.100.7/32 via 10.0.2.3 metric 100")
    contains(command("ip route get 198.51.100.7"), "via 10.0.2.3")
    command("ip route replace 198.51.100.7/32 dev eth0")
    result = command("ip route get 198.51.100.7")
    assert " via " not in result, result
    command("ip route del 198.51.100.7/32")
    command("ip route add 10.0.2.15/32 via 10.0.2.2")
    result = command("ip route get 10.0.2.15")
    assert " via " not in result, result
    contains(command("ping 10.0.2.15 1"), "1 received")
    command("ip route del 10.0.2.15/32")
    command("route del -net 198.51.100.0 netmask 255.255.255.0")
    command("route add -host 198.51.100.9 gw 10.0.2.3")
    contains(command("route -n"), "198.51.100.9 10.0.2.3 255.255.255.255 UGH")
    command("route del -host 198.51.100.9")
    for index in range(8):
        command(f"ip route add 198.51.{index}.0/24 via 10.0.2.2")
    contains(command("ip route add 203.0.113.0/24 dev eth0", 1), "network table full")
    command("ip route flush")
    result = command("ip route")
    assert "default" not in result and "198.51." not in result, result
    contains(result, "10.0.2.0/24")
    contains(command("ip route get 198.51.100.7", 1), "destination unreachable")
    contains(command("ping 10.0.2.2 1"), "1 received")
    command("route add default gw 10.0.2.2")
    command("ip route replace default via 10.0.2.2 metric 10")
    contains(command("ip route"), "default via 10.0.2.2 dev eth0 proto static scope global metric 10")

    command("ip neigh flush dev eth0")
    command("ip neigh add 10.0.2.99 lladdr 02:00:00:00:99:01 nud permanent dev eth0")
    contains(command("ip neigh"), "10.0.2.99 dev eth0 lladdr 02:00:00:00:99:01 PERMANENT")
    command("ip neigh add 10.0.2.99 lladdr 02:00:00:00:99:02 dev eth0", 1)
    command("ip neigh replace 10.0.2.99 lladdr 02:00:00:00:99:02 dev eth0")
    command("arp -s 10.0.2.99 02:00:00:00:99:01")
    command("ip route add 10.0.2.2/32 via 10.0.2.99")
    # Slirp may answer regardless of destination MAC; verify the actual frame below.
    result = guest.command("ping 10.0.2.2 1")
    contains(result, "1 transmitted")
    command("ip route del 10.0.2.2/32")
    contains(command("arp -n"), "02:00:00:00:99:01 CM eth0")
    command("arp -d 10.0.2.99")
    command("arp -d 10.0.2.99", 1)
    command("ip neigh flush dev eth0")
    for index in range(8):
        command(f"arp -s 10.0.2.{100 + index} 02:00:00:00:00:{index:02x}")
    contains(command("arp -s 10.0.2.110 02:00:00:00:00:10", 1), "network table full")
    # Dynamic learning must not evict a permanent entry when all eight slots are fixed.
    command("ping 10.0.2.2 1", 1)
    assert command("arp -n").count(" CM eth0") == 8
    command("ip neigh flush")
    contains(command("ping 10.0.2.2 1"), "1 received")

    command("ip link set dev eth0 down")
    contains(command("ip link"), "state DOWN")
    contains(command("ping 10.0.2.2 1", 1), "network interface unavailable")
    command("ip dhcp 100", 1)
    command("ifconfig eth0 up")
    contains(command("ping 10.0.2.2 1"), "1 received")
    command("ip route add 198.51.100.0/24 via 10.0.2.2")
    command("arp -s 10.0.2.99 02:00:00:00:99:01")
    command("ifconfig eth0 10.0.2.16 netmask 255.255.255.0")
    contains(command("ip addr"), "10.0.2.16/24")
    assert "198.51.100." not in command("ip route")
    assert "10.0.2.99" not in command("ip neigh")
    contains(command("ping 10.0.2.2 1"), "1 received")
    command("ip addr replace 10.23.0.42/16 dev eth0")
    contains(command("ip route"), "10.23.0.0/16")
    assert "default" not in command("ip route")
    command("ip addr del 10.23.0.41/16 dev eth0", 1)
    command("ip addr del 10.23.0.42/16 dev eth0")
    assert "inet " not in command("ip addr")
    contains(command("ping 10.0.2.2 1", 1), "network interface unavailable")
    command("ip addr add 10.0.2.15/24 dev eth0")
    command("route add default gw 10.0.2.2")
    command("ip dns 10.0.2.3")
    contains(command("ip dns"), "10.0.2.3")
    command("ip static 10.0.2.15/32")
    contains(command("ip addr"), "10.0.2.15/32")
    command("ip static 10.0.2.14/31")
    contains(command("ip addr"), "10.0.2.14/31")
    command("ip static")
    contains(command("ping 10.0.2.2 1"), "1 received")
    command("ip route add 198.51.100.0/24 via 10.0.2.2")
    command("arp -s 10.0.2.99 02:00:00:00:99:01")
    contains(command("ip dhcp 1500"), "configuration=bound")
    assert "198.51.100." not in command("ip route")
    assert "10.0.2.99" not in command("ip neigh")
    command("ip static")


def configuration_packets():
    data = (ROOT / "build/network-cli.pcap").read_bytes()
    offset, routed, changed = 24, False, False
    while offset < len(data):
        length = struct.unpack_from("<I", data, offset + 8)[0]
        frame = data[offset + 16:offset + 16 + length]
        offset += 16 + length
        if frame[12:14] != b"\x08\0":
            continue
        ip = frame[14:]
        if ip[9] == 1 and ip[20] == 8:
            routed |= frame[:6] == bytes.fromhex("020000009901") and ip[16:20] == bytes([10, 0, 2, 2])
            changed |= ip[12:16] == bytes([10, 0, 2, 16])
    assert routed, "route/neighbor change did not affect emitted Ethernet frames"
    assert changed, "ifconfig did not change emitted source IPv4 address"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--cpus", type=int, default=2)
    args = parser.parse_args()
    run(args.iso.resolve(), args.cpus)


if __name__ == "__main__":
    main()
