# Native tmux C port

This is a limited native port of upstream tmux 3.5a, libevent 2.1.12-stable and
ncurses 6.5. Release archives, licenses and SHA-256 checksums are retained in
`upstream/` and `sources.json`. Selected musl Unicode sources retain their
original copyright/license and are pinned separately in `width.json`.

`make c-tmux` builds freestanding x86-64 dependencies and the actual application
against Minik's C runtime, not Linux libc. Use the ARM development container with
the dependencies declared in the root Dockerfile; builds use two jobs. Artifacts
remain disk-only. Existing source markers refuse changed patches or manifests;
use a fresh generated source tree rather than overwrite unverified edits.
The parser build requires the declared `bison` package. A cached development
image created before that declaration must be refreshed or supplied that
dependency explicitly; no host compiler or generated-parser substitution is used.
The native libevent build explicitly runs its upstream
`include/event2/event-config.h` target before selecting `libevent_core.la`;
the core-only target otherwise skips Automake's normal built-source pre-pass.

Verified: native `libevent_core.a`, `libtinfow.a` and the actual upstream tmux
executable build, and `make check-tmux-port` passes portable adapter tests.
Those tests use host-only native-record fixtures, not a guest kernel.
`make tmux-host-version` builds the real upstream host application and runs only
`tmux -V`; it does not start a host server and is not Minik execution evidence.
The historical `e752b2b` ELF is 925360 bytes, with 196 loaded pages and separate R-X/R/RW segments,
SHA-256 `d0e23f77a99fa81f334da5e282e9c3e41bdeb4756abb0c3acee4ecd49eab3bee`,
no unresolved symbols, interpreter or dynamic dependencies. The allocator's
384-page ceiling remains unchanged; available heap is also constrained by the
original 512-owned-frame process budget after ELF, stacks and page tables.

The selective modern-baseline build with the numerical C runtime is 929456
bytes and 197 loaded pages (806912 bytes), SHA-256
`a5d0ea0e02dd5d6000f74342c59890382e9e0c0c29542c35a8ae8d6f6231ce92`.
It retains the same upstream sources, patches and native PTY wire records.
Historical guest results below do not certify a different kernel or this new
artifact. For a corrected composed candidate, run
`python3 tools/tmux-session.py --iso PATH_TO_PRIVATE_ISO --cpus 2 --probe-tty --attach-probe`
and repeat with 4 CPUs. This remains a native PTY oracle, not graphical/PS2 proof.

The frozen `844b2e3` checkpoint in private QEMU guests with 2 and 4 CPUs and
128 MiB each ran `/data/tmux -V`
three times, producing `tmux 3.5a`, and rejected an invalid option. Every exit
recovered the exact initial free-frame count and the original shell remained
usable. Evidence is in `build/tmux/startup-{2,4}.log`. This establishes native
startup, not server sessions, panes, detach/attach or a usable tmux demo.

The current adaptation replaces all three nested ncurses entry-reader scratch
arrays with per-call heap buffers, with cleanup on every parser return. No global
scratch storage or stack/quota increase is used. `make check-tmux-ncurses` tests
the actual patched reader against a compiled xterm entry, malformed input and
both file/parser allocation failures, including descriptor cleanup. Host failure
injection is not guest evidence. `make tmux-terminfo` compiles six genuine entries
with the same mixed-case directory layout as native ncurses, instead of using
the host filesystem's independently detected layout.

Private 2/4-CPU, 128 MiB guests passed valid/missing/malformed terminal lookup,
real foreground-server IPC, kill-server and exact free-frame recovery. Run
`python3 tools/tmux-session.py --cpus 2 --terminfo-only` and repeat with 4.
Evidence is in `build/tmux/session-terminfo-{2,4}.log`. Full session creation,
two actual PTY panes, byte-exact shell output, successful list/capture commands,
kill-server and exact free-frame recovery now pass both profiles. Evidence is in
`build/tmux/attach-checkpoint-panes-{2,4}.log`. That historical pane checkpoint
alone did not establish successful interactive attachment.

