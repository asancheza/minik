#!/usr/bin/env python3
"""One genuine held read/config IRQ/diagnostics-first stale-success regression."""
import argparse
import runpy
import tempfile
from pathlib import Path

from smoke import Minik, ROOT, free_pages


def run(iso, expect_stale_success):
    fixture = runpy.run_path(str(ROOT / "tools/io-disk-progress.py"))
    payload = "IRQ-READ-MUST-NOT-RETURN"
    with tempfile.TemporaryDirectory(prefix="irq-read-health-", dir=ROOT / "build") as directory:
        root = Path(directory)
        image = root / "data.img"
        runpy.run_path(str(ROOT / "tools/disk-image.py"))["provision"](image)
        guest = Minik(cpus=1, network=False, disk=f"blkdebug::{image}",
                      qmp=root / "qmp.sock", iso=iso)
        monitor = None
        try:
            guest.until("minik> ", timeout=90)
            assert guest.command(f"write /data/irq-read {payload}") == "minik> "
            baseline = free_pages(guest.command("mem"))
            monitor = fixture["Monitor"](root / "qmp.sock")
            breakpoint = monitor.hmp('qemu-io data "break read_aio held-read"')
            assert "Could not" not in breakpoint and "Error" not in breakpoint, breakpoint
            start = len(guest.transcript)
            guest.process.stdin.write(b"cat /data/irq-read\r")
            guest.process.stdin.flush()
            guest.until("blkdebug: Suspended request 'held-read'")
            monitor.hmp('qemu-io data "wait_break held-read"')
            # Both stop and resize drain backend I/O. The isolated test-only
            # FD_READ gate preserves its continuation within the original bound.
            monitor.hmp('qemu-io data "resume held-read"')
            monitor.command("block_resize", {"device": "data", "size": image.stat().st_size + 512})
            output = guest.until("minik> ", timeout=10)
            assert "irq-read-test: diagnostic info=-81; config consumed" in output, output
            assert "real DMA completed but read continuation unconsumed" in output, output
            if expect_stale_success:
                assert payload in output and "storage I/O failed" not in output, output
                label = "CONTROL reproduced stale read success after permanent diagnostic failure"
            else:
                assert payload not in output and "storage I/O failed (-81)" in output, output
                label = "PASS permanent diagnostic failure rejects completed/unconsumed real read"
            health = guest.command("disk")
            assert "sectors=0" in health, health
            if not expect_stale_success:
                assert "error=-81" in health, health
            final = free_pages(guest.command("mem"))
            assert final == baseline, (baseline, final)
            evidence = guest.command("probe irq")
            assert "disk-status=3" in evidence, evidence
            assert b"Resuming request 'held-read'" in guest.transcript[start:]
            if expect_stale_success:
                shutdown = guest.command("halt")
                assert "no persistence acknowledged" in shutdown, shutdown
                assert "halt returned: storage I/O failed (-81)" in shutdown, shutdown
            else:
                assert "mounted=0" in health, health
                shutdown_start = len(guest.transcript)
                guest.halt()
                shutdown = guest.transcript[shutdown_start:].decode(errors="replace")
            print(label)
            print(output.strip())
            print(f"free pages: before={baseline} after={final}")
            print(health.strip())
            print(evidence.strip())
            print(shutdown.strip())
        except Exception:
            print(guest.transcript.decode(errors="replace"))
            raise
        finally:
            name = "control" if expect_stale_success else "fixed"
            (ROOT / f"build/irq-read-health-{name}.log").write_bytes(guest.transcript)
            if monitor:
                monitor.close()
            guest.close()


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--iso", type=Path, required=True,
                        help="isolated ISO built with irq-read-test, never the normal image")
    parser.add_argument("--expect-stale-success", action="store_true",
                        help="explicit old-loop control; not a correctness/performance success")
    args = parser.parse_args()
    run(args.iso, args.expect_stale_success)
