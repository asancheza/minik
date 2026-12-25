# Native runtime control and diagnostics

The original ABI is unchanged. [Bounded jails](jails.md) use IDs 160-161;
IDs 162-191 remain reserved.
Runtime adds IDs 192–197; 198–207 remain unused. All calls use `int 0x80`.
`user::runtime` provides typed wrappers; the embedded `top` prints cumulative counters,
and `kill PID` requests native cancellation, not POSIX signals.

| ID | Arguments | Result |
| --- | --- | --- |
| 192 `PROCESS_KILL` | PID, 0, 0, 0 | 0: retirement accepted; eventual status 137 |
| 193 `RUNTIME_PROCESS_INFO` | live-slot ordinal, record pointer | 1 record, 0 end |
| 194 `RUNTIME_CPU_INFO` | logical CPU index, record pointer | 1 record, 0 end |
| 195 `RUNTIME_MEMORY_INFO` | record pointer | 0 success |
| 196 `WAIT_POLL` | direct-child PID, status pointer, 0, 0 | 0 live, 1 completed and reaped |
| 197 `CONSOLE_OWNER` | selected child PID (0: caller), 0, 0, 0 | 0 success |

Negative results are existing ABI errors. Kill requires root or the target's
UID; PID 0, init and self are forbidden. Missing/reaped PIDs return
`NO_PROCESS`. IDs are monotonically allocated and never reused. A zombie is
not a new cancellable target. Repeated requests during retirement are harmless.
There is no arbitrary thread kill, suspend/resume, signal delivery or full
kernel preemption.

Cancellation first rendezvous-parks remote user contexts and revokes their
leases. Unstarted jobs and non-running waiters cannot return to user mode.
An installed pinned syscall is **not dropped**: it is polled to completion,
including its borrowed buffers, mutex tickets and guards. Console and pipe
waits retire directly; TCP/ARP/transmit waits observe retirement on bounded
polling boundaries. Disk commits retain their existing ordering and timeout
behavior; timed-out DMA storage remains quarantined until late completion.
Resources are released only after the active job's destructor completes.
Kernel-drain scheduling is not blocked by the retiring process's CPU quota.

`WAIT_POLL` accepts only a direct child and rejects an existing blocking waiter
with `BUSY`. On result 1, status is copied to checked user memory, then process
frames, task quotas and descriptor/socket state have been reclaimed before
return. There is no zombie-status retention after successful poll/reap.
Original `WAIT` behavior is unchanged.

Console ownership is **opt-in**. A shell must call `console_owner(0)` before
spawning background work. The first controller retains exclusive transfer
authority; only its live direct child can be selected. That child's live
descendants inherit input eligibility, allowing `sh -> pkg -> interactive app`,
but siblings and their descendants do not. Selecting the controller itself
allows only the controller, not its background children. Retiring ancestors
and reparented orphans lose input eligibility. Selected-child retirement
restores the controller; controller retirement clears the policy. This affects
console reads only, not output or reads from pipes/files. It is not a POSIX
terminal/session or a multi-shell terminal multiplexer.

## Counter definitions

`RuntimeProcessInfo.state` is 0 live, 1 retiring, 2 zombie. Names are NUL-padded.
Enumeration ordinals are snapshots, not stable handles: use the returned PID.
Read at two times and subtract counters to obtain interval deltas.

- `user_us`: cumulative interval from the last user-return boundary to the
  timestamp captured at trap entry, aggregated over the process's threads.
  This excludes gate waiting and asynchronous syscall polling. It includes
  the small assembly transition overhead and is **not precise instruction CPU
  time** or dispatch residency. TSC intervals also include host descheduling
  of a virtual CPU: they are not calibrated host/guest utilization. They can
  exceed wall time for multithreaded work.
- `kernel_us`: time handling/polling the process while owning the kernel gate.
  Gate contention, idle time, bootstrap and unattributed scheduler work are
  excluded. CPU records aggregate the same two attribution classes, with a
  monotonic `sample_us`. These counters are not total-core utilization; do not
  invent an idle percentage from their sum.
- `owned_frames`: actual physical frames owned by the published process
  address space, including user data and page tables, not virtual heap size.
  Memory records separately report allocator-managed usable/free frames and
  the sum of published process ownership. Reserved kernel/boot memory is not
  included in allocator-managed usable frames.
- `io_wait_us`: time a selected I/O syscall spends between pending polls or
  blocked descriptor retries, including outstanding waits at sample time.
  `io_completed`, `io_latency_us`, `io_max_us` count terminal syscall results
  (including errors), cumulative latency and maximum latency from first poll
  to terminal result. Selected calls are WRITE/READ_KEY, FD_READ/WRITE/OPEN/SEEK,
  READ_FILE/WRITE_FILE, STORAGE_FLUSH, SOCKET_CONNECT/SEND/RECV/CLOSE. These
  include scheduling delay; they are **not hardware device latency**, DMA busy
  time, transferred bytes or invented I/O throughput. Cancelled waiters without
  a terminal syscall result do not increment completed count.

## Guarded stacks and validation

Permanent CPU dispatch stacks remain 64 KiB and task trap stacks remain 32 KiB.
Supervisor-only NX mappings use fresh permanent physical frames at
`0xffffffffa0000000`, stride 128 KiB, with absent pages on either side.
Slots 0–3 are dispatch, 4–35 task trap, 36–43 emergency IST stacks.
All mappings are installed before publishing user address spaces or starting
APs. User stack addresses and bounds, 128 MiB guest RAM, trap ownership and
NMI stop/ack lifetimes are unchanged. NMI has a separate IST from page/double
fault reporting. Fatal reports include CPU, RIP/RSP, CR2, error-bit decoding
and the stack-region slot; user reports preserve exit status and original
fault prefix while adding TID/CPU/RSP/error.

Inside the existing ARM-native `minik-storage-dev` image (`--pull=never`):

```sh
make image
python3 tools/runtime.py --cpus 1 2 4
python3 tools/runtime.py --disk --cpus 1 2 4
make image KERNEL_FEATURES=guard-fault ISO_ROOT=build/guard-iso ISO=build/guard.iso
python3 tools/runtime.py --guard-iso build/guard.iso --cpus 1 2 4
```

The fatal harness deliberately pushes across an actual dispatch-stack guard
and checks the isolated halted guest's IST report and NMI stop/ack completion.
Never use that ISO as the normal boot image. Disk tests provision private
temporary images, suspend real QEMU block requests and verify successful commit
drain or timeout/reuse/late-DMA quarantine with exact free-frame baselines.
