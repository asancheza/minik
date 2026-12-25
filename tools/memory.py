#!/usr/bin/env python3
"""Demand paging and exact recovery in a diskless 128 MiB native guest."""
from smoke import Minik, ROOT, free_pages


for cpus in (1, 2, 4):
    guest = Minik(cpus=cpus, network=False)
    try:
        guest.until("minik> ")
        baseline = free_pages(guest.command("mem"))
        for _ in range(2):
            output = guest.command("probe memory", timeout=120)
            assert "memory: demand/768-pages/copy/protection/quota/rollback/recovery OK" in output, output
            assert "ERROR" not in output, output
            assert "error=-141" in output, "quota page-fault reason was not reported"
            assert free_pages(guest.command("mem")) == baseline
        guest.halt()
        print(f"PASS demand memory: CPUs={cpus}, 128 MiB, exact recovery twice")
    except Exception:
        print(guest.transcript.decode(errors="replace"))
        raise
    finally:
        (ROOT / f"build/memory-{cpus}.log").write_bytes(guest.transcript)
        guest.close()
