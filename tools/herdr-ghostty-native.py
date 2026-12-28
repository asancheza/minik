#!/usr/bin/env python3
"""Run the original Ghostty binding on live native PTYs, not a complete Herdr UI."""
import argparse
import hashlib
import json
from smoke import Minik, ROOT, contains, free_pages


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, choices=(2, 4), required=True)
    args = parser.parse_args()
    iso = ROOT / "build/herdr-ghostty.iso"
    guest = Minik(network=False, cpus=args.cpus, iso=iso)
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        for _ in range(3):
            output = guest.command("probe", timeout=60)
            contains(output,
                     "MINIK_GHOSTTY_NATIVE original_screen live_pty ansi osc7501 resize allocator_threads=2 cleanup")
            assert free_pages(guest.command("mem")) == baseline, "Ghostty leaked guest pages"
            contains(guest.command("probe abort", timeout=60), "MINIK_GHOSTTY_ABORT_EXPECTED")
            assert free_pages(guest.command("mem")) == baseline, "Ghostty panic leaked guest pages"
        guest.halt()
        print(json.dumps({"result": "PASS", "cpus": args.cpus, "memory_mib": 128,
                          "owned_pages": 512, "thread_stack_bytes": 65536,
                          "free_pages_before_and_after": baseline,
                          "iso_sha256": hashlib.sha256(iso.read_bytes()).hexdigest()}))
    finally:
        (ROOT / f"build/herdr-ghostty-{args.cpus}cpu.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