The session harness now waits for a subsequent, genuinely executed native `echo`
completion command rather than the first `minik> ` in captured pane stdout.
It strips only its own input echo, including job-notification redraws, and keeps
application errors and captured prompts. The revised terminfo lifecycle passes
both CPU profiles with exact frame recovery. Failure transcripts are saved even
when the shell is blocked; diagnostic commands cannot replace the original error.

An optional disk-only probe reads inherited fd 0 through native TTY_GET 275
without changing its mode. In the development container, build it with
`make c-program C_SOURCE=user/tmux/test-tty.c C_OUTPUT=build/tmux/tty-probe CFLAGS=-Iuser/tmux/include`,
then run `python3 tools/tmux-session.py --cpus 2 --probe-tty`.
The actual two-pane run reports `NATIVE_TTY flags=48 min=1 time=0`. The isolated
kernel/shell output-mode fix preserves native OPOST/ONLCR while changing input
mode through 198; explicit full-state RAW through 276 and physical-console
behavior remain unchanged. The original exact pane-output oracle passes without
normalizing captured bytes or rewriting LF globally.

The separate CLI status-1 regression is fixed: upstream duplicates stdout
and closes its original descriptor for file-stream output, but the native
adaptation fatally restored blocking on that already-closed descriptor at exit.
Client cleanup now queries actual flags, skips only EBADF for already-closed
standard streams and retains fatal errors for other query failures. Actual
list-sessions, list-panes and capture-pane commands return successfully in both
CPU profiles. Native fatal diagnostics now reach stderr when the upstream
verbose log is absent; debug logging remains disabled.

`make check-tmux-attach` builds a separate disk-only PTY driver. It requires
actual output from both pane shells, real Ctrl-B/d input, a client detach
acknowledgement and exit status 0, a surviving server, then kill/reclamation.
It does not fake terminal query replies. Both native 2/4-CPU, 128 MiB profiles
now pass actual attachment, Ctrl-B/d, client status 0, server survival,
kill-server, UTC creation-date output and exact frame recovery. Actual inherited
slave attributes remain `flags=48 min=1 time=0`.

Two independent defects blocked attachment. The verified delegated-terminal
kernel fix `b948450c90dfa36f548371c221cc283f2d6a05ed` permits reads through an
already-authorized noncontrolling terminal descriptor while retaining the
own-controlling-terminal foreground/session restrictions. After that fix,
tmux's paste heuristic still used coarse one-second UTC timestamps, classifying
ordinary prefix keys as pasted input. The MINIK-only session interval now uses
the real monotonic millisecond clock; UTC activity timestamps and upstream's
paste threshold remain unchanged. The unchanged PTY driver needs no new input
pacing, disabled paste detection or output normalization.

Default creation dates previously contained uninitialized bytes because the UTC
ctime adapter called unsupported general `strftime`. It now formats the genuine
Gregorian UTC result with checked fixed-width output, rejecting unsupported
years. Portable tests cover the epoch, leap day and range failures; both native
profiles verify the actual creation-date command. This does not implement local
timezones or general `strftime`. Attach transcripts remain separate from the
original pane oracle: `build/tmux/session-attach-{2,4}.log`, SHA-256
`b480997d95451e4172d7990cbfe2027f821703b02c5013137cfa5f77dd0b5aa5`
and `c612d973d44a869fa5414f6b4e8b491eb41846848052be5f436f433b8f236f1b`,
respectively. `build/tmux/verified-attach-native.log` records both PASS results.

Inside the ARM development container, run `make check-tmux-startup` with
`CARGO_BUILD_JOBS=2`. It builds a separate `build/tmux/minik-tmux.iso`, installs
the executable only on private MinikFSv4 disks and exercises both CPU counts.
No live VM or original data disk is accessed.

