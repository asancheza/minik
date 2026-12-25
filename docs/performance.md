# Bounded read cache and native benchmarks

## Cross-OS image and boot comparison

The [home benchmark section](index.html#benchmarks) is generated from
[raw measurements](os-comparison.json) by `tools/os-comparison.py --render`.
It compares private offline BIOS/ISO boots with one vCPU, 128 MiB, identical
`pc` / `qemu64,+nx,+rdrand` hardware, single-thread TCG and a one-host-CPU
container limit. Seven boots per system rotate run order. All measured guests
must reach a shell and return an exact echo line; serial input echo alone
cannot satisfy the assertion. Every sample and console transcript is retained.

The comparison is **not a lightest/fastest-OS ranking**:

- Image size means bytes in a bootable artifact, not installed footprint.
  Minik's freshly compiled private ISO excludes disk-only apps. Alpine virtual
  and CorePure64 include different Linux features and compressed filesystems.
  KolibriOS's minimal 32-bit floppy is size-only, not its larger full LiveCD.
- Startup measures host monotonic time from launching QEMU to a verified shell
  echo, including BIOS, loader, init and Linux login. Linux's private copies
  use a 0.1-second loader timeout and serial console; Core additionally gets
  serial autologin in an appended initramfs and `base norestore`. Kernels and
  normal init scripts are unchanged. Host caches are not flushed; this is
  not physical cold-disk boot, nor equal feature coverage.
- Seven echo round trips per boot follow one second of settling. They include
  serial transport, host polling and scheduling, not just guest command work.
  They do not establish CPU throughput or individual syscall latency.
  Shell `echo` is a Linux builtin but an external native process on Minik;
  the newer report additionally runs explicit `/bin/echo` on every system.
  These are separate metrics, not interchangeable implementations.
  Each sample ends on its verified output line, not the next prompt, and the
  next command is sent immediately. Delayed reaping/prompt readiness from the
  preceding command therefore affects later samples: this measures rapid
  burst responsiveness, not an isolated command entered into an idle shell.
- Minik's free managed pages exclude reserved/unmanaged RAM. Linux
  `MemAvailable` includes estimates of reclaimable memory. Do not subtract
  these different counters from assigned RAM and call the result OS usage.
  Whole-QEMU RSS is measured inside the Linux container and includes emulator
  overhead, mapped RAM and images; it is not guest OS working set.
- Native Minik CPU and MinikFS workloads use the exact same ISO hash, private
  v4 disks, seven verified batches and the existing runner below. They are
  separate from the no-disk boot experiment, and were not run on other OSes.
  Their source revision/dirty state, definitions and transcripts are retained
  in the JSON. No cross-OS CPU or storage winner is claimed.

The host is shared ARM64 Docker with other workloads active. Each comparison
guest runs alone within its own one-CPU-limited container, but host scheduling
is uncontrolled. Seven-boot p95 is the maximum by nearest rank.
No minimum RAM, production isolation, desktop timing or physical-hardware
performance is established.

### Shell wait and compiler experiments

Normal raw-shell pipelines now use blocking child completion, reusing the
existing native `WAIT` ABI instead of a 10 ms completion-poll loop.
The separately cancellable foreground-console path and background jobs still
use `WAIT_POLL`; they are not converted to uncancellable blocking waits.
Every pipeline stage retains its own status and is reaped; the last stage
still determines the pipeline result. Native checks cover first/last-stage
nonzero exits, 255 status, repeated exact frame recovery, background jobs,
console promotion/cancellation and held network/disk progress on 1/2/4 CPUs.
The raw JSON retains the complete original comparison under `before`.

`opt-level=3` was also built and measured in a separate candidate ISO. The
existing release profile remains `opt-level=2`, one codegen unit,
`panic=abort`, with debug information. Higher optimization is not automatically
better under TCG: compare CPU, hot/streaming I/O and console results together.
Repeated seven-batch CPU/I/O results and seven candidate boots are retained in
the JSON's `compiler_experiment`; the home shows the actual O2/O3 comparison.
The shared host limits conclusions about small differences.

Thin LTO was attempted but could not link: LLVM reported conflicting `Code Model`
flags between user code and Rust's precompiled `core`. The native small/kernel
code models were not weakened or changed to force LTO. The successful O3
candidate uses no LTO and generic x86_64, not the ARM64 host's `target-cpu=native`.
Downloaded or nightly toolchains are not required for these experiments.

The current home makes memory diagnostics visible outside the methodology
disclosure. Free/allocated Minik pages exclude static/reserved kernel storage;
Linux `MemAvailable` and whole-QEMU RSS have different meanings. Additional
32/64 MiB capacity probes, when present, attempt one verified boot per setting
and preserve failures. The lowest successful tested setting is not a proven
hardware minimum and does not establish a peak workload working set.

### Image sources

| System | Artifact and integrity |
| --- | --- |
| Alpine 3.25.1 | [Official virtual x86_64 ISO](https://dl-cdn.alpinelinux.org/alpine/v3.25/releases/x86_64/alpine-virt-3.25.1-x86_64.iso), upstream SHA-256 checked |
| CorePure64 17.1 | [Official x86_64 ISO](http://tinycorelinux.net/17.x/x86_64/release/CorePure64-17.1.iso), upstream MD5 checked; original HTTP delivery and MD5 do not establish cryptographic authenticity |
| KolibriOS 0.7.7.0-9286-g3bab28f5 | [Official English floppy](https://builds.kolibrios.org/ci/0.7.7.0-9286-g3bab28f5/en_US/kolibrios-0.7.7.0-9286-g3bab28f5-en_US.img), upstream SHA-256 checked; size only |
| Menuet64 1.65.00 | [Official downloads](https://menuetos.net/download.htm) advertise a 1.44 MB diskette; publisher-reported only, not a measured size. The public download returned an HTML interstitial. Not benchmarked or redistributed. |

The JSON stores original and instrumented image hashes separately. Downloaded
third-party binaries remain in ignored `build/`, not the published site.

### Reproducing the comparison

From the checkout root, download the fixed versions, not moving `current`
aliases. The runner verifies Alpine/Kolibri SHA-256 and Core's downloaded MD5
before preparing private Linux images. Reuse an existing toolchain image
or build one with `docker build -t minik-storage-dev .`.

```sh
mkdir -p build/os-comparison
curl -fL https://dl-cdn.alpinelinux.org/alpine/v3.25/releases/x86_64/alpine-virt-3.25.1-x86_64.iso \
  -o build/os-comparison/alpine.iso
curl -fL http://tinycorelinux.net/17.x/x86_64/release/CorePure64-17.1.iso \
  -o build/os-comparison/core.iso
curl -fL http://tinycorelinux.net/17.x/x86_64/release/CorePure64-17.1.iso.md5.txt \
  -o build/os-comparison/core.md5
curl -fL https://builds.kolibrios.org/ci/0.7.7.0-9286-g3bab28f5/en_US/kolibrios-0.7.7.0-9286-g3bab28f5-en_US.img \
  -o build/os-comparison/kolibri.img

docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -e CARGO_TARGET_DIR=target/os-comparison -v "$PWD:/work" -w /work \
  --entrypoint bash minik-storage-dev -c \
  'make image OUT=target/os-comparison/x86_64-unknown-none/release \
    MICROPYTHON_BUILD=/work/build/os-comparison/micropython \
    ISO=build/os-comparison/minik.iso ISO_ROOT=build/os-comparison/minik-iso'

docker run --rm --pull=never --network none --cpus=1 \
  -v "$PWD:/work" -w /work --entrypoint python3 minik-storage-dev \
  tools/os-comparison.py --prepare --samples 7
docker run --rm --pull=never --network none --cpus=1 \
  -v "$PWD:/work" -w /work --entrypoint python3 minik-storage-dev \
  tools/benchmark.py --cpus 1 --iso build/os-comparison/minik.iso \
  --output build/os-comparison/native.json
docker run --rm --pull=never --network none \
  -v "$PWD:/work" -w /work --entrypoint python3 minik-storage-dev \
  tools/os-comparison.py --render
python3 tools/test-os-comparison.py
```

Private `alpine-iso` / `core-iso` preparation directories must not already exist:
preparation refuses to alter an existing tree. On later measurement runs,
omit `--prepare` to reuse the instrumented copies. Rebuild/reprepare when
changing inputs. Failed boots are explicitly retained and make the measurement
command fail; `--render` refuses incomplete comparisons or mismatched native
Minik ISO evidence. `--probe-ram` optionally tests requested capacities once
each; a lowest successful tested capacity is not a proven minimum.

To preserve a baseline and build the optimized shell without replacing the
normal ISO:

```sh
cp docs/os-comparison.json build/os-comparison/before.json
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -e CARGO_TARGET_DIR=target/os-comparison -v "$PWD:/work" -w /work \
  --entrypoint bash minik-storage-dev -c \
  'make image OUT=target/os-comparison/x86_64-unknown-none/release \
    MICROPYTHON_BUILD=/work/build/os-comparison/micropython \
    ISO=build/os-comparison/minik-optimized.iso \
    ISO_ROOT=build/os-comparison/minik-optimized-iso'
```

For the O3 candidate, use a separate target directory and override the profile
only inside its build container:

```sh
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -e CARGO_TARGET_DIR=target/os-perf -e CARGO_PROFILE_RELEASE_OPT_LEVEL=3 \
  -e CARGO_PROFILE_RELEASE_LTO=false -v "$PWD:/work" -w /work \
  --entrypoint bash minik-storage-dev -c \
  'make image OUT=target/os-perf/x86_64-unknown-none/release \
    MICROPYTHON_BUILD=/work/build/os-comparison/perf-micropython \
    ISO=build/os-comparison/minik-perf.iso ISO_ROOT=build/os-comparison/minik-perf-iso'
docker run --rm --pull=never --network none --cpus=1 \
  -v "$PWD:/work" -w /work --entrypoint python3 minik-storage-dev \
  tools/os-comparison.py --samples 7 --systems minik \
  --iso build/os-comparison/minik-perf.iso --output build/os-comparison/compiler-o3.json
docker run --rm --pull=never --network none --cpus=1 \
  -v "$PWD:/work" -w /work --entrypoint python3 minik-storage-dev \
  tools/benchmark.py --cpus 1 --iso build/os-comparison/minik-perf.iso \
  --output build/os-comparison/native-o3-repeat.json
docker run --rm --pull=never --network none --cpus=1 \
  -v "$PWD:/work" -w /work --entrypoint python3 minik-storage-dev \
  tools/benchmark.py --cpus 1 --iso build/os-comparison/minik-optimized.iso \
  --output build/os-comparison/native-optimized-repeat.json
docker run --rm --pull=never --network none --cpus=1 \
  -v "$PWD:/work" -w /work --entrypoint python3 minik-storage-dev \
  tools/os-comparison.py --samples 7 --iso build/os-comparison/minik-optimized.iso \
  --probe-ram 32 64 --output docs/os-comparison.json
python3 tools/os-comparison.py --render \
  --native-report build/os-comparison/native-optimized-repeat.json \
  --before build/os-comparison/before.json \
  --compiler-report build/os-comparison/compiler-o3.json \
  --compiler-native-report build/os-comparison/native-o3-repeat.json
```

The runner captures transcripts when a run completes so later reuse of guest
log names cannot replace original evidence. `--capture` can snapshot a previous
uncaptured report before starting another run. For an existing comparison
without a compiler experiment, omit both compiler report arguments.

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

Normal pipeline waits use the existing blocking `WAIT` syscall, waking when
each child completes rather than checking completion every 10 ms. All stages
are started before waiting; statuses and reaping remain tracked per stage.
Cancellable foreground pipeline waiters still sleep for 10 ms between
unfinished polls, including console-owner retirement races. Merely yielding
there leaves the shell runnable and prevents a single-CPU guest from idling
while a child awaits device I/O. Foreground cancellation and console-owner
selection remain polled.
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
