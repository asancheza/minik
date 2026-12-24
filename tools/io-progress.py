#!/usr/bin/env python3
"""Require user/syscall progress while every vCPU has a held native TCP receive."""
import argparse
import json
import os
import re
import select
import socket
import time

from smoke import Minik, ROOT, free_pages
from servers import unused_port


def run(cpus):
    marker = "io-worker-progress"
    ready = "io-worker-ready"
    done = "io-worker-done"
    worker = (
        f"import sys\nr=sys.stdin.readline\n"
        f"assert r()=='TCP listening on 10.0.2.15:{42000 + cpus - 1} (1 connections)\\n'\n"
        f"print('{ready}')\nassert r().startswith('TCP accepted ')\n"
        f"for i in range(1000000):\n pass\nprint('{marker}')\n"
        f"assert r()=='TCP server closed\\n'\nprint('{done}')\n"
    )
    ports = [unused_port() for _ in range(cpus)]
    assert len(set(ports)) == cpus
    forwards = ",".join(
        f"hostfwd=tcp:127.0.0.1:{port}-10.0.2.15:{42000 + index}"
        for index, port in enumerate(ports)
    )
    guest = Minik(cpus=cpus, capture=f"io-progress-{cpus}.pcap",
                  netdev=f"user,id=net0,{forwards}")
    connections = []
    started_at = 0

    def wait_for(predicate, timeout):
        deadline = time.monotonic() + timeout
        while True:
            output = guest.transcript[started_at:].decode(errors="replace").replace("\r", "")
            if predicate(output):
                return output
            assert time.monotonic() < deadline, f"CPU={cpus} progress timeout:\n{output}"
            readable, _, _ = select.select([guest.process.stdout], [], [], 0.05)
            if readable:
                chunk = os.read(guest.process.stdout.fileno(), 8192)
                assert chunk, f"QEMU exited early: {guest.process.poll()}"
                guest.transcript.extend(chunk)
                guest.pending.extend(chunk)

    try:
        command_line = guest.process.args
        assert command_line[command_line.index("-smp") + 1] == str(cpus)
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        for offset in range(0, len(worker), 96):
            mode = "w" if offset == 0 else "a"
            create = f"python -c open('/tmp/io-worker.py','{mode}').write({worker[offset:offset+96]!r})"
            assert len(create) < 256
            created = guest.command(create)
            assert "Traceback" not in created, created
        stages = [
            f"tcp --listen {42000 + index} 1" + (" 1>&2" if index < cpus - 1 else "")
            for index in range(cpus)
        ]
        stages.append("python /tmp/io-worker.py")
        command = " | ".join(stages)
        assert len(command) < 256
        started_at = len(guest.transcript)
        guest.process.stdin.write(command.encode() + b"\r")
        guest.process.stdin.flush()
        wait_for(lambda output: ready in output
                 and output.count("TCP listening on 10.0.2.15:") >= cpus - 1, 15)
        for port in ports[:-1]:
            connections.append(socket.create_connection(("127.0.0.1", port), timeout=5))
        wait_for(lambda output: output.count("TCP accepted ") >= cpus - 1, 3)
        begin = time.monotonic()
        connections.append(socket.create_connection(("127.0.0.1", ports[-1]), timeout=5))
        output = wait_for(lambda text: re.search(rf"(?:^|\n){marker}\n", text), 2)
        elapsed = time.monotonic() - begin
        assert "Traceback" not in output and "tcp:" not in output.lower(), output
        for connection in connections:
            connection.sendall(b"release")
            connection.shutdown(socket.SHUT_WR)
        for connection in connections:
            connection.settimeout(8)
            echo = bytearray()
            while chunk := connection.recv(4096):
                echo.extend(chunk)
            assert echo == b"release", echo
        result = guest.until("minik> ")
        assert done in result and "sh: exit status" not in result and "Traceback" not in result, result
        assert free_pages(guest.command("mem")) == baseline
        guest.halt()
        result = {
            "cpus": cpus,
            "simultaneous_held_tcp_receives": cpus,
            "worker_seconds_before_any_peer_supplied_data": elapsed,
            "all_echoes_exact": True,
            "exact_resource_baseline": True,
        }
        (ROOT / f"build/io-progress-{cpus}.json").write_text(json.dumps(result, indent=2) + "\n")
        print(f"PASS: {cpus} held receives; user/syscall progress before peer data in {elapsed:.3f}s")
    finally:
        for connection in connections:
            connection.close()
        (ROOT / f"build/io-progress-{cpus}.log").write_bytes(guest.transcript)
        guest.close()


def retirement(cpus):
    port = unused_port()
    guest = Minik(cpus=cpus, capture=f"io-retire-{cpus}.pcap",
                  netdev=f"user,id=net0,hostfwd=tcp:127.0.0.1:{port}-10.0.2.15:43000")
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        for mode, status in (("exit", 37), ("fault", 134)) * 3:
            peer = None
            try:
                guest.process.stdin.write(f"probe io-retire {mode} 43000\r".encode())
                guest.process.stdin.flush()
                guest.until("probe: retirement listening")
                peer = socket.create_connection(("127.0.0.1", port), timeout=5)
                guest.until("probe: retirement receive armed")
                guest.until("retiring; draining pending I/O", timeout=2)
                # The sibling has already exited/faulted, but the DMA-independent
                # receive job must still own its buffers/socket until it drains.
                peer.sendall(b"late-completion")
                result = guest.until("minik> ", timeout=3)
                assert f"sh: exit status {status}" in result, result
                assert "retired receive returned" not in result, result
                assert free_pages(guest.command("mem")) == baseline
                assert "slot-reuse" in guest.command("echo slot-reuse")
            finally:
                if peer:
                    peer.close()
        guest.halt()
        print(f"PASS: CPUs={cpus} repeated sibling exit/fault during held receive; exact resources and slot/socket reuse")
    finally:
        (ROOT / f"build/io-retire-{cpus}.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, choices=(1, 2, 4), nargs="+", default=[1, 2, 4])
    for count in parser.parse_args().cpus:
        run(count)
        retirement(count)