The application-local headers are declarations, not a promise of full POSIX
support. Implemented wrappers use the native PTY, poll and local IPC records;
unsupported terminal settings fail explicitly. UTF-8 conversion and Unicode
width handling are real portable code, independent of an installed locale.
The C environment now reads API 297's separate 3088-byte record: at most 16
entries, 32-byte names and 128-byte values. Updates use 298 and pane spawn uses
299. The original 149 record remains 1296 bytes; only an unavailable 297 falls
back to it, never an oversized environment. Portable tests cover long names,
empty versus absent values, exact bounds and preservation on failure.
Realtime queries use an explicitly named coarse UTC snapshot with one-second
CMOS resolution; monotonic queries have one-millisecond resolution. UTC ctime date
formatting, real licensed Unicode classification/case conversion and pattern
matching are included. The common C runtime still rejects unsupported
`gettimeofday` precision and installed timezone/locale assumptions.

Local IPC uses genuine bounded scatter/gather, short stream I/O and ancillary
descriptor transfer; insufficient receive capacity leaves messages unconsumed.
Supported native signal notifications dispatch synchronously at poll EINTR
boundaries, not as POSIX asynchronous handlers. General signal blocking masks,
CLOEXEC, physical baud/drain settings, fork/exec job helpers, socket metadata,
regex and glob expansion explicitly fail rather than return fake
success. Native filesystem nodes are files/directories, so lstat equals stat
without invented symbolic-link or timestamp fields.
The kernel foundation includes the verified 300/301 contracts; application
`shutdown` now uses native endpoint half-close 301 and rejects invalid directions.
The pane wait adapter still uses legacy known-PID waiting, not typed termination
causes from 300.

The platform patch uses upstream's foreground `-D` server mode and native
pathname IPC, with clients connecting to an existing guest server. Pane creation
uses atomic native argv/environment/cwd/PTY spawn, never fabricated fork/exec
returns. The verified session/pane/attachment path is not complete POSIX or
general terminal-application compatibility certification.
Do not deploy this checkpoint to a live VM.

## Selective modern integration boundary

The independently applicable userspace cut follows the basic/text/compression
source units without importing their historical kernel ancestry. A clean native
ARM rebuild produces the same 929456-byte, 197-loaded-page ELF
`a5d0ea0e02dd5d6000f74342c59890382e9e0c0c29542c35a8ae8d6f6231ce92`;
the portable adapter and checked extended/legacy environment fixtures pass.
The shared runtime's corrected null/chmod syscall numbers are 307/308; this
tmux adapter calls neither those numbers nor the reserved USB 304/305.

Runtime `3fb27d160edae087135cbed6d9b51adfba2fa11c` is not attachment acceptance.
The unchanged native driver creates a new client session/controlling terminal
through syscall 299. The server receives its authorized slave descriptor over
native SCM, but its read syscall 27 returns EACCES (13), drops the client and
causes IPC EOF before a detach acknowledgement. Both the historical and current
unmodified ELFs reproduce this failure. A graphical client sharing the server's
controlling-terminal topology does not establish this independent-session case.
Private tracing instrumentation is not included in this cut.

The shared kernel owner's correction
`c6ce4abf7cac361df9741a0dea29e80abe76e72f` restores the authorized
noncontrolling-PTY case without changing physical Console delegation. On private
ISO `cdda262a01df154a09a18a43004191ce6ec56d44267fbfa72f5ba0e5dec9dcef`,
the same uninstrumented ELF and unchanged native driver pass with 2/4 CPUs and
128 MiB: both panes render, Ctrl-B/d produces the genuine detach acknowledgement,
the actual client wait status is zero, the server survives, and server shutdown
recovers the exact free-frame baseline. The native PTY probe observes flags 48.
Transcripts `build/tmux/session-attach-{2,4}.log` have SHA-256
`bc921e4d4d074a595d08022a7972298a68fc237c7e099303c6cf1ab459f0209c`
and `2ff55596ffc538e15711c415fde192adc212d9b56cebfe40ba782fe292be3577`.
Final ROOT/USB/Linux/physical-Console composition remains a separate gate.

