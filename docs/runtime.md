# Native runtime control and diagnostics

The original ABI is unchanged. [Bounded jails](jails.md) use IDs 160-161;
IDs 162-191 remain reserved.
Runtime adds IDs 192–201; 202–207 remain unused. Argument/environment calls
use 148–152; 153–159 remain unused. All calls use `int 0x80`.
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
| 198 `TERMINAL_MODE` | 0 raw / 1 cooked, 0, 0, 0 | 0 success: caller's mode/inherited default |
| 199 `TERMINAL_POLL` | 0, 0, 0, 0 | controller-only: 1 cooked Ctrl-C, 0 none |
| 200 `TERMINAL_INFO` | TerminalInfo pointer, 0, 0, 0 | 0: actual `mode: u64` |
| 201 `TERMINAL_READ` | console fd, buffer pointer, byte capacity, timeout ms | byte count or error |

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

Native x87/SSE2 images follow the same exclusive task/CPU lease and retirement
rules. Captured user state is copied only after lease validation; a revoked
lease cannot overwrite a reused slot. Fresh slots never inherit retired FP
state. See [the eager FPU entry/return contract](fpu.md).

`WAIT_POLL` accepts only a direct child and rejects an existing blocking waiter
with `BUSY`. On result 1, status is copied to checked user memory, then process
frames, task quotas and descriptor/socket state have been reclaimed before
return. There is no zombie-status retention after successful poll/reap.
Original `WAIT` behavior is unchanged.

The physical Console initially belongs to init's live primary child. The shell
claims its controller with `console_owner(0)`; only that controller can select
itself or a live direct child. Selected-child retirement restores the controller.
Physical input now belongs to the **selected PID and Console open-file
description**, not every descendant holding an inherited descriptor. This is
an intentional authority tightening: a physical-console launcher must explicitly
delegate input rather than rely on `sh -> launcher -> app` ancestry. Output and
ordinary file/pipe reads are unaffected.

On a controlling PTY slave, the legacy `CONSOLE_OWNER` call is restricted to
that terminal's session leader. It selects the caller or a live direct child;
the selected child and its live descendants can read, while siblings remain
blocked even if they inherited the same process group. Read readiness and
blocked-reader wakeups respect this PID selection. It does not change process
groups or grant physical Console authority. Explicit PTY foreground-group
changes, terminal attachment and jail-session renewal clear the legacy
selection. Separately delegated terminal descriptors retain their existing
access rules.

The existing graphical-console transport retains its separate controller and
descendant rules. This change does not add a graphical PTY or make the two
transports interchangeable.

## Bounded LocalFD transport and physical Console loans

`user::pty` exposes the following typed calls. Despite the module name, this
layer does not yet allocate PTY endpoints.

| ID | Operation |
| --- | --- |
| 275-276 `TTY_GET`, `TTY_SET` | Read/set the 24-byte `Termios` record for a terminal descriptor |
| 282 `PROCESS_SESSION` | Read the 40-byte `SessionInfo`, create a session, or set a process group |
| 287 `LOCAL_PAIR` | Allocate a connected local stream pair |
| 288-290 `LOCAL_LISTEN`, `LOCAL_CONNECT`, `LOCAL_ACCEPT` | Bounded jail-scoped named local connections |
| 291-292 `LOCAL_SEND`, `LOCAL_RECV` | Transfer bytes and up to four descriptor rights |
| 293 `LOCAL_PEER` | Read the 16-byte creation-time peer identity |
| 294 `FD_DUP` | Duplicate a descriptor while retaining its open-file description |

The arena has 16 connections, 4096 bytes per direction, 16 queued rights records
per direction, eight listeners and at most eight pending connections per
listener. The existing per-process descriptor limit and 128-description pool
remain bounded. Exhaustion and invalid arguments return explicit ABI errors;
receiving into an insufficient descriptor table does not consume the message
or activate a loan. Local streams are not network sockets or a complete POSIX
socket implementation. Closing an endpoint is supported; syscall 301 half-close
is not part of this layer.

`SessionInfo` reports real inherited PID, parent, session, group and terminal
identity. Session/group changes are validated against live processes and jail
visibility, not fabricated successful results. The physical terminal accepts
only the exact `Termios::RAW` and `Termios::COOKED` presets (`min=1`, `time=0`);
other configurations return `UNAVAILABLE`. Non-terminal descriptors return
`NOT_TTY`. The legacy scalar terminal ABI above is unchanged.

