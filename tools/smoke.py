#!/usr/bin/env python3
"""Exercise the actual ring-3 programs through QEMU's serial console."""

import os
from pathlib import Path
import re
import select
import struct
import subprocess
import sys
import time

ROOT = Path(__file__).resolve().parent.parent
USER_ELFS = ROOT / os.environ.get("EMBEDDED_USER_DIR", "target/x86_64-unknown-none/release/embedded")


class Minik:
    def __init__(self, network=True, capture="network-test.pcap", filters=(),
                 cpu="qemu64,+nx,+rdrand", rtc="base=utc", iso=None,
                 disk=None, disk_options="", netdev="user,id=net0", cpus=None,
                 cpu_topology=None, qmp=None, qemu_args=(), devices=(), audio=None):
        cpus = int(os.environ.get("CPUS", "2")) if cpus is None else cpus
        if not isinstance(cpus, int) or not 1 <= cpus <= 255:
            raise ValueError("cpus must be an integer in 1..255")
        self.cpus = cpus
        networking = [
            "-netdev", netdev,
            "-device", "rtl8139,netdev=net0",
            "-object", f"filter-dump,id=capture,netdev=net0,file={ROOT / 'build' / capture}",
            *filters,
        ] if network else ["-nic", "none"]
        storage = [
            "-drive", f"if=none,id=data,format=raw,file={disk},cache=writeback{disk_options}",
            "-device", "virtio-blk-pci,drive=data,disable-modern=on",
        ] if disk is not None else []
        sound = [
            "-audiodev", f"wav,id=minikaudio,path={audio},out.frequency=48000,out.channels=2,out.format=s16",
            "-device", "AC97,audiodev=minikaudio",
        ] if audio is not None else []
        self.process = subprocess.Popen(
            [
                "qemu-system-x86_64",
                "-machine", "pc",
                "-cpu", cpu,
                "-rtc", rtc,
                "-m", "128M",
                "-smp", f"{cpus},{cpu_topology}" if cpu_topology else str(cpus),
                "-display", "none",
                "-chardev", "stdio,id=console,signal=off,mux=on",
                "-serial", "chardev:console",
                "-monitor", "none",
                *(["-qmp", f"unix:{qmp},server=on,wait=off"] if qmp else []),
                "-no-reboot",
                *qemu_args,
                *networking,
                *storage,
                *(argument for device in devices for argument in ("-device", device)),
                *sound,
                "-device", "isa-debug-exit,iobase=0xf4,iosize=0x04",
                "-cdrom", str(iso or os.environ.get("MINIK_TEST_ISO") or ROOT / "build/minik.iso"),
            ],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            bufsize=0,
        )
        self.transcript = bytearray()
        self.pending = bytearray()

    def until(self, text, timeout=30):
        needle = text.encode()
        deadline = time.monotonic() + timeout
        while needle not in self.pending:
            if time.monotonic() >= deadline:
                raise AssertionError(f"timeout waiting for {text!r}")
            ready, _, _ = select.select([self.process.stdout], [], [], 0.1)
            if ready:
                chunk = os.read(self.process.stdout.fileno(), 8192)
                if not chunk:
                    raise AssertionError(f"QEMU exited early: {self.process.poll()}")
                self.transcript.extend(chunk)
                self.pending.extend(chunk)
        end = self.pending.index(needle) + len(needle)
        output = bytes(self.pending[:end])
        del self.pending[:end]
        return output.decode(errors="replace").replace("\r", "")

    def command(self, command, timeout=30):
        self.process.stdin.write(command.encode() + b"\r")
        self.process.stdin.flush()
        output = self.until("minik> ", timeout=timeout)
        if "MINIK PANIC" in output or "user panic:" in output:
            raise AssertionError(output)
        # Discard serial input echo so it cannot satisfy an output assertion.
        return output.split("\n", 1)[1]

    def close(self):
        if self.process.poll() is None:
            self.process.terminate()
            try:
                self.process.wait(timeout=5)
            except subprocess.TimeoutExpired:
                self.process.kill()
                self.process.wait(timeout=5)
        for pipe in (self.process.stdin, self.process.stdout):
            pipe.close()

    def halt(self):
        self.process.stdin.write(b"halt\r")
        self.process.stdin.flush()
        self.until("minik: halted")
        assert self.process.wait(timeout=10) == 33, "unexpected QEMU exit status"