A subsequent clean aggregate build with this extended C environment also passes
all sixteen command oracles, original C foundation, numeric/FPU isolation and the
same tmux attachment oracle on that corrected ISO with 2/4 CPUs. The complete
runtime host suite passes, including the explicitly modeled old-kernel
environment fallback. Aggregate log
`build/ports-integration/all-modern-c6-native.log` has SHA-256
`5d786d1361e1e66f456e681b218bb2f076ab30be6c8b592b29d1423a1475dc3c`.
This is not full original compatibility acceptance: the unchanged
`tools/c-compat.py` separately exposes `probe io` failing its read-only standard
input write-denial assertion on both CPU profiles (the byte is actually written).
Its preceding original C/file-persistence and filesystem-resource checks pass.
The shared runtime's explicit PTY stdio is legitimately duplex; its descriptor
flags must not be silently upgraded or downgraded to satisfy an old assertion
about descriptor numbers. The integration owner approved retaining the outer C
compatibility oracle while moving the probe's permission checks to genuinely
read-only/write-only file and pipe descriptors, including byte/offset/reclamation
checks. This userspace cut changes neither the probe nor its expected denials.

The shared fixture correction is frozen separately as
`c1889c00ef34a38e0866e20b2a2266103284a590`, atop `c6ce4ab`, with no new
descriptor permissions or tmux adapter changes. Rebuilding the actual probe
and private kernel produces ISO
`6551a887febeb8612f1b2dff5ab09079d744fc940cb06269e40663fbfdb92bf5`.
The unchanged outer `tools/c-compat.py`, C foundation and genuine tmux
attachment/detach/client-status-zero/reclamation gates pass with 2/4 CPUs and
128 MiB. All sixteen command oracles, exact codec bound and full numerical/FPU
state/reuse checks pass both profiles on that same ISO. Logs
`build/ports-integration/c188-original-compat-tmux.log` and
`build/ports-integration/c188-all-command-numeric.log` have SHA-256
`46459991e4a674e9ac63e0e39e81cfa7ed263d73b0a65931a0822db736bb59b1`
and `68b510bf7db89930d4ed120d6e8801ff6c0efb748a13f1cb2b32bd4205d44b43`.
This closes the isolated native compatibility gate, not final ROOT physical
Console/USB/Linux integration.

The subsequent physical-Console PTY proxy exposed two shell regressions:
missing nonzero exit reports and discarded command typeahead. Neither the
application nor the original tmux marker-based driver was changed to hide them.
The owner's frozen correction
`a08be9a7fd8a156c150ac5aface8c7dbbfb5abb9` fixes both. A complete private rebuild,
ISO `7a6015b33dcea46d7b288038f0303d26b731d7e982888b2b2f6209a40e8c6363`,
passes all sixteen command/error/exclusive/decoded-size-limit oracles, original
outer C compatibility, C foundation, full numeric/FPU isolation and the unchanged
tmux attachment/typeahead/detach/client-status-zero/reclamation gates with
2/4 CPUs and 128 MiB. The native terminal probe now observes genuine RAW flags 0,
min 1, time 0. Production ELF
`a5d0ea0e02dd5d6000f74342c59890382e9e0c0c29542c35a8ae8d6f6231ce92`
remains uninstrumented and unchanged.
The complete log `build/ports-integration/a08-full-native.log` has SHA-256
`fd5d45182dbd74e05d3e6e1c74672d5a799739472df15ef819fed27e2f2d3c17`;
attachment transcripts have SHA-256
`3449f4222325e32e71252fe363da78cb90899df5a71c209d99cc7effcb15b462`
and `eb405aec41987c3243a8c8826960e568170c0ab0c73e6299faa552797af0284b`.
This is the closed physical-proxy gate, still separate from the ROOT writer's
final USB/Linux composition.