A selected physical-console process may send its Console description through
LocalFD. A loan becomes active **only after a successful checked receive** by
the intended process. While active, only that PID using that same open-file
description can consume input; the issuer, other inherited aliases, siblings
and unrelated descriptions cannot. Duplicate aliases do not create another
principal. Issuer, receiver and controller must remain live with the recorded
UID/GID, session, jail and controller epoch.

Death, successful identity/session/jail changes, controller replacement,
transport closure or loss of the receiver's last matching alias revoke the
loan and restore saved Console mode/open-file flags. Failed operations and
genuine no-op context changes do not revoke it. Pending rights retain their
FIFO/generation identity: a stale queued transfer cannot revive an earlier
loan after revocation or descriptor-slot reuse.

The physical framebuffer mirrors the existing bounded ANSI grid and consumes
real PS/2 input when no GUI owns the display. GUI acquisition/release resets
keyboard parser state; the adapter yields while the GUI owns the framebuffer.
UART remains available. This is not a new window manager, full terminal
emulator, resize service, signal subsystem or graphical PTY.

### Console regression gate

After building `build/console-runtime.iso` and its matching
`target/console-runtime` user library, `tools/console-runtime-gate.py` builds
private fixture-SH variants against the current kernel and ABI. It changes no
production ISO or source disk. Run both controller-context variants on 2 and
4 CPUs with UART and real PS/2 delivery. The fixture checks exclusive reads,
open-file aliases, FIFO/preflight behavior, live context revocation, read-only
rights, death and exact resource reclamation. Every run must halt with status
33 and report 65536-byte dispatch stacks with at least 8192 bytes of margin.
The fixture uses actual endpoint close, not unsupported half-close 301.

The accepted initial eight-case matrix retained at least 27728 bytes of stack
margin with 128 MiB RAM. Its dedicated arenas occupy 157824 bytes for local
connections, 1984 for listeners and 11752 for the physical grid; default user
quotas and stack sizes were not increased.

## Arguments and inherited environment

| ID | Arguments | Result |
| --- | --- | --- |
| 148 `GET_ARGV` | ArgVector pointer, 0, 0, 0 | 0: complete owned record |
| 149 `GET_ENV` | EnvVector pointer, 0, 0, 0 | 0: complete owned record |
| 150 `ENV_SET` | name pointer, name bytes, value pointer, value bytes | 0: atomic replacement/add |
| 151 `ENV_UNSET` | name pointer, name bytes, 0, 0 | 0: removed (absent is harmless) |
| 152 `SPAWN_VECTOR` | SpawnVector pointer, 0, 0, 0 | positive child PID |

`ArgVector`/`EnvVector` are repr(C) records with `count: u64`, `used: u64`,
then respectively 512/1280 bytes of counted NUL-terminated UTF-8 strings.
Argv has at most 128 entries and a nonempty argv[0]. Environments contain at
most eight `NAME=VALUE` strings; names match `[A-Za-z_][A-Za-z0-9_]*` within
16 bytes, values have at most 128 UTF-8 bytes without NUL. `used` includes
terminators; unused trailing record bytes have no meaning. User wrappers
validate returned records before exposing `.iter()` or environment `.get()`.

`SpawnVector` has six u64 fields: explicit executable pointer/length,
unchanged raw command pointer/length, ArgVector pointer, and stdio pointer
(0 inherits the complete table; otherwise points to three existing descriptors).
Raw text retains its original 256-byte limit independently of argv. Checked
user pointers/counts/UTF-8/NULs/reserved syscall arguments fail before publishing
a child. Existing loader rollback, cwd/root/jail/identity/DAC, task/frame quotas
and descriptor inheritance apply unchanged. Environment is inherited, not
supplied by pointer or shared with the parent. Original spawn calls still use
their original executable/raw-text parsing, while exposing an ASCII-whitespace
argv snapshot to new consumers. No original public record or ID changed.

## Opt-in cooked console

Default input remains raw for old binaries, including direct/`pkg run` immutable
ABI-1 payloads. The shell's `terminal cooked` selects an inherited default for
new launches; its prompt editor always stays raw. See [shell rules](../user/SHELL.md)
for quoting, PATH, EOF and all-stage cancellation. Mode is caller-owned, requires
a console stdin, and cooked selection requires an existing controller.
Physical mode changes require the authorized Console description; ineligible
callers cannot change the selected owner's mode/input. Graphical-console
descendants retain their transport's existing inherited-mode behavior.
Selecting raw preserves READ_KEY/TUI byte semantics for eligible callers.
After explicit cooked opt-in, an old binary becomes raw on its first READ_KEY,
not its first screen paint; earlier Ctrl-C remains a cooked cancellation.
Controller polling never consumes raw keys. Ordinary cooked bytes are buffered
for the eligible console reader, and foreground Ctrl-C is an event only for
the existing controller, not a new kill authority or signal.

