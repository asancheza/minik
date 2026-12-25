# SMP foundation

Minik runs parallel native user tasks on 1, 2 or 4 QEMU x86_64 CPUs with
128 MiB. The SMP foundation deliberately keeps a global kernel gate;
the dependent [cooperative I/O implementation](io-concurrency.md) retains
that gate for bounded job polls rather than whole waiting syscalls.
Neither milestone is a preemptible kernel, NUMA-aware
scheduling/allocation, CPU affinity, hotplug or physical-hardware support.

## Configuration and compatibility

`make run CPUS=1`, `CPUS=2` (default), or `CPUS=4` selects QEMU's CPU count.
The value propagates through Docker and `make test`/`make check`. Python
drivers inherit `CPUS`; `tools/smp.py --cpus 1 2 4 --repeats 2` explicitly
selects its matrix. All guests retain `-m 128M`. No original disk is needed
for SMP probes; storage suites create disposable private images.

The pinned Limine v8.7.0 SMP protocol supplies enabled processors. The BSP
becomes logical CPU 0; APs receive dense logical indices independent of
their possibly sparse LAPIC IDs. The kernel supports at most four enabled
CPUs using xAPIC IDs 0-255. Missing/duplicate/out-of-range topology, x2APIC,
more than four CPUs, startup failure and rendezvous failure are explicit
fatal diagnostics, not silent single-CPU fallbacks. The tested run matrix
is 1/2/4 CPUs; the kernel's bound also accommodates three enabled CPUs.

