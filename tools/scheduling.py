#!/usr/bin/env python3
"""Native sibling job progress/retirement and additive scheduling ABI regression."""
import argparse
import socket

from smoke import Minik, ROOT, free_pages


def run(cpus):
    with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as first, \
            socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as second:
        first.bind(("127.0.0.1", 0))
        second.bind(("127.0.0.1", 0))
        ports = [first.getsockname()[1], second.getsockname()[1]]
    forwarding = ",".join(
        f"hostfwd=udp:127.0.0.1:{port}-10.0.2.15:{45000 + index}"
        for index, port in enumerate(ports)
    )
    guest = Minik(cpus=cpus, netdev=f"user,id=net0,{forwarding}")
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        output = guest.command("probe scheduling")
        assert "scheduler classes, latency and default inheritance OK" in output, output
        assert free_pages(guest.command("mem")) == baseline
        for mode, status in (("progress", None), ("exit", 37), ("fault", 134)) * 2:
            guest.process.stdin.write(f"probe scheduling-siblings 45000 {mode}\r".encode())
            guest.process.stdin.flush()
            guest.until("probe: sibling receives armed", timeout=2)
            if mode == "progress":
                with socket.socket(socket.AF_INET, socket.SOCK_DGRAM) as peer:
                    peer.sendto(b"B", ("127.0.0.1", ports[1]))
                    output = guest.until("probe: second sibling completed before first release", timeout=2)
                    assert "FAILED" not in output, output
                    peer.sendto(b"A", ("127.0.0.1", ports[0]))
                output = guest.until("minik> ", timeout=3)
                assert "sibling concurrency and exact joins OK" in output, output
            else:
                output = guest.until("minik> ", timeout=3)
                assert "retiring; draining pending I/O" in output, output
                assert f"sh: exit status {status}" in output, output
                assert "retired sibling never returns" not in output, output
            assert "FAILED" not in output, output
            assert free_pages(guest.command("mem")) == baseline
        guest.halt()
    finally:
        (ROOT / f"build/scheduling-{cpus}.log").write_bytes(guest.transcript)
        guest.close()
    print(f"PASS: {cpus} CPUs, independent held sibling handles, drain-all exit/fault, exact resources")


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, nargs="+", choices=(1, 2, 4), default=(1, 2, 4))
    args = parser.parse_args()
    for cpus in args.cpus:
        run(cpus)


if __name__ == "__main__":
    main()
