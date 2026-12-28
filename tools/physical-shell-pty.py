#!/usr/bin/env python3
"""Check real Console/PTY shell nesting, child cancellation and resource recovery."""
import argparse
import hashlib
import json
from pathlib import Path
import re

from smoke import Minik, contains, free_pages


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def verify(iso, output, cpus):
    guest = Minik(network=False, iso=iso, cpus=cpus)
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        direct = guest.command("sh -c 'exit 7'")
        assert direct.count("sh: exit status 7") == 1, direct
        for command in (
            "ls /tmp/physical-status-missing 2>/tmp/physical-status-error",
            "echo status | ls /tmp/physical-status-missing",
        ):
            reply = guest.command(command)
            assert reply.count("sh: exit status 1") == 1, reply
        guest.command("rm /tmp/physical-status-error")
        for index in range(10):
            marker = f"PTY_TYPEAHEAD_DONE_{index}"
            guest.process.stdin.write(f"mem\recho {marker}\r".encode())
            guest.process.stdin.flush()
            guest.until(marker)
            guest.until(marker)
            guest.until("minik> ")
        contains(guest.command("probe io"), "descriptor offsets")
        for _ in range(2):
            contains(guest.command("control run 1000 1000 0 sh"), "Minik shell.")
            contains(guest.command("control id"), "uid=1000 gid=1000")
            guest.command("terminal cooked")
            for ending in (b"\x04", b"\x03"):
                guest.process.stdin.write(b"cat -\rnative-live-child\r")
                guest.process.stdin.flush()
                guest.until("native-live-child")
                guest.until("native-live-child")
                guest.process.stdin.write(ending)
                guest.process.stdin.flush()
                guest.until("minik> ")
                contains(guest.command("echo parent-survived"), "parent-survived\n")
                contains(guest.command("control id"), "uid=1000 gid=1000")
            guest.command("exit")
            contains(guest.command("control id"), "uid=0 gid=0")
            contains(guest.command("control jail / 1000 1000 0 sh"), "Minik shell.")
            guest.command("write /tmp/pty-jail-identity owned")
            contains(guest.command("control stat /tmp/pty-jail-identity"), "uid=1000 gid=1000")
            contains(guest.command("pwd"), "/\n")
            contains(guest.command("echo jailed-live | cat"), "jailed-live\n")
            guest.command("exit")
            contains(guest.command("control id"), "uid=0 gid=0")
            guest.command("rm /tmp/pty-jail-identity")
            assert free_pages(guest.command("mem")) == baseline, "shell/PTY frames leaked"
        contains(guest.command("probe io"), "descriptor offsets")
        assert free_pages(guest.command("mem")) == baseline
        guest.halt()
        stacks = [list(map(int, row)) for row in re.findall(
            rb"CPU (\d+) dispatch stack used=(\d+) budget=(\d+) margin=(\d+)",
            guest.transcript)]
        assert sorted(row[0] for row in stacks) == list(range(cpus)), stacks
        assert all(budget == 65536 and used + margin == budget and margin >= 8192
                   for _, used, budget, margin in stacks), stacks
        assert b"MINIK PANIC" not in guest.transcript
        return dict(cpus=cpus, ram_mib=128, cycles=2, reclaimed_pages=baseline,
                    dispatch_stacks=stacks, halt=True,
                    transcript_sha256=hashlib.sha256(guest.transcript).hexdigest())
    except Exception:
        print(guest.transcript.decode(errors="replace"))
        raise
    finally:
        (output / f"serial-{cpus}.log").write_bytes(guest.transcript)
        guest.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    args.output.mkdir(parents=True, exist_ok=False)
    identity = digest(args.iso)
    results = [verify(args.iso, args.output, cpus) for cpus in (2, 4)]
    assert digest(args.iso) == identity, "tested image changed"
    (args.output / "manifest.json").write_text(json.dumps(dict(
        iso_sha256=identity, driver_sha256=digest(Path(__file__)), results=results
    ), indent=2) + "\n")
    print("PASS physical/PTY shells: UID/jail, live I/O, EOF/Ctrl-C, prompt, access modes, "
          "two cycles, exact frames, all-CPU 64KiB guards, 2/4 CPUs and 128MiB")


if __name__ == "__main__":
    main()
