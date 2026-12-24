#!/usr/bin/env python3
"""Actual guest timer preemption and native shared-memory thread regression."""
import sys
from smoke import Minik, ROOT, contains, free_pages


def main():
    guest = Minik(capture="threads-test.pcap")
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        for _ in range(3):
            output = guest.command("probe threads")
            for expected in (
                "syscall-free timer progress",
                "mutex and join/deadlock bounds OK",
                "shared descriptors/offsets/sockets and blocking pipes OK",
                "equal page baselines OK",
            ):
                contains(output, expected)
            assert free_pages(guest.command("mem")) == baseline, "thread pages leaked"
        contains(guest.command("echo scheduler-still-running"), "scheduler-still-running\n")
        guest.halt()
        print("PASS: user timer preemption, sleep, native threads/join/futex/mutex, "
              "shared resources, exhaustion and repeated fault/exit page baselines")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        (ROOT / "build/threads-test.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
