# Cooperative I/O implementation checkpoint

Syscalls execute as owned, stackless Rust futures in 32 permanent, aligned
64 KiB job slots (2 MiB fixed kernel storage, not process-owned frames).
Each job owns its original register frame and bounded arguments/buffers.
Installation checks the actual future size/alignment. A future is pinned
before its first poll, never moved, and destroyed only after completion.
The existing task entry and CPU dispatch stacks are not continuations.

The fair kernel gate protects every poll and all shared subsystem state.
`Pending` unwinds the entire Rust dispatch stack before the existing
idle/return paths release the gate. There is no new unlock within a driver
or a borrowed call chain. User roots are never activated for job polls.
Only one bounded poll per eligible task is attempted in a round-robin scan;
pending jobs are eligible again after 1 ms, and an otherwise idle CPU halts
until an interrupt. Bootstrap alone drives futures synchronously before
tasks/APs start. CPU charges include actual polls, not blocked wall time,
and polls obey the same ancestor group eligibility checks as user dispatch.

There is deliberately **one active syscall job per process**, identified by
its monotonic task ID. Other sibling syscalls queue, rather than borrowing
mutable process state concurrently. This includes sibling diagnostics and
console calls; independent processes' console, pipes, RAMFS, clocks, CPU and
memory diagnostics do not acquire the disk transaction lease. User-mode
sibling instructions can continue until exit/fault starts retirement.
No new public call, structure, limit, or nonblocking API is introduced.

Exit or fault immediately quiesces peers, invalidates the process's remote
CPU leases, and prevents any further sibling user returns. If a job is
pending, it **drains before teardown**: a transaction is not dropped or
replayed halfway through a commit. Its result is discarded in favor of the
process's exit/fault status. Queued, unstarted jobs are discarded. Descriptors,
sockets, address spaces and task/process slots remain owned until the active
job and its destructors finish. No suspended future can target a reused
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
outer-lease snapshot, never borrow an in-flight IMAGE. There is no new large
extent cache. DMA requests copy submission metadata out of the device
reference, yield, and inspect completion in subsequent bounded polls. The
single request order, status/ring/fence checks, mandatory FLUSH and permanent
DMA quarantine/device failure after ambiguous timeout remain intact.

Network operations retain bounded job-owned buffers and socket indices.
Socket handles and owning PIDs are monotonic; only the owning process can
close them, and process serialization/retirement prevents reuse while its
job is pending. ARP, TCP ACK/window/receive/close waits yield between polls.
The single ICMP pending record has a FIFO ownership lease instead of being
overwritten by concurrent pings. Existing timeout=0, blocking deadlines,
partial send results and error propagation remain the synchronous ABI.

This is not a preemptible kernel or fine-grained multicore filesystem.
Bounded synchronous steps still hold the gate, including the RTL8139's
existing maximum 100 ms TX-slot wait. Validation and any remaining changes
for this checkpoint are tracked by its implementation session; this
document is not a claim that the full acceptance matrix has finished.
