#!/usr/bin/env python3
"""Two independent Minik guests: native keyboard chat, TCP saved ACK, idle paint."""
import argparse
import hashlib
import json
from pathlib import Path
import runpy
import re
import shutil
import socket
import struct
import tempfile
import time

from smoke import Minik, ROOT, contains, free_pages
from minikwm import Monitor, move, mouse, provision, screenshot, send, upgrade, pixel

terminal = runpy.run_path(str(ROOT / "tools/graphical-terminal.py"))
keys, text = terminal["keys"], terminal["text"]
read_for = runpy.run_path(str(ROOT / "tools/boot-choice.py"))["read_for"]
CLIENT_X, CLIENT_Y, CLIENT_HEIGHT = 161, 100, 600


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def boot(guest, qmp):
    monitor = Monitor(qmp)
    guest.until("minik> ", timeout=120)
    return monitor


def packet(node, mid, value):
    payload = bytes([4]) + b"Peer" + value.encode()
    return b"MNET" + bytes([1, 1]) + struct.pack("<HIQ", 24 + len(payload), node, mid) + bytes(4) + payload


def exchange(port, data, fragments=False, ack=True):
    with socket.create_connection(("127.0.0.1", port), timeout=5) as connection:
        if fragments:
            for chunk in (data[:7], data[7:24], data[24:27], data[27:]):
                connection.sendall(chunk)
                time.sleep(0.05)
        else:
            connection.sendall(data)
        connection.settimeout(6)
        output = bytearray()
        while len(output) < 24:
            part = connection.recv(24 - len(output))
            if not part:
                break
            output.extend(part)
        if ack:
            assert len(output) == 24 and output[:6] == b"MNET\x01\x02", output
        else:
            assert not output, output
        return bytes(output)

def no_sockets(guest):
    output = guest.command("ip sockets --all")
    contains(output, "PID HANDLE PROTO LOCAL PEER STATE RX UDPQ UNACK ERROR")
    assert re.search(r"^\d+ \d+ (TCP|UDP) ", output, re.MULTILINE) is None, output


