# Cooperative I/O

Syscalls execute as owned, stackless Rust futures in 32 permanent, aligned
64 KiB job slots (2 MiB fixed kernel storage, not process-owned frames).
Each job owns its original register frame and bounded arguments/buffers.
Installation checks the actual future size/alignment. A future is pinned
before its first poll, never moved, and destroyed only after completion.
The executor uses raw field pointers around live erased storage; only the
typed poller creates a pinned mutable future reference.
The existing task entry and CPU dispatch stacks are not continuations.

The fair kernel gate protects every poll and all shared subsystem state.
`Pending` unwinds the entire Rust dispatch stack before the existing
idle/return paths release the gate. There is no new unlock within a driver
or a borrowed call chain. User roots are never activated for job polls.
Each eligible task receives bounded weighted round-robin service;
ordinary cooperative yields are eligible again after 1 ms. Device waits use
real [INTx notifications](#device-interrupts) with a 10 ms safety retry.
An otherwise idle CPU halts until an interrupt; its timer reload follows the
earliest owned-job retry, bounded to 1-10 ms. Only shorter retries reload the
timer and restore its normal 10 ms period afterward; ordinary idle keeps the
existing periodic phase rather than rearming on every IRQ/IPI wake.
User preemption remains 100 Hz. A poll can submit at most eight immediately
completed DMA requests before yielding, rather than monopolizing the gate
through a large stream or imposing a 10 ms delay on every sector.
Bootstrap alone drives futures synchronously before
tasks/APs start. CPU charges include actual polls, not blocked wall time,
and polls obey the same ancestor group eligibility checks as user dispatch.

Native jobs now have explicit admission domains, independent of the global gate.
FD read/write/seek/truncate/sync and `WRITE` retain copied descriptor tables,
owned buffers and the existing per-OFD/FS leases; these jobs can overlap while
suspended. Native socket connect/send/recv can overlap on **distinct handles**;
one active operation per process/handle remains enforced. Stable owning PID,
monotonic socket handles and the process mutation barrier pin those indices.
No native socket close/new/bind, FD table mutation, VM mutation, identity change,
spawn, or compatibility syscall bypasses that barrier. An earlier queued
exclusive mutation prevents admission of later shared jobs, while already
started jobs continue to drain. Unknown calls default to exclusive.

An audited native leaf set (clocks/IDs/yield/sleep/futex, scheduling diagnostics
and bounded display/render calls) can progress beside these owned I/O jobs.
Every leaf poll must complete synchronously; suspension is fatal. Copyin/copyout
may prepare demand pages under the gate, but never runs beside a suspended
exclusive future that might retain a process/address-space borrow.
There is **no** early unlock around references, descriptor tables, GPU work,
or DMA. Linux/Darwin adapters remain process-exclusive. This is safe sibling
I/O interleaving, not parallel kernel execution or a generally reentrant syscall
implementation; user TLS/request libraries may still impose their own limits.

Exit or fault immediately quiesces peers, invalidates the process's remote
CPU leases, and prevents any further sibling user returns. If a job is
pending, **all started jobs drain before teardown**: a transaction is not dropped or
replayed halfway through a commit. Its result is discarded in favor of the
process's exit/fault status. Queued, unstarted jobs are discarded. Descriptors,
sockets, address spaces and task/process slots remain owned until all active
jobs and their destructors finish. No suspended future can target a reused
process/task/address-space slot. Retirement latency includes an active
operation's timeouts/streamed work and any prior bounded domain queue.

Descriptor reads/writes/seeks copy the process FD table and OFD metadata,
then serialize the shared offset through a per-description FIFO lease.
The caller's live descriptor reference is retained by process lifetime, so
another process closing an inherited descriptor cannot recycle that OFD.
No reference into the global description table survives an await. Append's
size selection and write share one disk transaction lease. ELF loading
reserves child slots but keeps its partially constructed process/address
space job-owned until publication or explicit rollback; disk executable
leases prevent mixed-generation loads.

MinikFS has one reentrant, task-ID-owned FIFO lease, covering metadata,
streamed extents, and the original dirty-header/FLUSH, changed data/metadata/
FLUSH, clean-header/FLUSH sequence. Only this domain retains references into
its permanently allocated IMAGE across awaits; no other reader/writer enters
until its lease is released. Storage diagnostics return the last completed
outer-lease snapshot, never borrow an in-flight IMAGE. The [bounded read cache](performance.md) adds sixteen FIFO block-read entries,
not a large extent cache. DMA requests copy submission metadata out of the device
reference, yield, and inspect completion in subsequent bounded polls. The
single request order, status/ring/fence checks, mandatory FLUSH and permanent
DMA quarantine/device failure after ambiguous timeout remain intact.

Network operations retain bounded job-owned buffers and socket indices.
Socket handles and owning PIDs are monotonic; only the owning process can
close them, and exclusive close plus drain-all retirement prevents reuse while
any owning job is pending. ARP, TCP ACK/window/receive/close waits yield between polls.
The single ICMP pending record has a FIFO ownership lease instead of being
overwritten by concurrent pings. Existing timeout=0, blocking deadlines,
partial send results and error propagation remain the synchronous ABI.
RTL8139 TX-slot exhaustion is nonblocking internally: originating syscall
jobs cooperatively retry with the existing 100 ms bound. Protocol callbacks
do not wait; pending TCP transmissions retry without treating transient slot
pressure as a permanent socket error. Cleanup failures remain logged.

### Preparatory RTL8139 capsule

The NIC's device, RX cursor/reset and TX slot are now private to an
Acquire/Release try-guard. Every production entry still asserts ownership of
the **global kernel gate**; no driver poll, syscall future, protocol callback
or DMA operation has moved outside it. The IRQ top half is unchanged and never
takes this guard. This guard is not the gate-dependent `jobs::Mutex`.

RX harvest fills at most four FIFO records per refill, each owning 1536 bytes.
Successes and errors retain their order. A full queue is checked before any
IRQ-status consumption, DMA read or CAPR update. Reset keeps already copied
records valid, reports the error in order and reuses the original DMA ring.
There is no new allocation or DMA region: four records hold 6144 payload bytes,
the HOST x86-64 queue occupies 6224 bytes and the complete capsule 6472 bytes,
with a compile-time 8192-byte ceiling. Receive now copies DMA to the owned record
and then to its caller, rather than borrowing DMA or claiming a copy reduction.

Normal halt reports per-CPU harvest calls, frames, errors, full-queue events,
elapsed/max microseconds and the existing global gate wait/hold counters.
`tools/test-rtl8139.py` exercises the production capsule/queue/driver with a
register/DMA model, including cross-thread exclusion, FIFO/wrap/full, reset,
error ordering and TX slot reuse. These are HOST checks, not successful network
traffic, Native validation or evidence of lower contention. Moving a producer
outside the gate is not implemented here and requires a proven
borrow-free parked/kernel-root boundary, IRQ/reset ownership, wakeup rechecks,
no-idle progress and explicit accounting.

## Device interrupts

The supported machine is QEMU's existing `pc` (i440fx/PIIX), bus-zero RTL8139
and transitional legacy virtio-blk INTx. Bootstrap obtains the physical RSDP
from Limine, validates RSDP/RSDT/MADT checksums and lengths, discovers a single
IOAPIC with GSI base zero, and checks its identity/version/pin count. PCI
interrupt pins/lines must agree with the actual PIIX PIRQ route and must not
conflict with a remapped MADT IRQ. IOAPIC redirections are read back, level
triggered/active low, directed to the BSP's actual LAPIC ID, and enabled only
after IDT, driver port publication and synchronous filesystem initialization.
Both legacy PICs remain masked. Missing devices remain unavailable; invalid
device routing returns an explicit initialization error. Unsupported ACPI/
IOAPIC topology is fatal, not a silent polling-only success.

Vectors 48-63 branch in assembly before `trap_stack` and return directly
through `restore_frame`. The top half never enters the kernel gate, touches
driver/process/storage tables or live futures, allocates, waits, issues IPIs,
or changes floating-point state. It checks both devices on a shared line,
reads/acknowledges device status, release-publishes atomic status and a
generation, then sends LAPIC EOI. A spurious line receives EOI without counting
a hardware completion. No runtime poll steals read-to-clear virtio status
or clears RTL8139 status before the ISR can publish its notification.

Deferred work still runs under the fair gate. Each job records generations
**before** polling, so a notification during submission/polling/unwind makes
its next poll eligible without waiting for the retry deadline. The BSP wakes
from HLT on the actual IRQ. A running user's fast IRQ return does not schedule:
deferred work begins at its next ordinary syscall/timer boundary. Idle peers
retain their local deadline timers; this is not IRQ-only sleep or immediate
cross-core rescheduling.

RTL8139 RX/error bits are retained atomically until deferred receive handling;
RX errors/overflow reset the receive ring under the gate and propagate through
the existing dropped/error path. Cumulative observed status masks remain
available in diagnostics, including TX/system/link status. Virtio used-ring
indices and status, DMA fences, single-request FIFO leases, mandatory FLUSH,
2000 ms timeout and permanent late-DMA quarantine remain authoritative:
an IRQ is notification, not proof of successful I/O. A configuration-change
IRQ fails the disk explicitly rather than continuing with stale capacity/
read-only assumptions. Bootstrap retains synchronous polling with suppressed
virtqueue interrupts; runtime submissions clear that suppression.

The 10 ms network/block safety retry preserves protocol timers, cancellation,
loopback and device deadlines. FIFO lease and bounded-computation yields
remain 1 ms. There is no measured host CPU-utilization or latency speedup
claim, no MSI/MSI-X, PCI bridges, modern-only virtio, multiple IOAPICs,
x2APIC, hotplug or physical-machine support. Existing stack/frame/RAMFS limits
and 32 fixed 64 KiB future payload slots remain unchanged; generation metadata
adds 1 KiB across those slots, not new continuation stacks or embedded binaries.

`probe irq` exposes actual top-half counts, ring-0 IRQ wakes and generation-
triggered polls before their retry deadlines; the latter can be zero in a
given run. See [the additive diagnostic ABI](runtime.md#device-irq-diagnostics).

This is not a preemptible kernel or fine-grained multicore filesystem.
Bounded synchronous steps still hold the gate. CPU dispatch stacks are now
64 KiB to cover nested loopback/future polling; bottom canaries detect
overwrite before idle/user release. At halt, peers are stopped/acknowledged
before fill-pattern scans
report each CPU's observed high-water use and require at least 8 KiB margin.
These are diagnostics, not guard pages or a proof for arbitrary new code.
The nested TCP loopback/server regression measured 36,240 bytes used and
29,296 bytes margin on 1, 2 and 4 CPUs; the former 32 KiB dispatch budget
was insufficient for this path.

## Scheduling classes and latency

Scheduling class belongs to a **task ID**, not a process or CPU. Existing tasks,
new processes and new threads default to normal, even when their creator is
interactive. `TASK_SCHEDULING` (313) takes `(action, argument, 0, 0)`: action 0
queries the caller (argument must be zero), 1 sets its class and returns the
previous class for explicit restoration, and 2 writes `TaskSchedulingInfo` to
the argument pointer. Classes are 0 normal, 1 interactive and 2 background.
Setting interactive requires unjailed root; setting normal/background and
reading one's own counters do not grant any additional capability.

Per-CPU service calendars give continuously eligible interactive/normal/background
classes 4/2/1 turns, with round-robin ordering within a class. A turn is a user
dispatch or a bounded syscall poll, not a promise of proportional CPU time.
Tasks observed eligible for 100 ms take oldest-ready precedence, including
background work. Eligibility still requires every ancestor CPU quota.
Sleeping tasks, unexpired I/O retries and tasks queued behind their process's
active conflicting jobs cannot gain service merely by aging. Queued higher-class
tasks temporarily donate to their active blockers, transitively across
task-ID-owned OFD/FS mutex wait chains. Configured classes do not change and
donation does not bypass quotas or device deadlines.
The global ticket gate remains FIFO and non-preemptible.

`SCHEDULER_INFO` (312) takes `(logical_cpu, output, 0, 0)` and returns 1 for an
existing CPU or 0 at the end. It requires unjailed root. Its additive
`SchedulerInfo` record reports sample time, gate acquisitions, cumulative/maximum
gate wait and hold microseconds, service count and cumulative/maximum observed
runnable wait, plus the same service/wait counters for effective interactive
service. Gate wait is measured before touching shared state; hold ends immediately
before gate release and excludes halted/user time. A snapshot includes the live
holder's elapsed hold.

`TaskSchedulingInfo` reports configured class, service/runnable-wait counters,
completed syscall count and cumulative/maximum trap-to-user-dispatch latency,
and time observed queued behind the process syscall lease. Runnable wait begins
when the scheduler first observes eligibility, not at a hardware event's arrival.
Syscall latency includes blocked/sleep time and the caller's entry gate wait;
it is not CPU consumption or an end-to-end input-to-present measurement.
Existing `RuntimeCpuInfo`/`RuntimeProcessInfo` layouts and CPU/I/O accounting
are unchanged. `python3 tools/test-scheduler.py` exercises the actual policy
with deterministic HOST timestamps; this is not Native latency evidence.

## Bounded desktop dispatch

The additive display contracts use 314 `DISPLAY_BLOCK`, 315 `GPU_UPLOAD_BLOCK`
and 316 `DESKTOP_WAIT`; 307-311 remain reserved by their existing unrelated
calls. Block requests retain the existing unjailed-root display/GPU ownership
checks. Width/height/stride and destination bounds are checked before copying
the entire source extent, including row padding, pagewise into one gate-owned
16 KiB scratch buffer. Only after a complete valid copy do the display/GPU
helpers perform writes. The scratch never survives a synchronous poll; it
does not enlarge task, future or dispatch stacks or relax device leases.
Legacy span/upload calls remain unchanged.

`DesktopWait` is six u64 fields in order: absolute `deadline_ms`, `futex_ptr`,
`futex_expected`, in/out `fds` (`PollFd[]`), `count`, and `events`.
It requires the live unjailed-root display owner, even when input is masked.
There are at most `MAX_FDS` entries; empty arrays ignore their pointer.
The optional futex is an aligned, writable AtomicU32; zero disables it and
requires expected=0. Deadlines are zero (nonblocking), past, or at most
`MAX_SLEEP_MS` into the future. Events/return flags are 1 input, 2 completion
value changed, 4 descriptor/owned graphical-console output, and 8 deadline.
Only bits 0-3 are valid and deadline bit 8 is mandatory. Masked input is not
consumed, so GUI backpressure can disable that source without dropping events.
Readiness recomputes descriptor `revents`, preserving the existing poll
error/HUP/invalid-FD behavior and without consuming pipe/console data.

The initial readiness check and wait publication occur under the gate.
The scheduler rechecks the saved request before dispatch/idle, uses an atomic
futex load and revalidates memory at wakeup; invalidated mappings, privilege,
lease or signals return explicit errors. No request pointer or user reference
is retained. A sleeping desktop is not polled alongside a suspended exclusive
process borrow, but can wake beside owned I/O jobs. PS/2 remains polled, with
at most the existing 10 ms idle retry and earlier absolute deadlines; this
is not a new input IRQ or immediate multicore wakeup guarantee.

## Focused regressions

`python3 tools/test-scheduler.py` additionally runs the actual fixed-slot
executor with hardware sources disabled and deterministic job admission tests:
distinct socket handles, shared I/O, mutation barriers, FIFO domain leases,
transitive priority donation and completion-only destruction.
`tools/scheduling.py --cpus 1 2 4` is the Native gate for class/default/latency
ABI, second-handle receive completion before the first handle is released,
drain-all sibling exit/fault, stale handles and exact frame reclamation.
`--disk` additionally suspends a positively observed real backend `pwritev`
while two sibling writers use preexisting FD aliases to the same OFD.
It requires leaf progress before release, both exact nonoverwritten writes,
one shared final offset, exact joins and frame reclamation. The same runner
checks desktop source masks, empty/nonempty poll arrays, completion
registration, deadlines, invalid output pointers and the block transport.
Source/HOST success alone does not imply this Native gate has run; the
qualified source and scope are recorded below.

`tools/io-progress.py --cpus 1 2 4` holds one native TCP receive per CPU,
then requires unrelated MicroPython user/console progress before any peer
sends data and below the original receive deadline. Exact pipe handshake
lines reject EOF false positives; all echoes and frame baselines are exact.
Repeated sibling exit/fault cases request retirement before releasing a held
receive, reject any return into the retired user's receive call, and reuse
task/process/socket slots with exact resource baselines.

`tools/io-disk-progress.py --cpus 1 2 4` uses private real v3 images and QMP/
blkdebug, never an artificial success/counter. The host positively observes
a suspended backend `pwritev` before releasing an independent process to do
user computation and clock/CPU/memory/console syscalls. As many writers as
CPUs share an inherited OFD; completion checks each writer exactly once,
noninterleaved data, shared offsets and exact resources. A private
PTY/session per jailed progress child prevents jail entry from transferring the
driver's controlling terminal away from subsequent children. Their explicit RAM
cwd avoids resolving the driver's held persistent cwd; jail/terminal permission
checks and the held-backend progress assertion remain unchanged. A separate
`flush_to_disk` suspension verifies the dirty header is durable before any
changed file length is written. Another run leaves the request suspended
beyond 2000 ms, checks every queued caller's timeout, repeatedly reuses
task/OFD slots while DMA is still pending, and resumes the late backend
write only afterward. The device remains failed and the disk dirty; no
pending operation is acknowledged as committed. Both focused runners are
part of `make check`, alongside the existing storage/DAC/error/compatibility
suites and unchanged published native application payloads.

For production source `7fe7da12c918a5d9541a1cf3d465fd6f46fda3e9`,
the 2026-12-29 private Native round passed 26 guests with 26 observed normal
halts and no panic in saved transcripts, across 1/2/4 CPUs at 128 MiB. It covered
the scheduling/desktop contracts and shared-OFD aliases, held network progress
and retirement, held disk writes, FLUSH, timeout/late-DMA slot reuse, plus
threads, groups and SMP. The previously failing held-disk fixture now gives
each jailed progress child its own PTY and RAM cwd; this is not a kernel
credential or permission relaxation. Existing stack canaries passed with a
minimum measured dispatch margin of 29,376 bytes, above the 8192-byte gate.
Canonical raw/staged WM admission remained 494/512 pages with the existing
64 KiB entry stack and no new kernel feature or quota.
These focused passes do not remove the global FIFO gate or establish overall
desktop fluidity, physical-hardware timing, or unrelated device-IRQ gates.

`python3 tools/device-irqs.py --cpus 1 2 4 --progress` adds actual IRQ
evidence to those held-receive/pwritev/FLUSH/timeout and active-kill/late-DMA
regressions. It also checks a held native TCP echo, real HLT wake, shared
NIC/disk INTx, real QMP disk-capacity change rejection, absent devices, ABI
pointer/argument errors, sparse LAPIC IDs and exact resource baselines.
Only initial zero-media validation of fresh 64 MiB disks has a 90-second host
boot allowance; held-I/O response/progress bounds are unchanged.

An isolated test ISO (`make image KERNEL_FEATURES=irq-test
ISO_ROOT=build/irq-test-iso ISO=build/irq-test.iso`) checks invalid/unregistered
PCI routes and a software spurious vector. Pass it with
`tools/device-irqs.py --spurious-iso build/irq-test.iso`; its synthetic vector
is explicitly reported and never counted as a hardware IRQ or performance
result.

`make check-irq-read-health` runs one focused configuration-failure regression
in a separate `irq-read-test` ISO. QMP positively holds a real backend read
at QEMU's `read_aio` breakpoint, resumes that DMA and performs a real
`block_resize` while an explicit test-only `FD_READ` continuation gate keeps
the guest read unconsumed within its original 2000 ms bound. Stop and resize
drain backend I/O: this is completed DMA with a suspended guest continuation,
not a claim of resizing ahead of a still-held backend operation or stopping
a CPU without draining it. The real config IRQ is captured normally.
An explicit test-only ordering seam
calls the actual `block::info()` diagnostically before the read continuation
checks completion, consuming bit 2 and permanently failing the device.
There is no forged IRQ, used ring, status, completion or new diagnostic ABI.
The request must then return `DISK_IO` without copying the valid completed
DMA into a successful read; every pending-loop iteration rechecks `info()`,
including already-failed state after another caller consumed the IRQ bit.
The earlier loop could incorrectly copy success when its own status swap
returned zero. `--expect-stale-success` is only an explicit old-loop control
for a previously built control ISO, never a correctness/performance success.
The fixture requires exact free-page restoration. The stale-success control
refuses shutdown persistence; the fixed read marks storage unavailable before
the private guest halts normally.
