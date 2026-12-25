# Bounded read cache and native benchmarks

The block driver holds sixteen FIFO read entries: 65,536 payload bytes and
65,888 static bytes including sector/length tags, cursor and counters on x86_64.
There are no allocated frames, per-process copies, write buffering or new
filesystem limits. A successful 512-byte-aligned request up to 4 KiB may populate
an entry. A subsequent request entirely contained in that entry copies its
bytes to the caller; larger/overlapping requests that are not contained miss.
No mutable cache reference survives an await. Every read, including hits,
charges the existing bounded poll budget. Hits check device health and bounds
before copying. Filesystem DAC, jail, descriptor permissions and mount checks
still run before block reads.

Every submitted write invalidates all overlapping cached ranges before DMA;
partial filesystem writes already use the existing sector read/modify/write
helper. Writes never populate the cache. Any block read/write/flush error,
storage unmount/error, or device initialization clears all entries, including
undo/control/recovery sectors. A timeout permanently fails/quarantines the
device as before; late DMA cannot revive entries. Read-only writes remain
rejected. V4 undo publication, dirty header, data, metadata, clean header,
control clear and all mandatory FLUSH operations retain their exact order.
This is a small request cache, not an image/page cache or a durability redesign.

## Additive diagnostics

Syscall 82 `BLOCK_CACHE_INFO(record_ptr)` returns zero and copies
`BlockCacheInfo`: eleven consecutive `u64` fields, in order `enabled`,
`capacity_bytes`, `resident_bytes`, `entries`, `hits`, `misses`, `evictions`,
`invalidations`, `device_reads`, `device_writes`, `device_flushes`.
It requires the existing admin permission and is denied inside jails.
`user::block_cache_info()` is the typed wrapper. It takes a gate-protected
snapshot without entering the disk lease or borrowing in-flight storage.
It works after device failure so invalidation can be observed. Existing
StorageInfo and Runtime records are unchanged. Cache counters count requests;
device counters count actual submissions, including requests that later fail,
not invented successful completions.

## Reproduction

Use the existing ARM-native `minik-storage-dev` image, offline Rust 1.85.1,
with `--pull=never`, `--network none`, `CARGO_BUILD_JOBS=2`, and `bash -c`.
Run only in this checkout; guests have 128 MiB and private temporary disks.
The validated existing v1-to-v4 migration seed avoids timing fresh-marker
provisioning's full 64 MiB zero scan. Reads/writes still go through real
MinikFS, virtio and QEMU, with no fabricated hardware results.

```sh
make image
python3 tools/cache.py --cpus 1 2 4
python3 tools/benchmark.py --cpus 1 2 4
CARGO_TARGET_DIR=target/bench-uncached make image \
  OUT=target/bench-uncached/x86_64-unknown-none/release \
  MICROPYTHON_BUILD="$(pwd)/build/bench-uncached-micropython" \
  ISO=build/bench-uncached.iso ISO_ROOT=build/bench-uncached-iso \
  KERNEL_FEATURES=uncached
python3 tools/benchmark.py --cpus 1 2 4 \
  --uncached-iso build/bench-uncached.iso
```

The `uncached` feature disables lookup/insertion, retaining the same fixed
static footprint and request counters; it is a comparison build, not a runtime
cache-reset API. Make rejects uncached builds targeting the normal ISO or
ISO_ROOT. Use the separate target directory and OUT shown above to preserve
normal binary/embedded outputs too.

`build/benchmark.json` records source revision/dirty state, ISO SHA-256,
QEMU/model/RAM configuration, all seven raw samples and definitions.
Adjacent logs retain native console evidence. Each sample asserts exact
frame/task/process cleanup. Every I/O byte is checked against its deterministic
pattern and host-computed FNV checksum. CPU workers execute eight million
dependent black-box FNV iterations each; each checksum is independently
verified by the host. CPU workloads use 1/2/4 independent processes; disk
workloads intentionally use one reader at every CPU count.

When a Docker bind mount cannot resolve this Git worktree's external `.git`
directory, obtain `git rev-parse HEAD` and `git status --porcelain` on the host,
then pass `MINIK_SOURCE_REVISION` and `MINIK_SOURCE_DIRTY=0|1` into Docker.
Both must be present together; missing/invalid provenance fails before running
workloads rather than inventing a revision or discarding completed samples.

Hot I/O reads 16 KiB four times; streaming I/O reads 128 KiB four times, beyond
the cache capacity. Both perform one untimed warm pass, then seven measured
batches. File creation and unlink are excluded. CPU batch wall time includes
spawn/wait/reclamation and checksum output. Guest monotonic time has 1 ms
resolution and includes scheduling/host descheduling. Median and nearest-rank
p95 describe **batch wall latency**, not individual syscalls or device latency;
with seven samples p95 is the maximum. Throughput is total verified bytes
(or CPU iterations) divided by summed batch elapsed time. No utilization or
scaling percentage is inferred from cumulative boundary counters.

`tools/cache.py` covers native hits/misses, FIFO eviction, partial-overlap
writes, DAC denial after warming, rename/unlink, exact resource reclamation,
read-only reboot, real backend write error, and timeout/late-DMA cache
invalidation. Existing v4 SIGKILL recovery and held-I/O progress suites remain
the durability/concurrency proofs. Measurements on this branch do not include
separately developed IRQ, FPU or shell changes; rerun on the integrated kernel.