def main():
    p = argparse.ArgumentParser(description=__doc__)
    p.add_argument("--iso", type=Path, required=True)
    p.add_argument("--host", type=Path, required=True)
    p.add_argument("--client", type=Path, required=True)
    p.add_argument("--cpus", type=int, choices=(2, 4), default=2)
    p.add_argument("--scale", type=int, choices=(1, 2), default=1)
    p.add_argument("--evidence", type=Path, required=True)
    p.add_argument("--ports", type=int, nargs=2, default=[4401, 4402])
    args = p.parse_args()
    args.evidence.mkdir(parents=True, exist_ok=True)
    root = Path(tempfile.mkdtemp(prefix=f"native-{args.scale}-{args.cpus}-", dir=args.evidence)).resolve()
    assert args.host.stat().st_size <= 2 * 1024 * 1024
    assert args.client.stat().st_size <= 1048576
    qemu_args = ["-vga", "std", "-global", "VGA.vgamem_mb=32",
                 "-global", "VGA.xres=2560", "-global", "VGA.yres=1600"] if args.scale == 2 else []
    guests, monitors, baselines, positions = [], [], [], [[640,400], [640,400]]
    disks = []
    snapshots = []
    launch = "/data/minikwm --gui messages --trace --desktop-profile"
    if args.scale == 2:
        launch += " --scale 2"
    try:
        for i in range(2):
            blank, disk = root / f"blank-{i}.img", root / f"chat-{i}.img"
            provision(blank)
            formatter = Minik(iso=args.iso, disk=blank, network=False, cpus=args.cpus,
                              qmp=root / f"format-{i}.sock", qemu_args=qemu_args)
            m = None
            try:
                m = boot(formatter, root / f"format-{i}.sock")
                formatter.halt()
            finally:
                if m:
                    m.close()
                (root / f"format-{i}.log").write_bytes(formatter.transcript)
                formatter.close()
            upgrade(blank, disk, version=4, additions=[
                f"/data/minikwm={args.host}", f"/data/messages={args.client}",
                f"/data/mono-large.bin={ROOT/'apps/assets/mono-large.bin'}",
                f"/data/inter-gray-32.bin={ROOT/'apps/assets/inter-gray-32.bin'}",
            ])
            disks.append(disk)
        for i, port in enumerate(args.ports):
            g = Minik(iso=args.iso, disk=disks[i], cpus=args.cpus,
                      qmp=root / f"guest-{i}.sock", qemu_args=qemu_args,
                      capture=str(root / f"guest-{i}.pcap"),
                      netdev=f"user,id=net0,hostfwd=tcp:127.0.0.1:{port}-:4040")
            guests.append(g)
            monitors.append(boot(g, root / f"guest-{i}.sock"))
            contains(g.command("ip"), "10.0.2.15")
            baselines.append(free_pages(g.command("mem")))
            send(g, launch)
            g.until("gui: spawned pid=", timeout=120)
            g.until("gui: frame pid=", timeout=120)
            g.until("\n", timeout=120)

        def click(i, x, y, client=True):
            if client:
                x, y = CLIENT_X + x, CLIENT_Y + y
            pos = positions[i]
            move(monitors[i], (x-pos[0])*args.scale, (y-pos[1])*args.scale)
            pos[:] = [x, y]
            mouse(monitors[i], button=True)
            mouse(monitors[i], button=False)

        def type_native(i, value):
            for char in value:
                text(monitors[i], char)
                if char != "\r":
                    guests[i].until("messages: editor update ", timeout=60)
                    guests[i].until("\n", timeout=60)

        def capture(i, name, value=None, own=False, row=0, composer=False, peers=False):
            # No input to the receiving guest: Paint must come from its real TCP mutation.
            read_for(guests[i], 1)
            font = terminal["native_font"](12 * args.scale)
            mismatch = None
            for _ in range(40):
                image = screenshot(monitors[i], root / f"{name}.ppm")
                assert image[:2] == (1280*args.scale, 800*args.scale)
                if value:
                    mismatch = None
                    # The production client starts in the default dark theme.
                    bg = (30,58,95) if peers else (37,99,235) if own and not composer else (31,41,55)
                    ink = (255,255,255) if own and not composer else (241,245,249)
                    left, top = ((CLIENT_X + 54, CLIENT_Y + 74) if peers
                                 else (CLIENT_X + 12, CLIENT_Y + CLIENT_HEIGHT - 108) if composer
                                 else (CLIENT_X + (36 if own else 16), CLIENT_Y + 124 + row * 40))
                    checks = [(value, left, top, bg, ink)]
                    if name in ("A-saved-ack", "B-saved-ack"):
                        checks.append(("Delivered: peer accepted and saved",
                                       CLIENT_X + 12, CLIENT_Y + CLIENT_HEIGHT - 58,
                                       (17,24,39), (148,163,184)))
                    elif name in ("A-idle-native-receive", "B-idle-native-receive"):
                        checks.append(("Peer message saved; ACK transmitted",
                                       CLIENT_X + 12, CLIENT_Y + CLIENT_HEIGHT - 58,
                                       (17,24,39), (148,163,184)))
                    for label, left, top, bg, ink in checks:
                        for col, char in enumerate(label):
                            for y, coverage in enumerate(font[char]):
                                for x, alpha in enumerate(coverage):
                                    if alpha == 0:
                                        continue
                                    actual = pixel(image, (left+col*8)*args.scale+x, top*args.scale+y)
                                    expected = tuple((b*(255-alpha)+f*alpha+127)//255
                                                     for b,f in zip(bg,ink))
                                    if actual != expected:
                                        mismatch = (label,char,x,y,actual,expected)
                                        break
                                if mismatch:
                                    break
                            if mismatch:
                                break
                        if mismatch:
                            break
                    if mismatch:
                        read_for(guests[i], 0.2)
                        continue
                snapshots.append({"guest": i, "name": name, "text": value, "own": own,
                                  "row": row, "composer": composer, "peers": peers})
                return
            raise AssertionError(mismatch)

        for i in range(2):
            click(i, 240, 20)
            type_native(i, f"{i+1} 4040 {'Alice' if i == 0 else 'Bob'}\r")
            guests[i].until("messages: Identity saved", timeout=120)
            click(i, 32, 292)
            type_native(i, f"{2-i} 10.0.2.2 {args.ports[1-i]} {'Bob' if i == 0 else 'Alice'}\r")
            guests[i].until("messages: Peer saved", timeout=120)
            click(i, 32, 80)
        for g in guests:
            read_for(g, 2)
        for g in guests:
            before = len(g.transcript)
            read_for(g, 2)
            assert b"gui: frame pid=" not in g.transcript[before:], "idle client frame flood"
        # Both payloads originate from real PS/2 native composers in different guests.
        type_native(0, "hello bob\r")
        guests[0].until("messages: delivered node=2 id=1", timeout=120)
        guests[1].until("messages: accepted node=1 id=1 records=1", timeout=120)
        capture(1, "B-idle-native-receive", "hello bob")
        capture(0, "A-saved-ack", "hello bob", own=True)
        type_native(1, "hello alice\r")
        guests[1].until("messages: delivered node=1 id=1", timeout=120)
        guests[0].until("messages: accepted node=2 id=1 records=2", timeout=120)
        capture(0, "A-idle-native-receive", "hello alice", row=1)
        capture(1, "B-saved-ack", "hello alice", own=True, row=1)
        click(0, 120, 20)
        capture(0, "A-conversations", "Bob", peers=True)
        click(0, 32, 80)
        # Synthetic adversarial host packets are separate from bidirectional native proof.
        data = packet(1, 900, "partial frame")
        ack = exchange(args.ports[1], data, fragments=True)
        assert struct.unpack_from("<IQ", ack, 8) == (2,900)
        guests[1].until("messages: accepted node=1 id=900 records=3", timeout=120)
        capture(1, "B-fragmented", "partial frame", row=2)
        exchange(args.ports[1], data)
        guests[1].until("messages: accepted node=1 id=900 records=3", timeout=120)
        exchange(args.ports[1], packet(1,900,"conflict"), ack=False)
        exchange(args.ports[1], packet(99,901,"unknown"), ack=False)
        malformed = bytearray(packet(1,902,"invalid"))
        malformed[4] = 9
        exchange(args.ports[1], malformed, ack=False)
        malformed[4] = 1
        malformed[6:8] = struct.pack("<H", 65535)
        exchange(args.ports[1], malformed, ack=False)
        invalid_utf8 = bytearray(packet(1,903,"invalid"))
        invalid_utf8[-1] = 255
        exchange(args.ports[1], invalid_utf8, ack=False)
        exchange(args.ports[1], packet(1,904,"utf8 \u00f1\U0001f30d"))
        guests[1].until("messages: accepted node=1 id=904 records=4", timeout=120)
        capture(1, "B-utf8-preserved-fallback", "utf8 ??", row=3)
        # Stop B's app, retain its disk; A explicitly fails then retries after B reopens.
        keys(monitors[1], "f10")
        guests[1].until("minik> ", timeout=120)
        assert free_pages(guests[1].command("mem")) == baselines[1]
        no_sockets(guests[1])
        type_native(0, "peer was down\r")
        guests[0].until("Delivery attempt failed; saved", timeout=120)
        time.sleep(5)
        send(guests[1], launch)
        guests[1].until("gui: spawned pid=", timeout=120)
        click(0, 125, CLIENT_HEIGHT - 25)
        guests[0].until("messages: delivered node=2 id=2", timeout=120)
        guests[1].until("messages: accepted node=1 id=2 records=5", timeout=120)
        capture(1, "B-reopened-retry", "peer was down", row=4)
        # Save a real unsent draft, close guarded host, restart both guest processes/disks.
        type_native(0, "retained draft")
        for i in range(2):
            keys(monitors[i], "f10")
            guests[i].until("minik> ", timeout=120)
            assert free_pages(guests[i].command("mem")) == baselines[i]
            no_sockets(guests[i])
            guests[i].halt()
            monitors[i].close()
            monitors[i] = None
            (root / f"before-reboot-{i}.log").write_bytes(guests[i].transcript)
            guests[i].close()
            guests[i] = None
        for i, port in enumerate(args.ports):
            g = Minik(iso=args.iso, disk=disks[i], cpus=args.cpus,
                      qmp=root / f"reboot-{i}.sock", qemu_args=qemu_args,
                      capture=str(root / f"reboot-{i}.pcap"),
                      netdev=f"user,id=net0,hostfwd=tcp:127.0.0.1:{port}-:4040")
            guests[i] = g
            monitors[i] = boot(g, root / f"reboot-{i}.sock")
            baseline = free_pages(g.command("mem"))
            send(g, launch)
            g.until("gui: spawned pid=", timeout=120)
            g.until("gui: frame pid=", timeout=120)
            g.until("\n", timeout=120)
            capture(i, f"reboot-history-{i}", "hello bob", own=(i == 0))
            if i == 0:
                capture(i, "reboot-retained-draft", "retained draft", composer=True)
            keys(monitors[i], "f10")
            g.until("minik> ", timeout=120)
            assert free_pages(g.command("mem")) == baseline
            no_sockets(g)
            g.halt()
        # Destructive storage rejection tests use a distinct copy of an already stopped disk.
        storage_disk = root/"storage-tests.img"
        shutil.copyfile(disks[1], storage_disk)
        storage = Minik(iso=args.iso, disk=storage_disk, network=False, cpus=args.cpus,
                        qmp=root/"storage.sock", qemu_args=qemu_args)
        storage_monitor = None
        try:
            storage_monitor = boot(storage, root/"storage.sock")
            baseline = free_pages(storage.command("mem"))
            output = storage.command("/data/messages --storage-probe", timeout=120)
            for marker in ["storage readonly rollback and retained draft PASS",
                           "corrupt history preserved and blocked PASS",
                           "oversized history bounded rejection PASS"]:
                contains(output, marker)
            assert free_pages(storage.command("mem")) == baseline
            storage.halt()
        finally:
            (root/"storage.log").write_bytes(storage.transcript)
            if storage_monitor:
                storage_monitor.close()
            storage.close()
        result = {
            "cpus_each": args.cpus, "memory_mib_each": 128, "scale": args.scale,
            "host_integration": "production Messages registry; guarded close and idle paint exercised",
            "sdk_source_sha256": {
                name: digest(ROOT / "packages/gui/src" / name)
                for name in ("lib.rs", "client.rs")
            },
            "iso_sha256": digest(args.iso), "host_sha256": digest(args.host),
            "client_sha256": digest(args.client), "host_bytes": args.host.stat().st_size,
            "client_bytes": args.client.stat().st_size, "loopback_ports": args.ports,
            "snapshots": snapshots, "baseline_free_pages": baselines,
            "disk_sha256": [digest(d) for d in disks],
            "source_sha256": {str(f.relative_to(ROOT)): digest(f) for f in [
                ROOT/"apps/src/messages.rs", ROOT/"apps/src/messages_view.rs",
                ROOT/"apps/src/messages_native.rs", ROOT/"apps/src/bin/messages.rs",
                ROOT/"tools/messages-native.py"]},
            "png_sha256": {f.name: digest(f) for f in root.glob("*.png")},
            "pcap_sha256": {f.name: digest(f) for f in root.glob("*.pcap")},
            "storage_rejections": ["readonly", "corrupt", "oversize"],
            "arena": re.findall(r"owned arena bytes=(\d+) pages=(\d+)",
                                (root/"before-reboot-0.log").read_text(errors="replace")),
        }
        (root/"proof.json").write_text(json.dumps(result, indent=2)+"\n")
        print(f"PASS native two-guest Messages {root}")
    finally:
        for i,g in enumerate(guests):
            if g:
                (root/f"serial-{i}.log").write_bytes(g.transcript)
                g.close()
        for m in monitors:
            if m:
                m.close()


if __name__ == "__main__":
    main()
