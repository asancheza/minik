#!/usr/bin/env python3
"""Actual guest identities, permissions and hierarchical resource enforcement."""
import sys
from smoke import Minik, ROOT, contains, free_pages


def main():
    guest = Minik(network=False)
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        contains(guest.command("control id"), "uid=0 gid=0 group=1")
        # A file with no execute bits is not executable, even for root.
        assert guest.command("control chmod 644 /bin/echo") == "minik> "
        contains(guest.command("echo forbidden"), "permission denied")
        contains(guest.command("probe permissions"), "path/FD capabilities OK")
        assert guest.command("control chmod 755 /bin/echo") == "minik> "
        for _ in range(3):
            contains(guest.command("probe groups"), "zombie/fault/wait release and group handles OK")
            assert free_pages(guest.command("mem")) == baseline, "quota tests leaked physical pages"
        contains(guest.command("probe groups-cpu"), "bounded idle replenishment OK")
        assert free_pages(guest.command("mem")) == baseline, "CPU tests leaked physical pages"
        contains(guest.command("echo groups-still-running"), "groups-still-running\n")
        guest.halt()
        print("PASS: identities, filesystem permissions/capabilities and real hierarchical "
              "frame/task/CPU limits, rollback, cleanup and replenishment")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        (ROOT / "build/groups-test.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