After integrating device interrupts, `tools/cache.py --irq --cpus 1 2 4`
additionally warms a real file, resizes its private QEMU disk and requires
actual virtio ISR bit2/count evidence from the IRQ owner's `probe irq`.
Both warm-read-first and storage-diagnostics-first paths must clear the cache,
return the device error and submit no additional device read. Block `info()`
invalidates failed devices immediately; read hits always check `info()` before
copying, without awaiting or reading/acknowledging the hardware ISR themselves.
`disk` retains the existing completed-storage-snapshot contract: querying it
does not consume pending IRQ status. In the diagnostics-first case, the
following warm read must detect the error and clear the cache before copying.
This optional proof requires the integrated IRQ implementation and is not
claimed as passing in the cache-only branch.

Guest drivers using `smoke.Minik` accept `MINIK_TEST_ISO` to select a private
integrated ISO without replacing `build/minik.iso`; an explicit `iso` argument
takes precedence. Without either, the existing default is unchanged.

Shell pipeline waiters sleep for 10 ms between unfinished polls, including
console-owner retirement races. Merely yielding leaves the shell runnable and
prevents a single-CPU guest from idling while a child awaits device I/O.
Foreground cancellation and console-owner selection remain polled.
The held-network IRQ proof accepts a recorded kernel-idle wake or an
IRQ-generation-triggered early poll: interrupts can arrive during ring-3
execution rather than `HLT`. Both counters remain reported; a hardware IRQ
count alone does not satisfy the wake/reschedule assertion.

## Integrated IRQ/cache measurements

`build/benchmark-integrated.json` records 18 cached/uncached configurations,
seven samples each, on QEMU 7.2.22 with 128 MiB and 1/2/4 CPUs. Its source
revision is `b92fe498a999c89d1a34aa2415d7bc78d5449920`, clean; the JSON includes
both actual ISO hashes, raw samples, checksums and workload definitions.
These integrated measurements supersede the earlier cache-only timings for
performance claims about the combined kernel.
The same [raw benchmark data](benchmark-integrated.json) is retained here.

| CPUs | Hot cached median | Hot uncached median | Device reads per sample, cached/uncached |
| --- | --- | --- | --- |
| 1 | 3 ms | 5 ms | 0 / 16 |
| 2 | 3 ms | 7 ms | 0 / 16 |
| 4 | 4 ms | 6 ms | 0 / 16 |

This is a verified 16 KiB-file batch with four complete read passes and an
untimed warm pass, not syscall latency, physical-hardware throughput or CPU
utilization. The 1 ms timer resolution and host scheduling limit precision.
CPU benchmarks perform eight million iterations **per worker**, so different
CPU counts have different total work and are not a fixed-work scaling result.

## Branch-only measurements

Source `114e30c10e67e12b5d57613c69f37c0a0d29030e`, clean worktree,
QEMU 7.2.22, ARM-native development container, 128 MiB, qemu64 TCG.
Seven samples per configuration; values below are batch milliseconds.
The full raw data, build hashes and definitions are in `build/benchmark.json`;
adjacent `build/benchmark-*.log` files contain the checksums and guest output.

| Workload | CPUs | Cached median / p95 | Uncached median / p95 |
| --- | --- | --- | --- |
| CPU, 8M iterations per worker | 1 | 83 / 98 | 73 / 83 |
| CPU, 8M iterations per worker | 2 | 205 / 236 | 215 / 961 |
| CPU, 8M iterations per worker | 4 | 360 / 412 | 408 / 659 |
| Hot, 64 KiB verified per batch | 1 | 8 / 10 | 55 / 133 |
| Hot, 64 KiB verified per batch | 2 | 6 / 8 | 53 / 116 |
| Hot, 64 KiB verified per batch | 4 | 6 / 8 | 51 / 64 |
| Scan, 512 KiB verified per batch | 1 | 528 / 696 | 610 / 734 |
| Scan, 512 KiB verified per batch | 2 | 556 / 640 | 832 / 969 |
| Scan, 512 KiB verified per batch | 4 | 506 / 712 | 500 / 712 |

Hot batches submitted **zero** device reads with caching versus **sixteen**
without, at every CPU count. Scan batches submitted **128** device reads in
both builds: their timing variation is not evidence of a cache improvement.
Both builds report the same 65,888-byte static cache storage; disabling lookup
does not reclaim its reserved footprint. CPU total work increases with worker
count, and host scheduling is uncontrolled: these are not isolated instruction
timings, calibrated utilization or a claim of multicore scaling.

Validation on the cache branch passed the focused cache suite and real held
disk-I/O progress at 1/2/4 CPUs, the RAM jail suite at 1/2/4 CPUs, strict
Clippy with actual native user/kernel flags, and the existing complete
94-cut v4 SIGKILL recovery suite including interrupted recovery,
invalid/read-only undo and the v3 negative control. A separate baseline build
also verified unchanged normal ISO, Python and embedded probe SHA-256 values.
The optional integrated IRQ resize proof remains for the coordinator.

Fresh-marker v4 initialization took 76.8 seconds on this shared ARM/QEMU host
and exceeded the original 30-second boot deadline in the full filesystem/jail
runners. The large `probe fs-disk` run also exceeded its unchanged 30-second
command deadline. These full runners are not claimed as passing here; no
timeouts or guest resource budgets were raised to hide those limits.