Cooked lines are bounded to 256 bytes including newline, support echo/backspace,
short reads and Ctrl-D short-line/empty EOF. Switching to raw retains buffered
bytes; pending empty EOF/cancellation returns BUSY instead of dropping an event.
Transfer/retirement resets the old owner's buffer, and all cancellation still
uses the original pinned syscall drain/quarantine contract above. No async
disk job or borrowed memory is dropped to deliver a terminal event.
Without a controller the console is always raw. A controller entering a jail
loses its mode and buffered input with its authority; fresh jail descriptors
cannot consume the previous controller's pending line.

`terminal::info()` reads the effective selected console mode for an eligible
caller, or its own inherited mode when ineligible; it requires console stdin.
Save/query/restore uses this actual mode, not a termios emulation. There is no
kernel screen-dimension or resize API: UART does not know host window size.
ANSI is passed through on UART and mirrored by the bounded physical grid.

`terminal::read_timeout(fd, bytes, milliseconds)` is console-only and honors
the current mode. Limits are 4096 bytes and 60000 ms; timeout 0 is nonblocking.
No input by the deadline returns `WOULD_BLOCK`, **not** fake EOF. Cooked empty
EOF is zero bytes; raw Ctrl-D/Ctrl-C remain bytes 4/3. Checked buffers and
descriptor/mode/ownership restrictions are unchanged. Waiting cooperatively
polls the existing pinned job/scheduler, with no userspace busy-spin; retiring
waiters finish through the same cancellation/drain path. It is not a generic
fd poll, PTY, signal mechanism or POSIX timed termios read.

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
  address space, including user data, page tables and dynamic ownership records,
  not virtual heap size. Untouched [demand reservations](memory.md) own no frames.
  Memory records separately report allocator-managed usable/free frames and
  the sum of published process ownership. Reserved kernel/boot memory is not
  included in allocator-managed usable frames.
- `io_wait_us`: time a selected I/O syscall spends between pending polls or
  blocked descriptor retries, including outstanding waits at sample time.
  `io_completed`, `io_latency_us`, `io_max_us` count terminal syscall results
  (including errors), cumulative latency and maximum latency from first poll
  to terminal result. Selected calls are WRITE/READ_KEY, FD_READ/WRITE/OPEN/SEEK/TRUNCATE/SYNC,
  READ_FILE/WRITE_FILE, STORAGE_FLUSH, TERMINAL_READ, SOCKET_CONNECT/SEND/RECV/CLOSE. These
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
python3 tools/test-shell-terminal.py
python3 tools/shell-terminal.py
python3 tools/shell-terminal-published.py
make image KERNEL_FEATURES=guard-fault ISO_ROOT=build/guard-iso ISO=build/guard.iso
python3 tools/runtime.py --guard-iso build/guard.iso --cpus 1 2 4
```

The fatal harness deliberately pushes across an actual dispatch-stack guard
and checks the isolated halted guest's IST report and NMI stop/ack completion.
Never use that ISO as the normal boot image. Disk tests provision private
temporary images, suspend real QEMU block requests and verify successful commit
drain or timeout/reuse/late-DMA quarantine with exact free-frame baselines.

## Device IRQ diagnostics

Additive ID 211 `DEVICE_IRQ_INFO` takes RDI=`DeviceIrqInfo*`, with RSI/RDX/R10
all zero, and returns zero or an existing negative ABI error. It is denied
inside jails like other global hardware diagnostics. `user::runtime::device_irq_info`
and the existing `probe irq` expose the initialized 72-byte record (nine `u64`
fields); the original CPU/Network/Storage records and ABI version are unchanged.

`network_line`/`disk_line` are validated INTx lines; zero means absent or
unavailable, not IRQ 0. `network_irqs`/`disk_irqs` count top halves that actually
observed nonzero hardware status, not packets, sectors or successful requests.
`spurious` counts delivered vectors with no registered pending status.
`halt_wakes` counts nonspurious device IRQ entries from ring 0 (the normal
runtime ring-0 interrupt window is HLT), not every idle interval or a CPU
percentage. `early_polls` counts jobs actually polled before their safety
retry deadline because their device generation changed. It can remain zero
when timers/scheduling reach the deadline first.

`network_status`/`disk_status` are cumulative OR masks of real device ISR bits.
They preserve RX/TX/error/link and virtio completion/configuration-change
evidence independently of deferred consumption. They are not event counts,
nor proof of successful DMA, filesystem commit, throughput or reduced CPU
utilization. All fields are independent atomic snapshots, not a transactional
sample across devices or CPUs.