Every CPU loads a separate GDT and TSS, the shared initialized IDT, NX/WP
protection, kernel paging, and a calibrated periodic local APIC timer.
The legacy PIC stays masked. Vector 32 is the local timer, 33 the reschedule/
rendezvous IPI, and 255 the APIC spurious vector. Timer and IPI EOI paths
do not acquire the global gate. NMI is a dedicated stop-and-acknowledge
path; fatal panic/poweroff stops online peers before continuing.
Device INTx uses vectors 48-63 and the discovered IOAPIC/actual BSP LAPIC ID;
its separate port/atomic top half bypasses trap-stack capture, the gate and
user-return restoration. See [device IRQ routing and notification](io-concurrency.md#device-interrupts).

There are still 16 processes, 32 tasks, a default quota of 512 address-space-owned
frames per process, 64 KiB user stacks, and reserved 32 KiB task kernel entry stacks.
[Demand memory](memory.md) replaces fixed frame ownership arrays with charged
dynamic records and permits an explicit privileged ceiling up to 8192 frames.
All new mapping, protection and reclamation paths use the same parked-peer
rendezvous; simultaneous faults on a shared region retry an already-filled page.
Four additional fixed 64 KiB CPU dispatch stacks isolate in-flight kernel
contexts from task-slot reuse. The dependent I/O implementation enlarged
the original 32 KiB stacks for nested loopback/future polling, with bottom
canaries checked before idle/return and high-water/margin checks at halt
after peers stop/acknowledge. Canaries detect overwrite; they are not memory-isolating guard
pages. These, like the existing task stacks and other fixed kernel storage,
are not charged to process frame quotas.
General registers and eager x87/SSE2 state are switched; see
[the FPU context contract](fpu.md). Kernel code remains no-SIMD.
Optional applications are not embedded; public signed package
payloads, their public pin, ABI 1 and existing layouts are unchanged.

## Gate and context contracts

The bootstrap BSP owns ticket 0. After AP startup, `smp::lock` acquires a
fair ticket gate. All shared kernel state, subsystem calls, scheduler
decisions, identities, quotas and resource ownership require that gate.
IF remains clear in normal kernel execution. `cli` alone is not a lock.
The exceptions before gate acquisition use only CPU-private storage,
immutable boot configuration, APIC registers and explicit atomics.

On a user interrupt, assembly saves registers on the task's entry stack.
Before waiting for the gate, `trap_stack` copies the whole frame to that
CPU's permanent dispatch stack. `smp::lock` records the entry timestamp,
loads the immutable kernel CR3 (flushing non-global user translations), and
release-publishes `PARKED`. Waiters subsequently use no task/address-space
references and need no interrupt delivery to acknowledge a rendezvous.
Their captured frames reside on permanent CPU stacks, not reusable task stacks.

Under the gate, `CURRENT_TASKS`, `CURRENTS`, `RUN_STARTS` and the round-robin
cursors are indexed by logical CPU. Each selected task is `Running` and
has exactly one CPU lease. The ready scan never selects a running task,
and dispatch asserts that no other CPU owns the selected task.

Before returning, the scheduler loads the selected root and updates that
CPU's TSS entry stack. Assembly calls `leave_kernel` only after all Rust
dispatch code has returned. It copies the selected frame to CPU-private
storage, marks the CPU nonparked, releases the gate, and restores/irets
with IF still clear until user entry. No reference into `TASKS` survives
unlock. Another CPU cannot reclaim that selected context during the
unlock-to-iret window: rendezvous must first interrupt and park it.

Idle holds no task lease or active user CR3. It publishes idle status,
releases the gate, then uses `sti; hlt; cli`; pending IPIs cannot be lost in
the check-to-halt window. Ring-0 idle timers/IPIs only acknowledge and
return. The CPU reacquires the gate before inspecting readiness or polling
devices. A dispatcher with additional ready work sends wakeup IPIs to
idle peers; local timers also cover sleep deadlines and quota replenishment.
Pending cooperative jobs set only idle's timer reload to the earliest
owned-job retry, bounded to 1-10 ms; notified network/block waits retain a
10 ms safety retry and can become eligible immediately on a real generation
change. Shortened reloads restore the normal 10 ms period after wake; ordinary
idle preserves the existing periodic phase without rearming on every IRQ/IPI.

## Mapping changes, teardown and reuse

`smp::quiesce` requires the gate and interrupts every nonparked peer.
It waits for release/acquire-published parked acknowledgments. A CPU
entering from user mode services the request by dropping its CR3 and
parking *before* contending for the gate, so the sender never waits for a
handler that itself needs the held gate. Idle peers and existing gate
waiters are already safe. Peers cannot unpark while the sender owns the gate.

Address-space map/rollback, unmap and destruction rendezvous before page
table mutation or frame reuse. This intentionally conservative full
non-global flush also handles shared-process siblings, empty intermediate
page-table reclamation and stale stack translations. User roots never use
PCIDs or global user mappings. There is no deferred shootdown queue or
unsafe "eventually flushed" frame reuse.
Ordinary translation, user-buffer validation and copying do not rendezvous:
the held kernel gate and current task lease already prevent concurrent
mapping mutation or address-space destruction. User code must still
synchronize concurrent access to its own buffer contents. The native
probe checks that ordinary copies do not generate cross-core IPIs.

Whole-process exit/fault snapshots CPU charges, quiesces peers, and clears
all remote leases of that process before shared descriptors/sockets are
released. A remote dispatcher whose lease was invalidated discards its
captured trap, including a syscall that had not yet acquired the gate,
and schedules another task. It cannot revive a freed/reused task slot.
The sender's own lease is detached before scheduling/reaping. The reaper
skips leased tasks/processes; its frame/slot reuse occurs on permanent CPU
stacks with the kernel root active. Old TSS pointers are replaced before
any CPU returns to user mode.

Thread exit preserves signed join results and task charges until join;
its stack and empty tables can be reclaimed earlier. Process wait or
orphan reaping releases the remaining frames/task/process charges. A wait
completion and its scheduler cleanup run under the gate, so a woken parent
cannot observe completion before the corresponding reaping pass.
Exit/fault still terminates the whole process; there is no new external
kill/cancellation syscall. Futex comparison is an aligned physical
`AtomicU32` load rather than a potentially torn four-byte copy. The gate
serializes compare-and-enqueue against futex wake syscalls.

## Clocks, CPU accounting and quotas

PIT channel 2 calibrates a shared TSC rate once on the BSP; that rate also
calibrates a 10 ms LAPIC timer period. This assumes homogeneous,
constant-rate, sufficiently synchronized virtual TSCs and LAPIC timers,
as provided by the tested QEMU configuration. It is not a hardware clock
synchronization protocol. A global atomic maximum prevents observable
monotonic time from moving backwards across cores; it cannot correct a
badly skewed or drifting host clock. There is no suspend/frequency-change
or heterogeneous-clock support.
Charges measure guest dispatch residency, not host CPU utilization; there
is no hypervisor stolen-time correction. Small entry/iret bookkeeping can
fall inside the charged intervals, so these are not retired-cycle measurements.

Each CPU has its own dispatch start. Charges include user execution and
that task's nonpreemptible syscall work, excluding gate wait, scheduler
and idle. Parallel intervals add: four tasks running for 10 ms may use
40 CPU-ms, not 10. Group info/migration snapshots running CPUs through
rendezvous; old intervals are charged to the old hierarchy before changing
membership. Physical frames remain process-owned and charged once even
when many siblings run.

Existing aggregate limits remain 0 (unlimited) or 1-100 CPU-ms per fixed
100 ms period, not percentages of the whole machine. Historical CPU time
does not move with membership. Dispatch checks every ancestor. This is
coarse throttling, not a hard aggregate reservation: concurrently running
CPUs may each overshoot by a timer quantum, and long polled syscalls can
overshoot further. Total milliseconds round down; current-period usage
rounds up. No wall-time speedup claim is made for x86-on-ARM QEMU.
Delayed per-CPU charges may arrive out of timestamp order. Group periods
only advance; a late charge adds historical CPU time but cannot rewind or
reset a newer period's usage. `tools/test-groups.py` tests the actual pure
kernel quota module with deterministic overlapping/delayed timestamps,
including ancestor budgets and period replenishment.

## Native CPU diagnostics

The 62 pre-existing calls and layouts remain unchanged. Two additive
CPU calls brought the total to 64; ABI 1 and 40-byte `FileStat` remain unchanged.
[Bounded jails](jails.md) subsequently add IDs 160-161; IDs 162-191 stay reserved.

| Call | Arguments | Result |
|---|---|---|
| 67 `CPU_INFO` | RDI logical index, RSI writable `CpuInfo*`, RDX=R10=0 | 1 record, 0 end of enumeration, negative error |
| 68 `CPU_CURRENT` | None | Logical CPU on syscall entry |

`CpuInfo` is seven initialized `u64` fields (56 bytes): `logical_id`,
`lapic_id`, `online`, `entries`, `timers`, `ipis`, `dispatches`. Counters
are diagnostic snapshots, not a transaction across CPUs. Entries count
real user traps; dispatches include first user entry. A task may migrate
when the diagnostic syscall schedules, so `CPU_CURRENT` is not an affinity
promise or a prediction of the CPU after return.

`probe smp` samples actual user-mode CPUID LAPIC IDs into a shared atomic
mask while oversubscribed syscall-free workers run. It checks every
advertised CPU is observed, all local timers/entry counters advance, IPIs
arrive, stack/register/task identity remains intact, newly published
mappings become visible, and hierarchy migration/caps stay exact.
Concurrent independent processes fill user/entry/gate-wait windows and
exit/fault with live siblings, followed by repeated exact frame baselines.
The stale-stack test primes translations from user mode on every CPU,
joins/unmaps the target stack, and requires a subsequent access to fault.
The existing thread suite supplies mutex/futex/join/pipe/deadlock/error
and exhaustion regression. The driver also uses sparse IDs (0,1,2,4)
and checks five-CPU rejection. Logs are `build/smp-{1,2,4,4-sparse}.log`.

`make check` retains the full existing workload suite and real signed HTTPS
optional-app installs. It additionally runs `tools/optional-apps.py
--published-apps`: unchanged public 0.1.0 payload bytes are copied into a
private disk and all eleven old installed applications are exercised,
including reboot, TUIs, HTTP and file-error handling. This does not rebuild,
re-sign or replace the published repository or production trust pin.

## Contract for the dependent I/O milestone

At the original SMP foundation checkpoint, the gate covered **whole**
descriptor, filesystem, socket, network and virtio calls, including long
polling waits. CPU count alone did not remove the resulting syscall stall.
The dependent implementation uses owned pinned jobs and explicit domain
leases; see [ownership, retirement and scheduling contracts](io-concurrency.md).

Do not release the gate around an existing call that holds Rust references
to a process, descriptor table, socket, filesystem node, DMA buffer or
in-flight request. Do not retain a `current()`/task-slot assumption across
unlock, nor let a waiter complete into a retired address space. Narrowing
the gate requires explicit stable ownership/pinning, in-flight lifetimes,
completion/cancellation and lock-order contracts. It must preserve the
lock-independent rendezvous/stop paths and CPU-private return-frame rule.
Releasing the gate opportunistically around the existing polling loops
does not satisfy those contracts.
