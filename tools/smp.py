#!/usr/bin/env python3
"""Native AP/user execution and lifetime regression, never a speedup benchmark."""
import argparse
import re
import sys

from smoke import Minik, ROOT, contains, free_pages


def verify(cpus, repeats, cpu_topology=None):
    label = f"{cpus}-sparse" if cpu_topology else str(cpus)
    guest = Minik(cpus=cpus, capture=f"smp-{label}.pcap", cpu_topology=cpu_topology)
    try:
        contains(guest.until("minik> "), f"smp: {cpus} CPUs")
        baseline = free_pages(guest.command("mem"))
        for _ in range(repeats):
            output = guest.command(f"probe smp {cpus}", timeout=120)
            contains(output, f"CPUs={cpus} user-CPUID-mask={hex((1 << cpus) - 1)}")
            contains(output, "user-copy validation does not rendezvous peers OK")
            contains(output, "exact stack baselines OK")
            contains(output, "TLB revocation and exact resource baselines OK")
            assert "FAILED" not in output, output
            rows = re.findall(
                r"cpu=(\d+) lapic=(\d+) entries=(\d+) timers=(\d+) ipis=(\d+) dispatches=(\d+)",
                output,
            )
            assert len(rows) == cpus, output
            assert len({row[1] for row in rows}) == cpus, rows
            if cpu_topology:
                assert {int(row[1]) for row in rows} != set(range(cpus)), rows
            assert all(int(row[2]) > 0 and int(row[3]) > 0 and int(row[5]) > 0 for row in rows)
            if cpus > 1:
                assert all(int(row[4]) > 0 for row in rows), rows
            assert free_pages(guest.command("mem")) == baseline, "SMP process frames leaked"
        # All CPUs can be idle; serial input, sleep and pipe/futex wakeups must
        # still restart work. The native thread suite covers the latter paths.
        contains(guest.command("probe threads"), "equal page baselines OK")
        assert free_pages(guest.command("mem")) == baseline
        contains(guest.command("echo smp-idle-wakeup"), "smp-idle-wakeup\n")
        guest.halt()
        print(f"PASS: {label} CPUs/128 MiB: hardware user CPU mask, timers/IPIs, "
              "mapping/teardown/reuse, hierarchy and exact resource baselines")
    except Exception:
        sys.stderr.write(guest.transcript.decode(errors="replace")[-24000:])
        raise
    finally:
        (ROOT / f"build/smp-{label}.log").write_bytes(guest.transcript)
        guest.close()


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", type=int, nargs="+", choices=(1, 2, 4), default=(1, 2, 4))
    parser.add_argument("--repeats", type=int, default=2)
    args = parser.parse_args()
    if args.repeats < 1:
        parser.error("--repeats must be positive")
    for cpus in args.cpus:
        verify(cpus, args.repeats)
    if 4 in args.cpus:
        verify(4, args.repeats, cpu_topology="sockets=2,cores=3,threads=1,maxcpus=6")
    guest = Minik(cpus=5, network=False)
    try:
        guest.until("unsupported CPU count 5; supported 1..=4")
        print("PASS: unsupported 5-CPU topology fails explicitly before AP startup")
    finally:
        (ROOT / "build/smp-unsupported.log").write_bytes(guest.transcript)
        guest.close()


if __name__ == "__main__":
    main()
