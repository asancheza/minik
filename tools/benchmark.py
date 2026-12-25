#!/usr/bin/env python3
"""Native ring-3 CPU and real MinikFS I/O; raw samples, no invented utilization."""
import argparse
import hashlib
import json
import math
import os
from pathlib import Path
import re
import runpy
import shutil
import statistics
import subprocess
import tempfile

from smoke import Minik, ROOT, contains

seed = runpy.run_path(str(ROOT / "tools/filesystem-crash.py"))["seed"]


def checksum(length):
    value = 0xcbf29ce484222325
    for i in range(length):
        value = ((value ^ ((i % 4096) % 251)) * 0x100000001b3) & ((1 << 64) - 1)
    return value


def cpu_checksum():
    value = 0xcbf29ce484222325
    for i in range(8_000_000):
        value = ((value ^ (i & 255)) * 0x100000001b3) & ((1 << 64) - 1)
    return value


def summarize(samples):
    times = sorted(s["elapsed_ms"] for s in samples)
    return {
        "median_batch_ms": statistics.median(times),
        "p95_batch_ms": times[math.ceil(.95 * len(times)) - 1],
        "aggregate_bytes_per_second": sum(s["bytes"] for s in samples) * 1000 / sum(times),
        "aggregate_cpu_iterations_per_second": sum(s["cpu_iterations"] for s in samples) * 1000 / sum(times),
    }


def run(iso, cpus, mode, disk, log, expected_cpu):
    guest = Minik(network=False, iso=iso, disk=disk, cpus=cpus)
    try:
        contains(guest.until("minik> "), "/data mounted (v4")
        output = guest.command(f"probe {mode} {cpus}", timeout=30)
        assert "sh: exit status" not in output, output
        rows = re.findall(r"^BENCH (bench-\S+) ((?:\d+ ?){11})$", output, re.M)
        assert len(rows) == 7, output
        samples = []
        for name, numbers in rows:
            sample, workers, elapsed, size, digest, hits, misses, reads, writes, flushes, frames = map(int, numbers.split())
            assert name == mode and workers == cpus and elapsed > 0
            if mode != "bench-cpu":
                length = 16384 if mode == "bench-hot" else 131072
                assert size == length * 4 and digest == checksum(length)
            samples.append(dict(sample=sample, workers=workers, elapsed_ms=elapsed,
                                bytes=size, checksum=digest, cache_hits=hits, cache_misses=misses,
                                device_reads=reads, device_writes=writes, device_flushes=flushes,
                                free_frames=frames, cpu_iterations=8_000_000 * workers if mode == "bench-cpu" else 0))
        assert [s["sample"] for s in samples] == list(range(7))
        assert len({s["free_frames"] for s in samples}) == 1
        if mode == "bench-cpu":
            digests = list(map(int, re.findall(r"^BENCH_CPU_CHECKSUM (\d+)$", output, re.M)))
            assert digests == [expected_cpu] * (7 * cpus), output
        cache = list(map(int, re.search(r"^BENCH_CACHE (\d+) (\d+) (\d+) (\d+)$", output, re.M).groups()))
        guest.halt()
        return dict(cpus=cpus, workload=mode, cache_enabled=cache[0],
                    cache_capacity_bytes=cache[1], cache_static_bytes=cache[2],
                    samples=samples, summary=summarize(samples))
    finally:
        guest.close()
        log.write_bytes(guest.transcript)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpus", nargs="+", type=int, choices=(1, 2, 4), default=[1, 2, 4])
    parser.add_argument("--iso", type=Path, default=ROOT / "build/minik.iso")
    parser.add_argument("--uncached-iso", type=Path)
    parser.add_argument("--output", type=Path, default=ROOT / "build/benchmark.json")
    args = parser.parse_args()
    revision = os.environ.get("MINIK_SOURCE_REVISION")
    dirty = os.environ.get("MINIK_SOURCE_DIRTY")
    if revision is None and dirty is None:
        revision = subprocess.check_output(["git", "rev-parse", "HEAD"], cwd=ROOT, text=True).strip()
        source_dirty = bool(subprocess.check_output(["git", "status", "--porcelain"], cwd=ROOT))
    else:
        if revision is None or not re.fullmatch(r"(?:[0-9a-f]{40}|[0-9a-f]{64})", revision) or dirty not in ("0", "1"):
            raise ValueError("Provide both MINIK_SOURCE_REVISION (full Git SHA) and MINIK_SOURCE_DIRTY (0/1)")
        source_dirty = dirty == "1"
    expected_cpu = cpu_checksum()
    results, isos = [], {}
    with tempfile.TemporaryDirectory(prefix="benchmark-", dir=ROOT / "build") as temporary:
        root = Path(temporary)
        base, _ = seed(root)
        for label, iso in (("cached", args.iso), ("uncached", args.uncached_iso)):
            if iso is None:
                continue
            iso = iso.resolve(strict=True)
            isos[label] = {"path": str(iso.relative_to(ROOT)), "sha256": hashlib.sha256(iso.read_bytes()).hexdigest()}
            for cpus in args.cpus:
                for mode in ("bench-cpu", "bench-hot", "bench-scan"):
                    disk = root / "sample.img"
                    shutil.copyfile(base, disk)
                    log = args.output.with_name(f"{args.output.stem}-{label}-{cpus}-{mode}.log")
                    result = run(iso, cpus, mode, disk, log, expected_cpu)
                    assert result["cache_enabled"] == (label == "cached")
                    results.append(dict(build=label, **result))
    report = dict(schema=1, source_revision=revision,
                  source_dirty=source_dirty,
                  guest_ram_mib=128, qemu_version=subprocess.check_output(["qemu-system-x86_64", "--version"], text=True).splitlines()[0],
                  cpu_model="qemu64,+nx,+rdrand", isos=isos, cpu_checksum=expected_cpu,
                  definitions={"elapsed_ms": "Guest monotonic batch wall time, 1 ms resolution; includes scheduling and host descheduling, not CPU utilization.",
                               "io": "4 complete open/read/verify/close passes; hot=16 KiB, scan=128 KiB. One untimed warm pass. File creation and unlink excluded.",
                               "cpu": "Fixed total per worker: 8 million black-box dependent FNV iterations. Batch includes spawn/wait/reclamation and checksum console output.",
                               "p95": "Nearest rank over seven batch samples (therefore maximum), not individual syscall/device latency.",
                               "throughput": "Total verified bytes or CPU iterations divided by sum of batch wall times. I/O uses one worker for all CPU counts.",
                               "counters": "Submitted real DMA requests, not fabricated completions. Cache counters are block requests, not files.",
                               "memory": "Exact per-sample frame/task/process cleanup asserted in guest; static cache includes payload, tags, counters and cursor."},
                  results=results)
    args.output.write_text(json.dumps(report, indent=2) + "\n")
    print(f"Native raw samples and definitions: {args.output}")


if __name__ == "__main__":
    main()
