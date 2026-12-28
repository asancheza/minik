#!/usr/bin/env python3
"""Boot native xHCI enumeration with QEMU USB devices, never physical passthrough."""
import argparse
import re
import sys

from smoke import Minik, ROOT, contains, free_pages


def verify(iso, cpus, name, devices, count=None, protocols=()):
    guest = Minik(iso=iso, cpus=cpus, devices=devices, capture=f"usb-{cpus}-{name}.pcap")
    try:
        boot = guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        for _ in range(3):
            output = guest.command("usb")
            if count is None:
                contains(output, "usb: xHCI unavailable")
                contains(boot, "usb: unavailable")
            else:
                contains(output, f"devices={count}")
                contains(output, "released-dma-pages=8")
                contains(output, "controller stopped; devices NOT configured")
                rows = re.findall(
                    r"port=(\d+) speed=(\d+) vid=([0-9a-f]+) pid=([0-9a-f]+) "
                    r"usb=([0-9a-f]+) device-class=([0-9a-f]+) "
                    r"interface=([0-9a-f]+)/([0-9a-f]+)/([0-9a-f]+) "
                    r"endpoints=(\d+) configuration=(\d+) error=(-?\d+) completion=(\d+)",
                    output,
                )
                assert len(rows) == count, output
                assert all(int(row[11]) == 0 for row in rows), output
                assert all(int(row[2], 16) != 0 and int(row[10]) != 0 for row in rows), output
                assert len({row[0] for row in rows}) == count, output
                if protocols:
                    assert sorted((int(r[6], 16), int(r[8], 16)) for r in rows) == sorted(protocols), output
            probe = guest.command("probe usb")
            contains(probe, "arguments and bounds OK" if count is None else "checked copies, arguments and inventory bounds OK")
            assert free_pages(guest.command("mem")) == baseline, "USB snapshot commands leaked frames"
        contains(guest.command("usb unsupported"), "usage: usb")
        contains(guest.command("control jail /bin 1001 77 0 /usb"), "error -140")
        contains(guest.command("echo usb-serial-still-live"), "usb-serial-still-live\n")
        contains(guest.command("ping 10.0.2.2 1"), "1 transmitted, 1 received, 0 lost")
        contains(guest.command("probe threads", timeout=120), "equal page baselines OK")
        assert free_pages(guest.command("mem")) == baseline, "USB guest regression leaked frames"
        guest.halt()
        print(f"PASS: USB {name}, CPUs={cpus}, real descriptors/ABI/serial/network/threads")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        (ROOT / f"build/usb-{cpus}-{name}.log").write_bytes(guest.transcript)
        guest.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", required=True)
    parser.add_argument("--cpus", type=int, nargs="+", choices=(1, 2, 4), default=(1, 2, 4))
    args = parser.parse_args()
    for cpus in args.cpus:
        verify(args.iso, cpus, "absent", ())
        verify(args.iso, cpus, "empty", ("qemu-xhci,id=xhci",), 0)
        verify(args.iso, cpus, "hid", (
            "qemu-xhci,id=xhci",
            "usb-kbd,bus=xhci.0,port=1",
            "usb-mouse,bus=xhci.0,port=2",
        ), 2, ((3, 1), (3, 2)))
        verify(args.iso, cpus, "network-descriptors", (
            "qemu-xhci,id=xhci",
            "usb-net,bus=xhci.0,port=1",
        ), 1)
        verify(args.iso, cpus, "eight-devices", (
            "qemu-xhci,id=xhci,p2=8,p3=8",
            *(f"usb-kbd,bus=xhci.0,port={port}" for port in range(1, 9)),
        ), 8, ((3, 1),) * 8)
        verify(args.iso, cpus, "unsupported-topology", ("qemu-xhci,p2=15,p3=15",))
        verify(args.iso, cpus, "unsupported-controller", ("nec-usb-xhci",))
        verify(args.iso, cpus, "duplicate", ("qemu-xhci,id=xhci", "qemu-xhci,id=second"))


if __name__ == "__main__":
    main()
