#!/usr/bin/env python3
"""Exercise the experimental Minik std PAL in private native 128 MiB guests."""
import argparse
import hashlib
import json
from pathlib import Path
from smoke import Minik, ROOT, contains, free_pages


def digest(path):
    return hashlib.sha256(path.read_bytes()).hexdigest()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, default=ROOT / "build/rust-std.iso")
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    args = parser.parse_args()
    prefix = args.iso.stem
    guest = Minik(network=False, cpus=args.cpus, iso=args.iso)
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        for _ in range(3):
            output = guest.command("probe", timeout=60)
            contains(output, "MINIK_STD_START")
            contains(output, "MINIK_STD_LIFECYCLE detached=40 destructors=85 runtimes=20 workers=2")
            contains(output, "MINIK_HERDR_PTY live=3 cancel_read_write=3 failed_spawn=40 env=16 shell_raw_self session cwd status resize")
            contains(output, "MINIK_HERDR_REACTOR streams=20 bytes=32768 listeners=3 pending_shutdown=3 limit=8")
            contains(output, "MINIK_STD_OK threads tls destructors condvar once time alloc tokio")
            assert free_pages(guest.command("mem")) == baseline, "std PAL leaked guest pages"
            contains(guest.command("probe abort"), "MINIK_STD_ABORT_EXPECTED")
            assert free_pages(guest.command("mem")) == baseline, "panic-abort leaked guest pages"
        guest.halt()
        print(json.dumps({"result": "PASS", "cpus": args.cpus, "memory_mib": 128,
                          "free_pages_before_and_after": baseline, "iso_sha256": digest(args.iso),
                          "elf_sha256": digest(ROOT / f"build/{prefix}-embedded/probe")}))
    finally:
        (ROOT / f"build/{prefix}-{args.cpus}cpu.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