def contains(output, text):
    assert text in output, f"expected {text!r} in:\n{output}"


def free_pages(output):
    match = re.search(r"pages: total=(\d+) free=(\d+) processes=(\d+)", output)
    assert match, output
    assert int(match[1]) > 4096, output
    assert int(match[3]) == 3, output
    contains(output, "allocation: zeroed page, read/write OK")
    return int(match[2])

def verify_packets():
    capture = (ROOT / "build/network-test.pcap").read_bytes()
    assert capture[:4] == b"\xd4\xc3\xb2\xa1", "expected little-endian pcap"
    offset = 24
    requests = replies = arp_requests = arp_replies = 0
    while offset < len(capture):
        _, _, size, _ = struct.unpack_from("<IIII", capture, offset)
        offset += 16
        frame = capture[offset:offset + size]
        assert len(frame) == size
        offset += size
        kind = int.from_bytes(frame[12:14], "big")
        if kind == 0x0806 and len(frame) >= 42:
            operation = int.from_bytes(frame[20:22], "big")
            arp_requests += operation == 1 and frame[38:42] == bytes([10, 0, 2, 2])
            arp_replies += operation == 2 and frame[28:32] == bytes([10, 0, 2, 2])
        elif kind == 0x0800 and len(frame) >= 34:
            ip = frame[14:]
            header = (ip[0] & 15) * 4
            length = int.from_bytes(ip[2:4], "big")
            if ip[9] != 1:
                continue
            for data in (ip[:header], ip[header:length]):
                padded = data + b"\0" if len(data) % 2 else data
                total = sum(struct.unpack("!" + "H" * (len(padded) // 2), padded))
                while total >> 16:
                    total = (total & 0xffff) + (total >> 16)
                assert total == 0xffff, "invalid IPv4/ICMP checksum on the wire"
            icmp = ip[header:length]
            requests += icmp[0] == 8 and ip[16:20] == bytes([10, 0, 2, 2])
            replies += icmp[0] == 0 and ip[12:16] == bytes([10, 0, 2, 2])
    assert arp_requests >= 1 and arp_replies >= 1, "ARP exchange missing"
    assert requests == replies == 105, (requests, replies)


def verify_no_nic():
    guest = Minik(network=False)
    try:
        contains(guest.until("minik> "), "network: unavailable")
        contains(guest.command("ip"), "network interface unavailable")
        contains(guest.command("arp"), "network interface unavailable")
        contains(guest.command("ping 10.0.2.2 1"), "network interface unavailable")
        for command in ("nslookup minik.test", "udp 10.0.2.2 9000 hello", "tcp 10.0.2.2 9001 hello"):
            contains(guest.command(command), "network interface unavailable")
        for command in ("curl http://10.0.2.2/", "browse http://10.0.2.2/"):
            contains(guest.command(command), "network interface unavailable")
        contains(guest.command("echo still-running"), "still-running\n")
        guest.halt()
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        guest.close()


def main():
    guest = Minik()
    try:
        boot = guest.until("minik> ")
        contains(boot, "MINIK 0.1 | Rust x86_64")
        contains(boot, "starting init pid=1 in ring 3")
        contains(boot, "network: RTL8139, IPv4 10.0.2.15/24")
        contains(guest.command("help"), "independent Rust ELF programs")
        contains(guest.command("ls /"), "bin/")
        contains(guest.command("ls /bin"), "ls  ")
        assert guest.command("echo") == "\nminik> "
        contains(guest.command("echo hello-from-userspace"), "\n".join(["hello-from-userspace", "minik> "]))
        contains(guest.command("cat /etc/motd"), "our own Rust kernel")

        processes = guest.command("ps")
        contains(processes, "1 0 waiting init")
        shell_match = re.search(r"(\d+) 1 waiting sh", processes)
        assert shell_match, processes
        shell_pid = int(shell_match[1])
        assert re.search(rf"\d+ {shell_pid} running ps", processes), processes

        assert guest.command("mkdir /tmp/demo") == "minik> "
        assert guest.command("touch /tmp/demo/empty") == "minik> "
        assert guest.command("write /tmp/demo/note our-own-ramfs") == "minik> "
        contains(guest.command("ls /tmp/demo"), "empty  0")
        contains(guest.command("ls /tmp/demo"), "note  13")
        contains(guest.command("cat /tmp/demo/note"), "our-own-ramfsminik> ")
        guest.command("write /tmp/demo/note replaced")
        contains(guest.command("cat /tmp/demo/note"), "replacedminik> ")
        contains(guest.command("mkdir /tmp/demo"), "already exists")
        contains(guest.command("cat /missing"), "not found")
        contains(guest.command("ls /etc/motd"), "not a directory")
        contains(guest.command("write /bin/ls forbidden"), "read-only executable")
        contains(guest.command("cat /tmp/../etc/motd"), "invalid argument")
        contains(guest.command("nonexistent"), "not found")
        contains(guest.command("echo " + "x" * 300), "command too long")

        baseline = free_pages(guest.command("mem"))
        for _ in range(20):
            contains(guest.command("echo reaped"), "reaped\n")
            assert free_pages(guest.command("mem")) == baseline, "process pages leaked"

        probe = guest.command("probe")
        contains(probe, "unknown syscalls rejected")
        contains(probe, "process capacity, exit status, wait and orphan reclamation OK")
        contains(probe, "page boundaries and allocation exhaustion OK")
        assert free_pages(guest.command("mem")) == baseline, "exhausted process pages leaked"
        for command, vector in (("fault", 6), ("fault kernel", 14), ("fault nx", 14)):
            fault = guest.command(command)
            contains(fault, f"fault {vector}")
            contains(fault, f"sh: exit status {128 + vector}")
            assert free_pages(guest.command("mem")) == baseline, "faulted process pages leaked"

        restarted = guest.command("exit")
        contains(restarted, "init: shell exited (0); restarting")
        processes = guest.command("ps")
        contains(processes, "1 0 waiting init")
        new_shell = re.search(r"(\d+) 1 waiting sh", processes)
        assert new_shell and int(new_shell[1]) > shell_pid, processes
        contains(guest.command("cat /tmp/demo/note"), "replacedminik> ")
        assert free_pages(guest.command("mem")) == baseline

        interface = guest.command("ip")
        contains(interface, "eth0: RTL8139 mtu 1500")
        contains(interface, "inet 10.0.2.15/24 netmask 255.255.255.0")
        contains(interface, "gateway 10.0.2.2")
        ping = guest.command("ping")
        contains(ping, "32 bytes from 10.0.2.2: seq=1 ttl=")
        contains(ping, "4 transmitted, 4 received, 0 lost")
        contains(guest.command("arp"), "10.0.2.2  ")
        contains(guest.command("ping 10.0.2.15 1"), "1 transmitted, 1 received, 0 lost")
        # More than one RX-ring length, and repeated use of all four TX slots.
        contains(guest.command("ping 10.0.2.2 100"), "100 transmitted, 100 received, 0 lost")
        counters = re.search(r"RX packets=(\d+) TX packets=(\d+) dropped=(\d+)", guest.command("ip"))
        assert counters and int(counters[1]) >= 105 and int(counters[2]) >= 105, counters
        contains(guest.command("ping 10.0.2.254 1"), "1 transmitted, 0 received, 1 lost")
        contains(guest.command("ping 10.0.2.2 1"), "1 transmitted, 1 received, 0 lost")
        contains(guest.command("ping 999.0.2.2"), "invalid argument")
        contains(guest.command("ping 10.0.2.2 0"), "usage:")
        contains(guest.command("ping 10.0.2.255 1"), "invalid argument")
        contains(guest.command("ping 127.0.0.1 1"), "invalid argument")
        assert free_pages(guest.command("mem")) == baseline, "network commands leaked process memory"

        guest.halt()
        verify_packets()
        verify_no_nic()
        print("PASS: kernel, user space, RAMFS, memory, RTL8139, ARP and real ICMP packets")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace"))
        raise
    finally:
        guest.close()


if __name__ == "__main__":
    main()
