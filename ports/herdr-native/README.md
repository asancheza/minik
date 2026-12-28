# Native Herdr platform bridge

**Current result:** original Herdr TUI0.9.5 now runs inside Minik with its
original daemon and a real interactive PTY shell, including detach/reconnect
and complete shutdown/reclamation. The modern-Console composition is recorded
under [modern native integration](#modern-native-integration).
The earlier sections retain
historical failures; they are not the current TUI status. GPUI remains unported.

**Import boundary:** this userspace/PAL unit requires the genuine native runtime
through `a08be9a7fd8a156c150ac5aface8c7dbbfb5abb9`, composed over modern Console
`5c3b5e354c1d803da1c642b38686b52bd1e87198`. Private native acceptance is not
main/UTM deployment. The runtime preserves selected-PID, OFD loans and principal
checks; matching syscall numbers without those semantics is not sufficient:

| Consumer | Required contract |
|---|---|
| `crossterm.rs:47`, `:66`; `tui_terminal.rs:86` | Real PTY273/274; termios275/276 with24-byte `Termios`; geometry277/278 with8-byte `WinSize`; controlling terminal/foreground279. |
| `portable_pty.rs:39`, `:326`; `tui_platform.rs` | Session282 with40-byte `SessionInfo`; process/group signals283 and signal mask/take284/285; actual slave stdio before child dispatch. |
| `interprocess.rs`, `ipc.rs`, `reactor.rs` | Actual local streams287..294, peer credentials293, directional poll281 and true half-close301; retain existing OFD-rights and physical-console behavior. |
| PAL `src/env.rs:23`, `:46` | Extended297/298 environment:16 entries,32-byte keys,128-byte values,3088-byte counted vector. Legacy149 remains unchanged. |
| PAL `src/process.rs:327`, `:362` | Null307; generic spawn302 with80-byte record, exact argv/env/cwd/stdio and flags, reserved arguments zero; typed wait300 and cached child status; PTY spawn299. |
| `observation.rs:6`; PAL `src/paths.rs` | Authorized process-snapshot193 modes1/2 and genuine boot identity mode3; exact loaded executable303, not the metrics-only193 mode0. |
| `files.rs:122`, `:127`; PAL `src/fs.rs` | Real open/create permissions and locks, null307/chmod308, file sync233, permission-checked device flush81 for directories. |
| PAL `src/alloc.rs:24`, `:63` | Real VM reservation235 and quota query239; complete owned-page accounting, lazy commitment and failure-atomic rollback. |

The explicit privileged spawn flag4 selects4096 total owned pages,10MiB ELF
and64 initial heap pages; flag5 also creates a new session. Flags0/1 retain
LIGHT512,2/3 retain LARGE2048, and6/7 are invalid before importing any input.
Private selection is not inherited, filename-based or allowed inside a jail.
Stacks remain64KiB. C512 pages are selected only by actual quota239==4096,
not by a process name or a requested flag; legacy/host C remains384 pages.
The original TUI ELF exceeds9MiB, so merely
importing userspace without the explicit private loader is not usable
integration. Syscall306 is outside this port and must not be reassigned.

The isolated import also includes the extended environment vectors and typed
297/298 wrappers. Their bounded conversion retains the eight-entry legacy149
format unchanged. Existing applications still use the legacy calls; the new
kernel handlers must land before Herdr can use the extended wrappers.
The remaining typed SDK operations are imported without replacing main's
reservation accounting or legacy descriptor helpers. They do not install
kernel handlers: in particular, process observation modes193/1..3 require
the matching kernel implementation and must not run against the older kernel.

`pty.rs` implements the terminal/process slice of the actual pinned
herdr-core platform interface (`b7a5ad18f4c96ed49d1242d7aa43dc07abfde70e`,
`crates/herdr-core/src/platform/unix.rs:746-939`). It runs with the Minik
Rust std PAL, using the shared kernel's actual PTY/process ABI. It is **not
a Herdr core daemon, a replacement client, or a completed UI port**.

`reactor.rs` adds actual native local-stream readiness for original Tokio
`AsyncRead`/`AsyncWrite` traits and async listener accept. One64KiB native
worker blocks on FD_POLL plus a cancellation pipe. Up to eight registrations
are rearmed on WouldBlock; registering a waker then retrying the actual
operation closes the lost-readiness race. Dropping registrations wakes the
poller, and stopping the reactor wakes pending futures with an explicit error
before joining its worker. This is a bounded Minik backend, **not Mio/epoll
compatibility** or a replacement for original Herdr.

Implemented: atomic explicit argv/environment/cwd spawn with a new session,
process group and controlling tty; nonblocking master I/O; independently
owned reader/writer handles; two-descriptor level-triggered poll with
cancellation on PTY release; termios, resize, foreground/group signals and
observed native child status. Readers/writers share an `Arc` owning the real
master OFD instead of consuming extra entries in Minik's bounded fd table.
Closing the cancellation pipe wakes both loops; closing the final master
causes genuine kernel hangup. No host PTY, fork emulation or fake reactor
is used.

The private std probe executes real Minik `sh` input/output/pwd/exit,
typed empty/spaced/UTF-8 argv and all16 environment entries in a native child, concurrent
blocked reader/writer cancellation, replacement PTY creation and repeated
failed-spawn cleanup. Descriptor counts must recover within the live parent;
whole-process free pages must recover on success and panic-abort.
The reactor probe adds20 timer-delayed32KiB transfers over genuine local
streams, EOF, three real pathname listeners and bidirectional frames, three
shutdowns with pending reads, and registration-capacity failure/reclamation.
Those frames test transport, not an executing Herdr RPC server.
Use the build and 2/4-CPU guest commands in `../rust-std/README.md`.

## Explicit integration gaps

The separately owned `core-local-gates.patch` applies feature gates to original
network/runtime/API/stream sources, not replacement implementations. After
`tools/prepare-herdr-core.py`, run
`python3 tools/apply-herdr-local-gates.py --stage build/YOUR_STAGE`.
The applicator preserves the default `remote` feature and original OpenRPC
schema. Local builds use the real `iroh-base` identity types and original
platform-independent QR encoder; absent remote operations fail explicitly.
Host-only AWS-LC stays available for the original Unix authenticated IPC fallback.

Native checks require
`--config 'target.x86_64-minik.rustflags=["--cfg", "getrandom_backend=\"custom\""]'`.
The platform supplies getrandom 0.4's Rust-ABI `__getrandom_v03_custom` hook
using real Minik randomness; the separate source-gating patch does not implement it.
Source gating is not evidence that the original native holder, daemon,
autostart or UI compiles, links or executes.

- The `--native-platform` staging option selects these real IPC/PTY exports
  in original core's platform module. Original core/holder/API/CLI now compile
  and link natively; the original CLI runs with the explicit large-native
  profile described below. The separate std filesystem/fd/process/IPC/console unit runs
  in native guests. This does not establish original daemon or UI execution,
  std networking or universal Mio/POSIX compatibility.
- Spawn uses the committed extended environment record with syscall299.
  Rust std reads297 and updates/unsets298; empty values stay distinct from unset.
  The source-derived15-field fixture plus a test variable survives unchanged.
  This bounded16-entry/32-byte-key/128-byte-value ABI is not universal upstream
  environment compatibility: excess entries fail explicitly before spawn.
  Legacy149/286 layouts remain unchanged.
- Default spawn stays cooked. The shared native `sh` now requests its own
  raw stdin; the probe waits for its actual prompt, verifies termios changed,
  then exercises LF and CR input without parent-side raw-mode shortcuts.
- The adapter now consumes typed WAIT_EXT300 without changing legacy WAIT5.
  Normal exit255 stays a normal exit, native terminating signals preserve
  their real cause, and an x86 fault returns a descriptive error rather than
  a fabricated POSIX signal. Completed results, including faults, are cached.
- Resize, foreground and signals return explicit `io::Result`, unlike upstream
  Unix methods that discard failures. Original holder callers now propagate
  or log those results, including the shutdown signal path. `hang_up` sends genuine native HUP to the
  terminal groups and the probe observes signal1. Stopped jobs/SIGCONT and
  the Unix stopped-job hangup algorithm are not implemented.
- Queued native notifications can interrupt poll. This returns the real
  Interrupted error; the async reactor propagates a native poll failure to
  pending futures and stops. The genuine TERM hook is wired into original core;
  full daemon signal dispatch/recovery remains unexecuted.
- Async write shutdown now uses genuine LOCAL_SHUTDOWN301: queued output
  drains before peer EOF and reverse writing remains usable. The separate
  local probe exercises bidirectional shutdown/readback. Receive HUP wakes
  read interest, not write interest. The separately frozen directional kernel
  correction now filters both returned events and scheduler wakeups, so a
  WRITE-only wait on a full reverse queue parks after peer write shutdown.

The official core/TUI/app sources and their MIT/Apache notices remain
unchanged in the pinned source checkout. This new adapter does not rename
those programs or substitute itself for them.

An actual fresh `cargo check --locked --offline` of original `herdr-core`
with the private std sysroot and `x86_64-minik.json` reached native dependency
builds: Ghostty initially required a missing Zig0.16 executable; unconditional
AWS-LC0.47 failed on missing target `stdlib.h` and `sys/types.h`. Evidence:
`build/herdr-core-native-check.log`. This check did not reach a complete
core compilation, so it is not evidence that later OS dependencies work.

`tools/prepare-herdr-core.py` now stages the complete pinned original archive,
including assets/licenses, with an explicitly diagnostic `minik-local`
dependency selection. Default remote dependencies remain selected; native
local checks disable the network dependencies and Tokio net/process/signal
features rather than pretending that Unix or Mio exists. Core Rust sources
are unchanged, so this alone is **not a functioning local feature**.
The actual native check reaches original `herdr-core` after compiling
Ghostty, serde, TOML, clap and schemars, then reports missing native
platform/console/Stream/Pty exports and still-unconditional network/transport
types and calls (260 compiler errors). Evidence:
`build/herdr-core-local-check.log`; staging identities record the exact
original/staged manifests and unchanged core-source digest.

With `--native-platform`, `ipc.rs` supplies the original synchronous stream,
listener and asynchronous split-stream surface using real local descriptors.
Clones share timeouts and descriptor ownership; dropping the writer genuinely
half-closes the endpoint without discarding its reader. The local probe verifies
5000-byte duplex traffic, sync/async accept, timeout inheritance, writer-drop EOF,
reply-close detection and exact reclamation in 2/4-CPU 128MiB guests. The separate
std/Tokio regression also passes against the directional kernel correction.
The selected original platform check reduces the missing-export/type errors to
225, not a successful core build; native source hashes accompany its identity.

Native LOCAL_LISTEN288 names are descriptor-owned kernel bindings, **not VFS
socket inodes**. The wrapper validates UTF-8/NUL/128-byte limits. Binding now
reserves a real0600 regular-file discovery marker and retains its exclusive OFD
lock; transport remains the actual native binding. Original holder-generation
discovery reads and validates these real files, not simulated socket metadata.
Fresh markers are initialized under private temporary names, then atomically
published with RENAME_NO_REPLACE272 only after native listen succeeds.
Dropping a listener closes transport before removing its own marker.
Cleanup rejects active locks, foreign/arbitrary files and replaced nodes.
The retained-node comparison and unlink are separate operations: the state
directory must remain private, and this is not an atomic malicious-same-UID
rename defense or Unix unlink of a still-open socket.

Sync streams and async accepts verify real LOCAL_PEER293 credentials against
IDENTITY128 before exposing a connection. This rejects even a privileged
root-to-foreign-user connection that the underlying kernel permits. Anonymous
pairs and same-UID traffic remain usable. The native probe checks actual UID321
connect/accept rejection, exact128-byte binding with existing parents,
duplicate/live binding preservation, rebind after FD close, and unchanged
regular-file bytes through both bind and cleanup.

The marker probe additionally checks sorted legacy/generation discovery,
actual transport traffic, crash-stale rebind, live-lock preservation, replacement
data preservation and marker rollback when transport FD allocation fails.
Repeated2/4CPU128MiB success/panic cycles recover every page with unchanged
512-page/64KiB limits. Evidence: `build/herdr-markers-{2,4}cpu-test.log`.

`console.rs` supplies original attach's unbuffered stdin/stdout, raw-mode guard,
timed input and termination-notification surface. A real PTY child checks NUL,
Ctrl-C and escape bytes, exact 73x19 geometry, saved termios/descriptor restoration
and queued TERM cleanup with normal exit7. Piped stdin remains non-terminal and
reports actual EOF. Legacy consoles use their existing native mode query/set;
they do not expose geometry through this ABI, so geometry requests fail explicitly
rather than inventing a size. This selection still does not execute original attach.

```sh
python3 tools/prepare-herdr-core.py --source /path/to/pinned/herdr-core
PATH="$PWD/build/toolchains/zig-aarch64-macos-0.16.0:$PATH" \
RUSTC="$PWD/build/herdr-local-native/rustc-minik" \
  cargo +nightly check --offline --no-default-features --features minik-local \
  --lib --release -Z json-target-spec -Z build-std=std,panic_abort \
  -Z build-std-features=compiler-builtins-mem \
  --manifest-path build/herdr-core-local-source/crates/herdr-core/Cargo.toml \
  --target "$PWD/ports/rust-std/x86_64-minik.json"
```

Staging refuses to overwrite existing data; `--stage` selects another new
directory under this worktree's build folder. Original holder/API/schema
integration must resolve these real seams without fake RPC, cloned API types,
or silent removal of methods. The opt-in std PAL now consumes frozen
SPAWN_GENERIC302 and EXECUTABLE_INFO303 for atomic child env/cwd/stdio,
genuine new-session creation and exact executable path. Its separate local
guest verifies parent isolation, relative program resolution, environment
clear/unset/empty values and detached session identity on 2/4 CPUs, retaining
the existing 512-page/64KiB/128MiB limits. This is not original core autostart:
the following private file, FD-mode and null-sink integration is also needed
by original `client::spawn_service`/platform code.

## Native private files and detached services

`files.rs` consumes the independently frozen304/305 and OPEN26 unit. Files
are atomically published0600 with CREATE/EXCLUSIVE/MODE; recursive directories
are published0700 with the real DIRECTORY flag. Existing attributes remain
unchanged unless explicitly tightened through a retained directory descriptor.
An existing state temporary is opened once, checked through FSTAT against the
actual caller UID, then chmodded0600 and truncated through that same descriptor.
Foreign/non-file temporaries fail explicitly without unlinking or replacing
them. Publication uses genuine RENAME_NO_REPLACE272, and locks use native OFDs.

`process.rs` supplies original-shaped `spawn_detached`: explicit clean environment,
native NEW_SESSION302, actual EOF/discard stdio304, and the supplied real log file.
A64KiB reaper is reserved before spawning so thread exhaustion cannot create an
unobserved child; failed spawning cancels/joins it, and live parents reap actual
WAIT_EXT300 results. This is not fork/setsid emulation or a host process.

The local probe checks exact600/700 modes, existing-mode preservation, directory
tightening, no-overwrite bytes, lock conflicts, actual foreign UID321 rejection,
and std retained-file chmod after rename/unlink. Service fixtures survive their
parent's exit, receive an exact clean environment, have a real independent
session/no ctty, discard32KiB without a parent drain, write the supplied log and
disappear from native process enumeration after both orphan and live-parent
reaping. Failed spawn restores descriptors. Repeated2/4CPU128MiB success/panic
cycles retain the512-page/64KiB limits and recover all pages.

Fresh staging with `--native-platform --local-gates` reaches original core but
still fails71 diagnostics, down from89: remaining original exec/Tokio process,
holder/resume/identity/endpoint/policy wiring and serialization are not completed.
Evidence: `build/herdr-core-gated-private-service-check.jsonl` and its log.
No original core daemon/autostart/UI execution is claimed.

## Native asynchronous exec

`async_process.rs` supplies the Minik backend selected by original `exec.rs`,
not a replacement exec API or a fake Tokio process module. Real std
SPAWN_GENERIC302 children transfer their owned stdin/stdout/stderr descriptors
directly into the existing reactor without dup entries. Pipes retain their
reactor independently of the child; shutting stdin closes its actual writer,
instead of applying local-socket shutdown to a pipe.

Exit observation polls actual PROCESS_INFO16 zombie state with Tokio timers,
without reaping the leader before original exec's group cleanup. The subsequent
WAIT_EXT300 preserves/caches actual exit255, signals and faults. NEW_SESSION302
creates a verified independent group/no ctty; group termination uses native
negative-group signals283. Cancelled wait futures leave the child available.
Dropping an owned unfinished child kills/reaps it synchronously; this bounded
native cleanup differs from Tokio's Unix driver cleanup. Unowned exec is
explicitly Unsupported; separate services use `spawn_detached`.

Native tests transfer16KiB binary data through the genuine `sh -c 'cat | cat'`,
concurrently feed/drain/wait, preserve the unreaped leader until group cleanup,
check exit255/group kill/repeated wait, cancel an idle wait with a real timer,
and reclaim descriptors/pages after drop and failed spawn on2/4 CPUs128MiB.
The stager selects native process types/arguments only for Minik and records
the resulting core-source digest. Original default-remote host compilation
still passes; fresh native original core now fails60 diagnostics instead of71.
Evidence: `build/herdr-core-gated-async-exec-check.{jsonl,log}`.
Remaining sweep/holder/resume/identity/endpoint/backend glue is not hidden.

## Loaded identity and core termination

The native client caches EXECUTABLE_INFO303's full loaded-ELF SHA256 as its build
identity, not partial filesystem metadata, argv0, a current replacement file or
a truncated process name. The probe compares this complete hash with the host
builder's exact ELF oracle and checks a real child's parent PID via PROCESS_INFO16.
Core termination uses actual TERM notification registration284/take285 with Tokio
timers; a real signalled child exits normally7 after graceful handling.

Minik has no Unix login-capture helper: its staging branches do not claim one.
Native core launch retains the actual bounded parent environment and explicit
command overrides rather than clearing it through an absent login backend.
Other targets retain their original login/metadata behavior. Native2/4CPU128MiB
hash/parent/TERM and reclamation checks plus strict Clippy pass, and original
default-remote host compilation still passes. Fresh original native core now
fails54 diagnostics; no native daemon/UI is yet claimed. Evidence:
`build/herdr-core-gated-metadata-check.{jsonl,log}`.

## Runtime endpoints and original holder results

Native endpoint selection retains XDG_RUNTIME_DIR, an existing `/run/user/<uid>`,
and state-directory fallback. Unlike the Unix selector, unexpected identity or
runtime-directory errors propagate through the original `Paths::from_env` result.
The native path guard checks the actual128-byte address and47-byte filename
limits, including the original eight-hex holder generation. The probe binds a
real47-byte generation filename and rejects one byte above that boundary.

Autostart/status policies have no additional login-service restriction; actual
startup still uses the independently tested detached-process backend. Original
holder foreground queries now propagate native IO errors, while its one-way
resize/signal/release commands log native failures instead of discarding them.
Other targets retain their original implementations.

Strict Clippy, native2/4CPU128MiB endpoint/PTY/reclamation probes and the original
default-remote host check pass. Fresh original native core now fails44 diagnostics,
down from52; this is not an executing core or interface. Evidence:
`build/herdr-endpoints-{2,4}cpu-test.log`,
`build/herdr-core-gated-endpoints-check.{jsonl,log}`.

## Restart environment codec and release hashing

Minik's environment ABI accepts UTF-8. The original restart handoff keeps its
`OsString` pairs, with a native-only serde adapter that preserves order, empty
values, Unicode and case as UTF-8 string pairs. Non-UTF-8 serialization fails
explicitly; no unsafe byte-to-OS-string conversion or lossy replacement is used.
Other targets keep their original serde representation.

Native file SHA256 uses the real pinned `sha2` primitive and streaming4096-byte
reads, not subprocess utilities or a metadata substitute. Release hash IO failures
are logged and remain rejected by the original checksum check. The probe checks
an actual decoded child environment, empty/4096-byte RAM files against independent
hash oracles, missing-file errors and the complete embedded ELF against its loaded
identity and the builder's host oracle. RAM files remain limited to4096 bytes;
larger writable core state needs the existing disk filesystem, not a raised cap.

Strict Clippy and repeated2/4CPU128MiB success/panic reclamation pass. Default-remote
host compilation remains intact; original native core now fails39 diagnostics,
down from44. Original daemon/UI execution is still unverified. Evidence:
`build/herdr-codec-{2,4}cpu-test.log`,
`build/herdr-core-gated-codec-check.{jsonl,log}`.

## Real process observations and scoped cleanup

The separately frozen193 extension supplies authorized live process snapshots
and a genuine kernel-boot identity. Native wrappers consume its exact ABI types
through caller-owned mutable records, validate counted argv/environment/cwd and
preserve real birth/observation milliseconds. They do not synthesize `/proc`,
timestamps or command lines. Original foreground observations now use these
facts, including empty arguments, live environment and renamed working directories.

Scope tokens use MONOTONIC_MS66, the same clock as process births. Native cleanup
matches actual inherited HC_SCOPE tokens and their descendants, protects scoped
HC_RUNTIME processes and their descendants, and rereads PID/birth before signaling.
HUP/TERM/KILL escalation and bounded waits use real processes; observation/signal
failures propagate and are logged by the original core rather than becoming an
empty membership listing.

The probe checks actual argv/env/cwd, stable birth/boot, cwd rename, a descendant
that dropped its token, protected runtime descendants, another live scope and
true typed HUP exit. Repeated2/4CPU128MiB reclamation and strict Clippy pass.
Original native core now fails31 diagnostics, down from39; no daemon/UI execution
is claimed. Evidence: `build/herdr-observation-{2,4}cpu-test.log` and
`build/herdr-core-gated-observation-check.{jsonl,log}`.

## Native resume ownership and security observations

The original resume identity now receives real PID/birth, authorized parent and
numeric UID from193. Missing processes are Gone; other observation failures are
logged as Unknown, never treated as safe permission to replace a live process.
The actual UID128 also preserves the original unelevated-user policy, and shutdown
classification uses genuine HUP/TERM values.

State-directory checks open a real directory FD and validate retained-node FSTAT
owner/mode. Native launch validation uses the same opened file that the original
helper reads, checks its real FSTAT, and compares130's named node with that FD;
it rejects public/foreign files, replaced names and unlinked records. Minik has
no hardlink API: no synthetic link count is exposed. These are separate syscalls
within the original private/same-user trust boundary, not an atomic defense
against a malicious same-UID rename.

The probe exercises root/nonroot ownership, 0600/0640 files, 0700/0755 directories,
same-mode replacement, retained rename and unlink rejection.2/4CPU128MiB tests,
exact reclamation and strict Clippy pass; original host/default remote still
checks. Original native core31→16 diagnostics. Full OSC7577 shell/exec helpers,
daemon and UI remain unexecuted. Evidence:
`build/herdr-resume-security-{2,4}cpu-test.log` and
`build/herdr-core-gated-resume-security-check.{jsonl,log}`.

## Real local bridge and configured identity

Original `--via` runs the genuine Minik `sh -c` process backend and passes the
remote line as one quoted, counted argument. Empty/Unicode/quote/newline data is
preserved; no remote core or transport is simulated. Targets using POSIX script
expansion/redirection syntax fail explicitly because Minik's bounded shell does
not provide those semantics.

Machine identity has one optional source, the real `/etc/machine-id`; hostname
has one configured source, `/etc/hostname`. Missing machine identity stays None;
missing hostname is logged and stays empty, never a fabricated host/boot label.
Reads are bounded and malformed data fails visibly. The process environment
removes unsupported local X11/Wayland settings with explicit diagnostics while
retaining nonlocal X display settings and unrelated variables.

Native2/4CPU128MiB opaque-argument/configuration tests and exact reclamation pass;
strict Clippy and original default-remote host checks pass. Native original
core16→7 diagnostics, still not linked or executing. The remaining calls are
updater `process_exe/default_install_candidates/swap_in/can_replace` and OSC7577
`resume_shell/run_resume/resume_fallback`. Other-PID303 and real exec-in-place
do not exist; spawn+wait is not a substitute. Evidence:
`build/herdr-bridge-{2,4}cpu-test.log` and
`build/herdr-core-gated-bridge-check.{jsonl,log}`.

## Frozen initial CLI unit (14e9779)

The native staging now retains the original CLI entry, with a minimal Minik
`_start` calling it. Original core/holder/API/CLI check and link successfully.
OSC7577 replay and binary updating are explicitly unsupported, rather than
spawn+wait presented as exec, argv presented as loaded-image identity, or
success from an absent backend. Original host/default remote remains intact.
The actual process/security observations remain available for a later real exec
and other-PID303 implementation; no provisional ABI is consumed.

`tools/build-herdr-core-native.py` applies real size optimization, fat LTO,
single codegen unit, symbol stripping, the native allocator and user linker
script. Moving the4,262,989-byte original notices to a byte-identical streamed
`hc.notices` resource reduced the ELF7,419,120→3,155,184 bytes. Native-only
Ghostty function/data sections reduce it further to **2,962,672 bytes**.
Neither technique replaces logic or discards licenses. Install `hc.notices`
beside the eventual binary; a missing resource produces a visible error.

The previously frozen0552 build could not enter under the ordinary512-page
policy. The consumed memory-owner unit `e8325c79b0d75ffa6aeec21bb97a44ec34dca48e`
adds an explicit root/nonjailed pre-load profile: a4MiB ELF cap and2048 owned
pages. It preserves ordinary spawn,128MiB guests and64KiB stacks. This tree
retains the existing303 loaded-node/full-SHA identity when integrating its
loader. The actual kernel planner counts756 image-owned pages and821 with
64 heap pages plus their metadata; the WM's post-entry quota is not used.

The first admitted original CLI faulted in Clap's eager subcommand constructor,
which needed roughly160KiB of stack. Native staging now selects Clap4.6.7's
existing per-command deferred construction using
`#[cfg_attr(target_os = "minik", command(defer = true))]`. Commands, argument
types and the original CLI entry remain intact; other targets retain eager
construction and their original default remote build.

The rebuilt original `hc 0.1.23` completes `--version` and `run --help` inside
private2/4CPU128MiB Minik guests, three times each, with genuine
`profile: wait kind=0 status=0 detail=0`, exact page reclamation and unchanged
ELF/notices after halt. Ordinary spawning of the same image still rejects.
This is **CLI execution, not a runnable daemon/TUI/GPUI MVP**. Generic spawn302
remains light, including detached self-relaunch and holders; the new154 record
does not supply302's explicit environment/cwd/new-session contract.
Full daemon/holder startup, PTY sessions, detach/reconnect and UI execution
remain unverified. Runtime peak heap is not yet measured.

Reproduce this initial measurement from commit14e9779 with:

```sh
python3 tools/prepare-herdr-ghostty.py --source "$CORE_SOURCE" --sections
python3 tools/prepare-herdr-core.py --source "$CORE_SOURCE" \
  --stage "$PWD/build/herdr-core-native-deferred" \
  --native-platform --local-gates --ghostty-sections
python3 tools/build-herdr-core-native.py \
  --stage "$PWD/build/herdr-core-native-deferred" \
  --target-dir "$PWD/build/herdr-core-native-deferred-target"
```

Both stagers require the real pinned sources; the core stage refuses overwrite.
The build identity records original pins, actual source/library hashes,
ELF SHA/bytes/entry/pages, unchanged notices SHA and the actual kernel planner's
profile admission. Final ELF SHA:
`62400525048498d8b5921679a6f7f54581276c9a2212337f64d97833ba9b1fb4`.
The private v5 disk SHA is
`d0d94592853898bcbb20711972c978ed285938e776a11adf180245b1676e1932`;
the merged test ISO SHA is
`18bfb327972c3e1cd5a8b982a2cb2cee543f8674d8456a15e7d293ffeefb6562`.
Evidence: `build/herdr-core-native-deferred-v2-build.log`,
`build/herdr-core-native-deferred-host-default.log`,
`build/herdr-core-native-deferred-target/{identity.json,herdr-core.map,hc.notices}`,
`build/herdr-core-deferred-native-{2,4}cpu.json` and
`build/herdr-core-deferred-help-verified-{2,4}cpu.json`.
Those initial transcripts use the earlier private ISO `d4952063`; the final
source-snapshot rebuild is independently exercised below.
Failed test-selector and one initial disk-mount timeout transcripts are retained;
the correctly selected help and repeated light-rejection proofs pass.
No installed disk, UTM, shared checkout, release or stack limit was changed.

The committed `tools/large-runtime.py` regression also exercises the actual
loader fixture and original version/argument-help calls with exact reclamation
on2/4CPUs. Pass `--herdr-disk build/herdr-core-deferred-v5.img` and
`--herdr-identity build/herdr-core-deferred-v5-identity.json` with the private
`--iso`. The explicit identity contains the pinned core revision, complete disk
SHA and exact ELF/notices byte counts and hashes; omitting it retains the old
frozen-artifact oracle rather than silently replacing it. Both artifacts are
checked again after guest halt. Evidence:
`build/herdr-core-profile-final-image-proof.log` and
`build/large-runtime-proof/manifest.json`.

## Native shell command mode

The real native `sh` now accepts exact counted `-c COMMAND`, including empty
and UTF-8 data, without running its terminal editor or changing tty attributes.
The existing bounded executor handles genuine pipes/stdio and final-stage
status; normal exit255 is not a signal. Background/terminal-mode commands and
unsupported arguments fail explicitly. This does not introduce POSIX
command-list, positional-parameter or stopped-job semantics.

The separate local probe checks512 binary bytes through `cat | cat`, native
cwd/UTF-8 output, empty commands, exit7/255, actual last-stage status, failure
cleanup, no editor output, and untouched cooked PTY attributes with exact CRLF.
Three success/panic cycles reclaim all pages on2/4CPU128MiB guests.
The std/Tokio regression checks interactive shell input-raw/output-preserved
attributes against the independently frozen198 correction. No parent-side raw
override or output normalization is used.

The native platform now exports the original `shell_line`, `own_shell` and
case-sensitive `merge_env` shapes. Remaining original exec/holder/backend
integration is still necessary; this is not an executing core.
The fresh gated original-core check now fails89 diagnostics, with those shell
and environment exports resolved. Evidence:
`build/herdr-core-gated-shell-check.log`. The subsequent frozen null/private-file/
FD-permission integration is described above.

## Genuine hardware randomness

`random.rs` supplies the original `random_bytes` contract and a fallible helper
through native RANDOM_BYTES65, in chunks of at most256 bytes with exact-count
checks. Empty requests make no syscall. The actual getrandom0.4 custom Rust
ABI initializes its destination, propagates checked native error codes and logs
the original failure; it does not substitute a PRNG or successful zero fill.
The custom backend cfg is selected only for `x86_64-minik`, including the image
builder's encoded target flags. Host/default remote selection is unchanged.

The native probe exercises empty, multi-chunk and uninitialized-buffer fills.
Separate real QEMU guests with RDRAND disabled check native UNAVAILABLE, unchanged
direct-helper output on failure, custom error propagation and empty-fill success.
Both variants require exact page recovery on2/4 CPUs with128MiB:

```sh
python3 tools/build-rust-std-image.py --local
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/herdr-local-native.py --cpus 2 --no-rdrand
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/herdr-local-native.py --cpus 4 --no-rdrand
```

`prepare-herdr-core.py --native-platform --local-gates` applies the separate
original-source gates after staging this backend. The fresh original native
core check reaches its Rust sources but still fails94 diagnostics: remaining
platform/holder functions, original Tokio process call sites, persistence
OsString serialization, foreground/sweep and executable helpers.
Evidence: `build/herdr-core-gated-random-check.log`. No native core daemon,
autostart, attach or UI execution is claimed.

## Original Ghostty VT native prerequisite

`tools/prepare-herdr-ghostty.py` verifies the pinned core/Ghostty revisions and
unchanged tracked sources, then stages the original `ghostty-vt` crate in
`build/herdr-ghostty-source`. Its explicit Minik changes select Ghostty's real
`x86_64-freestanding` static backend with ReleaseSmall and pass a real custom
allocator at allocation/free call sites. Non-allocator null pointers and other
platforms are preserved. Original Apache-2.0 and Ghostty notices are retained.

`ghostty_allocator.rs` implements the actual allocator vtable and alignment
exponent contract. Small blocks use native System; blocks of at least64KiB own
real VM_RESERVE regions and release them with VM_UNMAP. Shrink/within-capacity
resize preserves the original allocation layout; growing remap copies/frees,
and failure preserves the original block. Native errors are reported explicitly.
The std allocator's384-page cap is unchanged. Merely routing everything through
its retained heap failed terminal construction; this direct VM path removes
that retention/fragmentation constraint without raising the512-page budget.

The separate probe runs the original safe Terminal wrapper at80x24, parses ANSI
and an exact OSC7501 working/progress/app report from a live native PTY child,
checks its observed exit7, and resizes to90x25. It also checks alignment,
shrink/grow/failure preservation, large VM reclamation and two simultaneous
64KiB-stack allocator workers. Three success and panic-abort cycles require exact
whole-process free-page recovery on2/4CPUs with128MiB and the default512-page
process budget. No desktop quota increase, host terminal or replacement parser
is used. This is a dependency prerequisite, **not an executing Herdr core/UI**.

On the current Apple ARM cross-build host, install official Zig0.16.0 privately
at `build/toolchains/zig-aarch64-macos-0.16.0/zig`. The official archive is
`https://ziglang.org/download/0.16.0/zig-aarch64-macos-0.16.0.tar.xz`, SHA256
`b23d70deaa879b5c2d486ed3316f7eaa53e84acf6fc9cc747de152450d401489`.
The builder verifies its version and records the actual executable hash.
It reuses selected native C string functions without C startup and links the
locked libm0.2.16 implementation for required C math symbols.

```sh
python3 tools/prepare-herdr-ghostty.py --source /path/to/pinned/herdr-core
python3 tools/build-rust-std-image.py --ghostty
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/herdr-ghostty-native.py --cpus 2
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/herdr-ghostty-native.py --cpus 4
```

The separate ISO, original-source/compiler/ELF hashes and logs live under
`build/herdr-ghostty*`; std/Tokio image and evidence paths remain separate.
Full core platform wiring, remote-feature dependency seams, general std OS
surfaces and the original TUI/GPUI backends still prevent a complete Herdr port.

## Original native core and holder crash reattachment

The follow-on unit consumes the memory owner's frozen
`20d5c302a58cf6d5de777cb4b7384e9dc253e74a` over14e9779.
Generic spawn302 retains its80-byte record and adds the explicit per-call
large-native flag2, combinable with new-session1. Only the original
`client::spawn_with_environment` self executable selects large; arbitrary
`std::process::Command` remains light512, including children of large parents.
Environment, cwd, stdio, session and actual303 loaded-image identity are retained.
Large still requires root outside jail; no privilege/quota inheritance is added.

Three native stack adaptations retain original behavior without larger stacks:
CLI variants use separate noinline dispatch functions containing their original
arms; each original RPC method parses, invokes and serializes in a separate boxed
future; std's counted argument/environment ABI buffer is zero-initialized directly
on the heap rather than copied through a3KiB stack temporary. Host/default remote
dispatch and the OpenRPC table remain original. Native Command setters preserve
each other's flag bits, including false/reset and both call orders.

The original daemon and original holder now execute inside private Minik guests.
Two cycles each on2/4CPUs with128MiB demonstrate real background self launch,
current-build holder handshake, live native sh on a PTY, cancellation of only the
core PID, and adoption of the **same holder and program** by a new core PID.
Original send/read returns the program's actual `/data/h` cwd after reattachment.
The interactive shell exits0; a separate original `sh -c "exit 7"` returns7.
Original wait/rm/server.stop finish the lifecycle, with exact free-page recovery
to27863/27831 and the original three-process census (init, shell, mem) after
every cycle. Server.stop
intentionally terminates holders/programs; it is not substituted for a crash.

Runtime endpoints are explicitly configured on real volatile RAM `/tmp/hr`,
while HOME/cwd/state are on persistent v5 `/data/h`. V5 rejects
RENAME_NO_REPLACE272 with FS_VERSION; no backend success or fallback is fabricated.
Kernel dispatch highwater is55776 bytes on every tested CPU, margin9760 against
the unchanged64KiB budget and8KiB guard. This narrow margin must be rechecked
when integrating further kernel work. Whole-process reclaim is measured; a
separate maximum allocator-heap measurement is not claimed.

Build in fresh paths, preserving the initial CLI artifacts:

```sh
python3 ports/rust-std/prepare.py \
  --sysroot "$PWD/build/herdr-self-native-v2/sysroot" --local-io
cp build/herdr-local-native/libminikalloc.a build/herdr-self-native-v2/
python3 tools/prepare-herdr-core.py --source "$CORE_SOURCE" \
  --stage "$PWD/build/herdr-core-native-self-dispatch" \
  --native-platform --local-gates --ghostty-sections
python3 tools/build-herdr-core-native.py \
  --stage "$PWD/build/herdr-core-native-self-dispatch" \
  --runtime-dir "$PWD/build/herdr-self-native-v2" \
  --target-dir "$PWD/build/herdr-core-native-self-dispatch-target"
docker run --rm --pull=never --network none \
  -e CARGO_HOME=/work/build/herdr-kernel-cargo -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" -w /work minik-storage-dev \
  python3 tools/build-runtime-profile.py \
  --snapshot /work/build/herdr-self-runtime-source
```

Install the ELF and byte-identical hc.notices with `tools/upgrade-image.py` into
a **new** v5 image from a stopped empty valid v4 seed, as for the initial unit.
The proof requires an explicit identity JSON with `core`, `disk_sha256` and
`files` entries containing each artifact's exact `bytes` and `sha256`.
It checks both files before execution and again after halt, and never modifies
the input image:

```sh
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/herdr-self-native.py \
  --iso /work/build/herdr-self-runtime-source/build/large-runtime.iso \
  --disk /work/build/herdr-core-self-dispatch-v5.img \
  --identity /work/build/herdr-core-self-dispatch-v5-identity.json
```

Final original ELF:2,979,056 bytes,735 ELF pages,760 image-owned and825 with
headroom under2048; SHA
`f66c7dba45b99146d6730e161d86c21050a7289aa43e3da744e7f2e98b7dccbd`.
Disk SHA:`3355dff8d0995ec54b383428bc1ac6416e59633300f3450e92333186e8d302d1`.
ISO SHA:`fb11eedca37b8e63782b906ba19367782b8664e22c0ff811a6db0e812faca7c4`.
Notices retain all4,262,989 bytes and SHA
`9e51d404192b73c1806afeb0d31950b2036a6bfb8dacead1209b6c761e904103`.
Evidence:
`build/herdr-self-native-full-proof.log`, `build/herdr-self-native-{2,4}.log`,
`build/herdr-self-generic-regression.log`, `build/herdr-self-probe-proof.json`
and `build/herdr-core-self-host-default.log`. The local PAL suite also passes
three exact-reclaim cycles on2/4CPUs, including five real profile/session-order
cases; generic full-context/permission/rollback and original version/help pass.
Runtime/TCP/console/cancellation and exact-frame regressions pass2/4CPUs in the
new source snapshot; ABI4 and the actual planner6 tests pass. Their logs are
`build/herdr-self-{kernel-runtime-regression,abi-tests,planner-tests}.log`.

This supersedes the earlier diagnostic core-startup blockers, **not the full
port boundaries**: TUI/GPUI execution, true in-place exec, other-PID loaded
identity, OSC7577 replay and updating remain unported or explicitly unsupported.
No UTM, installed release, shared checkout, kernel policy duplication, model
installation or larger stack is involved.

## Original TUI terminal backend prerequisite

The separately pinned original TUI0.9.5
(`fc0f99a5c54e40e60270c4f91c20ebaef03bb924`) is an older monolithic
application with its own server/protocol, not an already-compatible frontend
for core0.1.23. It has not executed inside Minik. GPUI is also still unported.

`tools/prepare-herdr-tui.py` checks the clean upstream revision and crossterm0.29's
original lockfile archive checksum, verifies every extracted cache file, and
stages the original sources and licenses without modifying either checkout.
Its Minik-only crossterm backend uses actual PTY termios, geometry, descriptor
poll/read and the unchanged upstream ANSI parser. Raw-mode restoration is
idempotent; invalid/non-terminal descriptors and malformed geometry fail
explicitly. Split UTF-8/escape input, delayed standalone Escape, resize events,
cursor-position replies and keyboard-enhancement replies are genuine terminal
traffic. A supported keyboard protocol with zero active flags remains supported.
Native escape sequences are bounded to4096 bytes; event-stream's separate waker
backend is not implemented. Host backends and native no-event selection compile.

The actual native regression runs three child PTYs per process, twice on each
of2/4CPUs with128MiB, including real null/piped descriptor rejection, raw
restoration,73x19→74x20 geometry and exact page recovery to27863/27831.
The136,064-byte stripped fixture SHA is
`65f4d4a05c06913c6f1a3e33263d54e02e5f9553c505e2aec9a23be3cb7c2f63`.
Its private ISO is the frozen core ISO above. Kernel dispatch margin remains at
least26928 bytes in this separate workload; the core's narrower margin is not
superseded. Evidence:
`build/herdr-crossterm-native-proof-final/{manifest.json,serial-2.log,serial-4.log}`,
`build/herdr-crossterm-{host,no-events}.log`.

With the matching prepared native std/allocator from the core unit:

```sh
python3 tools/prepare-herdr-tui.py --source "$TUI_SOURCE" \
  --crossterm "$CROSSTERM_CACHE" --stage "$PWD/build/herdr-tui-native-crossterm-final"
RUSTC="$PWD/build/herdr-self-native-v2/rustc-minik" \
CARGO_TARGET_DIR="$PWD/build/herdr-crossterm-probe-target" \
RUSTFLAGS="-L native=$PWD/build/herdr-self-native-v2 -l static=minikalloc -C link-arg=-T$PWD/user/linker.ld" \
cargo +nightly build --offline --release -Z json-target-spec \
  -Z build-std=std,panic_abort -Z build-std-features=compiler-builtins-mem \
  --manifest-path build/herdr-tui-native-crossterm-final/minik-probe/Cargo.toml \
  --target "$PWD/ports/rust-std/x86_64-minik.json"
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/herdr-crossterm-native.py \
  --out build/herdr-crossterm-native-proof-final
```

Staging also selects the TUI's own Ghostty44f2a44 native freestanding target,
with its real scalar implementation by default on Minik; other targets retain
their default SIMD policy. This is not substitution of the newer core's Ghostty
binding. At the terminal-backend cut, the original TUI check got past
crossterm/Ghostty and stopped at18 missing native platform items in filedescriptor0.8.3
(`RawFileDescriptor`, owned handles, poll/socketpair and stdio operations).
Portable-pty, interprocess and Tokio process/signal call sites still need their
own native integration at that cut; the updates below supersede those dependency
blockers, not the requirement to execute the original TUI.
Evidence: `build/herdr-tui-native-delivery-check.log`. Independently selecting
the TUI's own Ghostty package also passes native `cargo check`
(`build/herdr-tui-ghostty-native-check.log`); its allocation/runtime integration
and the full TUI have not been linked or executed.

The newly requested genuine core capture is
`build/herdr-framebuffer-20261227-live/03-herdr-core-live.png`, SHA
`c90650490423a3c36958fb6e1ea9fe487ed2df64f106cd6f9e6a651c6bc6b8ec`.
It is a lossless1280x800 QMP screendump after real PS/2 commands, not a rendered
log: original `hc` list/send/read shows the live original holder's sh PTY,
`HERDR_PTY_LIVE` and `/data/h`. The native minikwm viewer is unchanged; its shell
uses pipes, so list uses the real `ls | cat` JSON path rather than inventing
terminal geometry. Exit0/wait/rm/server.stop, viewer exit, exact reclaim27863 and
guest halt complete afterwards. `manifest.json` links exact commands and
artifact hashes; `serial.log` retains the full raw transcript. No UTM installation
or TUI/GPUI execution is implied.

## Original portable-pty, local streams and signal dependencies

The stager now selects a genuine Minik backend for the TUI's original vendored
portable-pty0.9. Unix/Windows-only filedescriptor, nix, libc and serial2 dependencies
and the serial module are not selected on Minik; their host selection is unchanged.
Native PTY allocation273 and process launch299 preserve argv, environment, cwd and
actual controlling-terminal semantics. Geometry and input/output use the existing
terminal ABI. The single writer emits real cooked EOF on drop. A real native std
waiter thread calls300 and publishes its observed typed status through a
Mutex/Condvar, making `try_wait` genuinely nonblocking and `wait` cached. Cloned
killers deliver HUP, with observed-status checks and bounded KILL escalation if
the child ignores HUP. Spawn/waiter failures kill and reap the owned child; requests
without a controlling terminal fail explicitly.

The original interprocess2.4.4 and ctrlc3.5.2 archives are extracted only after
matching their checksums in the pinned original TUI lockfile. Interprocess retains
its public listener/stream/name/half traits and dispatches to Minik native local
sockets. The backend supports real blocking/nonblocking operations, send/receive
deadlines, partial IO, cloned streams, correct split/reunite identity, kernel
peer PID/UID/GID, owned filesystem markers and retained-marker stale rebind.
It reuses the core's checked descriptor and retained-node marker helpers.
Same-user authentication is enforced using genuine kernel peer credentials;
supplementary groups are unavailable, not fabricated. Generic namespaced names
map to filesystem paths under the actual temporary directory, not a simulated
Linux abstract namespace. Deferred connect and automatic overwrite are explicitly
unsupported. Unnamed pipes use FD_PIPE with owned native std files. Native spawn
still only inherits descriptors explicitly selected as stdio, not arbitrary raw
FDs.

The original ctrlc handler thread consumes actual queued INT/HUP/TERM via284/285.
This backend exclusively owns Minik's process-wide signal notification mask; it
must not coexist with another independent SIGNAL_TAKE consumer. Duplicate library
handlers are rejected by the original ctrlc registration lock. Thread-creation
failure rolls back the installed mask, reporting any rollback failure.

With a **new** stage/output path, use the build command above and add
`--binary portable-probe` or `--binary interprocess-probe` to the proof command.
`build/herdr-tui-native-pty-ipc-verified` is the final dependency stage.
The native IPC fixture checks separate-process messages and observed peer PID,
64KiB bursts, full-buffer WouldBlock and send timeout, receive timeout, mismatched
halves, EOF, stale-marker rebind, unnamed pipe EOF and all three real signals.
The131,888-byte stripped fixture SHA is
`d2bf0868c521cb1a48fb25638890a29fef9b24d9a665a600cd049ec77571c9b8`.
Twice on each of2/4CPUs with128MiB, its processes return exactly27863/27831 free
pages, close every owned FD and halt. Evidence:
`build/herdr-interprocess-native-proof-frozen/{manifest.json,serial-2.log,serial-4.log}`.

The portable fixture additionally checks that input and resize are both delivered
without assuming a cross-thread ordering between them, and that an actual child
ignoring HUP is terminated by KILL. Its193,424-byte stripped ELF SHA is
`b416d6022baec7e9b73d75dd54055d660c8277d4de765043fa441be27150c654`.
Portable and crossterm regressions pass the same private2/4CPU128MiB cycles and
exact reclaim:
`build/herdr-{portable-probe,crossterm-probe}-verified-proof/`.
All four dependency host backends also compile unchanged
(`build/herdr-tui-dependency-host-check.log`). Native Clippy remains unvalidated:
its driver bypasses the custom compiler wrapper, while a direct-driver attempt
selects stock std source rather than the native PAL. Neither failure is counted
as a passing native lint run.

The original TUI check now reaches **49 diagnostics in its own native platform,
IPC dispatch, PTY actor and Tokio process call sites**, rather than failing these
dependencies. The TUI remains unlinked and unexecuted; Ghostty runtime integration,
a graphical real-PTY launcher, GPUI and UTM installation are not completed by
this dependency cut. Evidence: `build/herdr-tui-native-pty-ipc-verified-check.log`.

## Original TUI native platform and actual loader boundary

The follow-on platform unit supersedes the49-diagnostic/unlinked result above.
The complete original TUI now checks and links for Minik, and its original macOS
backend still checks. It does **not** execute under the frozen loader profile.
This is not a usable TUI/GPUI release or a change to the installed UTM image.

`tui_platform.rs` supplies real native descriptors, local streams, nonblocking
child pipes, EOF-based cancellation wakeups, send deadlines, clocks and terminal
initialization. A genuine generic302 NEW_SESSION child with slave stdio explicitly
attaches its controlling terminal through279; pipes are not presented as a TTY.
The original platform-independent PTY actor, input, configuration and direct
terminal attachment algorithms remain selected. Ordinary child commands stay
light; only the original self-daemon requests the explicit large-native profile.

Configuration ancestor validation uses actual STAT because native directory opens
return IsADirectory. Creation rejects public/foreign ancestors, and retained-file
validation compares the actual node, kind, owner and mode before truncation.
This retains the private/same-user trust boundary, not an atomic defense against
malicious same-UID replacement. RAM `/tmp` supplies the real socket markers and
locks; persistent `/data` file locking is not claimed to work.

Ctrlc remains the sole284/285 signal consumer. Its mask is installed before handler
registration, and its delivered bitmap distinguishes HUP/INT/TERM. Crossterm
observes resize through TTY_SIZE_GET without taking signals. Shutdown wakes
already-waiting and not-yet-waiting listeners through real stream EOF.

Ghostty44f2a44's original C terminal/Kitty API uses the previously verified real
allocator, not freestanding's failing null allocator. TinyIo calls genuine native
clocks and atomic/condition waits. Kitty file transmission returns an explicit
unsupported error; inline RGBA, retransmission and zlib data use original logic.
Native archive source fingerprints force Cargo to rebundle changed Zig code,
rather than silently reuse an older bundled archive.

The original glyph decoder's64KiB `stackFallback` was inlined into
`terminal.stream_terminal.Handler.apcEnd`, producing a73,832-byte frame even for
Kitty traffic with glyph mode inactive. Minik now uses that same supplied allocator
with a zero-byte stack fallback; the protocol limit, ownership and error paths
remain unchanged. Original zlib window/decompressor storage is also allocated and
freed through the real allocator behind a noinline native helper. Neither change
increases the64KiB stacks, quotas or128MiB guest memory. Other targets retain their
original stack storage.

All five native fixtures pass twice each on2/4CPU128MiB private guests, with typed
normal0, exact27863/27831 free-page recovery and real halt. The bridge covers
controlling PTY/raw restoration, child pipes, cancellation wake-before-wait, send
timeout, protected configuration, clocks/condition waits and typed signals.
The original Ghostty fixture covers real cells, fragmented Unicode, inline RGBA,
same-ID retransmission/generation and compressed RGBA. Its885,864-byte ELF SHA is
`e2ea6d71b17fa4eb857a7856c84c192d93db51295c5e785c3ae6bc90aa37d7e7`.
Evidence:
`build/herdr-{crossterm-probe,portable-probe,interprocess-probe,tui-bridge-probe}-v30-proof/`
and `build/herdr-tui-ghostty-v30-proof/`. These fixtures are not the product TUI.

Reproduce with a fresh stage/output path and the core's prepared native runtime:

```sh
python3 tools/prepare-herdr-tui.py --source "$TUI_SOURCE" \
  --crossterm "$CROSSTERM_CACHE" --stage build/herdr-tui-platform-native-v30
LIBGHOSTTY_VT_OPTIMIZE=ReleaseSmall \
ZIG="$PWD/build/toolchains/zig-aarch64-macos-0.16.0/zig" \
RUSTC="$PWD/build/herdr-self-native-v2/rustc-minik" \
CARGO_TARGET_DIR="$PWD/build/herdr-crossterm-probe-target" CARGO_BUILD_JOBS=2 \
RUSTFLAGS="-L native=$PWD/build/herdr-self-native-v2 -l static=minikalloc -C link-arg=-T$PWD/user/linker.ld" \
cargo +nightly build --offline --release -Z json-target-spec \
  -Z build-std=std,panic_abort -Z build-std-features=compiler-builtins-mem \
  --manifest-path build/herdr-tui-platform-native-v30/minik-probe/Cargo.toml \
  --target "$PWD/ports/rust-std/x86_64-minik.json" --bins
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/herdr-crossterm-native.py \
  --binary tui-ghostty-probe --large --out build/herdr-tui-ghostty-v30-proof
```

For the full original TUI, select the stage's root `Cargo.toml`, a separate
`build/herdr-tui-native-small-target`, and release opt-level=z/LTO=fat/codegen-units=1.
Keep the same native runtime, linker and ReleaseSmall flags. Strip the actual
target ELF using `x86_64-linux-gnu-objcopy --strip-all`, then run
`tools/herdr-tui-loader.py --elf ELF --out NEW_PROOF_PATH` in the same private Docker
environment. The full native build and original host check logs are
`build/herdr-tui-platform-native-v30-{full-build,host-check}.log`.
Python syntax, Rust formatting and diff checks pass. Native Clippy now also passes
`-D clippy::all` for all five probes using the actual Minik std/PAL. The new compiler
wrapper preserves the custom sysroot for Cargo's std-source discovery and removes
only the real rustc argument supplied to Clippy's workspace driver. It does not
substitute stock std or suppress lints. This supersedes the earlier native-Clippy
tool integration blockers, not a full-product lint claim. A redundant mode cast
was removed; the affected bridge again passes2/4CPU128MiB twice with exact
reclamation (`build/herdr-tui-bridge-v32-proof/`).

Use a fresh stage for subsequent runs. With the original build's native linker,
allocator and Zig environment, replace the custom `RUSTC` setting as follows:

```sh
MINIK_SYSROOT="$PWD/build/herdr-self-native-v2/sysroot" \
RUSTC="$(rustup +nightly which rustc)" \
RUSTC_WRAPPER="$PWD/tools/herdr-native-compiler.sh" \
CARGO_TARGET_DIR="$PWD/build/herdr-crossterm-probe-target" \
RUSTFLAGS="-L native=$PWD/build/herdr-self-native-v2 -l static=minikalloc -C link-arg=-T$PWD/user/linker.ld" \
cargo +nightly clippy --offline --release -Z json-target-spec \
  -Z build-std=std,panic_abort -Z build-std-features=compiler-builtins-mem \
  --manifest-path build/herdr-tui-platform-native-v32/minik-probe/Cargo.toml \
  --target "$PWD/ports/rust-std/x86_64-minik.json" --bins --no-deps -- -D clippy::all
```

Evidence: `build/herdr-tui-platform-native-v32-clippy.log`. The subsequent full
native build and genuine loader proof retain the byte-identical final TUI below
(`build/herdr-tui-original-v32-loader-proof/`); earlier immutable artifacts were
not overwritten.

The v30/v32 stripped original TUI is9,297,256 bytes, SHA
`23efefb55d6dacc89831681392ca23267bcbc1b2c8e770882923693d4e816962`,
entry9587740 (`0x924c1c`), with2278 image pages. PT_LOAD records are:
RX4194304/file=memory7207596; R11403264/file=memory2072217;
RW13475840/file10912/memory45480. They fit the existing ELF address range, but
not the frozen4MiB file cap or2048-page profile, even before stack/table/ownership
and heap headroom. Actual2/4CPU attempts reject before entry with
`control: profile spawn: input too large (-4)` and `sh: exit status 1`.
`build/herdr-tui-original-v30-loader-proof/manifest.json` records this as
**BLOCKED**, with exact reclaim/halt, not successful TUI execution.

A separately authorized loader-profile change and genuine full-TUI lifecycle
execution are still required. The usable graphical PTY launcher, original
daemon detach/reconnect/cleanup, GPUI, unsupported exec/updater surfaces and UTM
installation remain incomplete. Existing core/capture/kernel artifacts stay
frozen and separate.

## Native original TUI checksum storage

Inspection of the linked original TUI found a second definite stack violation:
`checksum::file_sha256` reserved65,792 bytes for its64KiB streaming buffer, before
any caller or file-read stack usage. Minik now streams through4096 bytes, as the
native core already does; other targets retain the original64KiB buffer. SHA256,
full-file coverage, input validation, mismatch errors and the original public
checksum functions remain unchanged.

The Ghostty fixture includes the actual staged original checksum module. It reads
its entire902,248-byte native executable through the original function and compares
the full SHA256 with genuine loaded-image303 identity, then checks the original
valid, malformed and mismatching verification paths. Original terminal/Unicode/
RGBA/retransmission/zlib checks still pass. Native Clippy passes for all five probes;
the checksum/graphics fixture passes twice on2/4CPU128MiB with exact per-boot
reclamation and halt. The final proof recorded27879/27831 free pages; it checks
equality within each boot rather than assuming an invariant baseline across boots.
Evidence: `build/herdr-tui-ghostty-v36-final-proof/`, fixture SHA
`b633c298bcf170e5550dce173153128c1251bfe3b3386da539d1b6c40ac8ee2b`,
and `build/herdr-tui-platform-native-v36-clippy.log`.

The full original TUI again builds natively and checks on its original host.
Disassembly now shows a4352-byte checksum frame. Latest stripped v36 ELF:
9,297,256 bytes, SHA
`2dd98e4e0fbc2a8237005af5a460eec82f4998c6a2a6ee1a0744a2ae50e53cc0`,
entry9587717 (`0x924c05`),2278 image pages.
RX4194304/file=memory7207564; R11403264/file=memory2072217;
RW13475840/file10912/memory45480. Genuine2/4CPU loader rejection/reclaim remains
recorded as BLOCKED, before entry, under the unchanged4MiB/2048-page policy.
Evidence: `build/herdr-tui-original-v36-loader-proof/manifest.json`,
`build/herdr-tui-original-v36-loader-proof.log` and
`build/herdr-tui-platform-native-v36-{full-build,host-check}.log`.
This supersedes the v30/v32 ELF identity, not the requirement to run the full UI.

An initial genuine native check of the pinned GPUI app0.1.21 first lacked locked
QuickJS revision605da483611a3548edb8c33fdff602e3f5f42076. Fetching that exact
dependency with `cargo fetch --locked` resolved the cache issue without changing
upstream manifests. The subsequent native check reaches mio1.2.3 and fails47
diagnostics: its platform module provides no Minik Selector/Event/Waker/
IoSourceState or TCP/UDP backend. This is a real remaining OS/dependency port,
not proof that GPUI compiles or that its renderer/window backend works.
Evidence: `build/herdr-gpui-{pinned-fetch,original-native-restored-check}.log`.
No replacement networking backend, fake event API or kernel change was introduced.
The foundation owner confirmed that its frozen7fe60c89 TCP/UDP objects remain
separate PID-owned socket handles, not FDs accepted by FD_READ/WRITE/POLL281.
Local/Listener descriptors are local IPC, not TCP. No frozen native std networking
backend with AsRawFd/fromRawFd or a TCP selector is available; numeric handle/FD
coincidences must not be treated as a conversion.

## Native entry-frame isolation

The v36 original `main` retained37,208 bytes while calling client startup.
Native staging now prevents the three long-lived server/autodetect/remote entry
functions from being inlined into that dispatcher. Native nested-configuration
validation loads/checks/drops its otherwise-unused configuration in a separate
noinline helper before entering the client or daemon. Original command processing
and validation remain in order; other targets retain their original configuration
binding scopes, lifetimes and entry function bodies.

Full native linking and the original host check pass. The original native `main`
now reserves1864 local stack bytes. `tools/herdr-tui-loader.py --unstripped FILE`
verifies that the symbol-bearing executable has identical entry, program headers
and loaded code/data to the actual stripped candidate, resolves the real original
main symbol and rejects a local reservation above8192 bytes. It captures the
actual disassembly inside a fresh proof directory and rejects a changed input.
This measures static local storage, **not full runtime stack depth or UI execution**.

Latest v40 stripped ELF:9,297,256 bytes, SHA
`384112b6bd00d619080a38d4d52a044f8c5ecee6abf6a1875a7a32db0ac202e1`,
entry9587515 (`0x924b3b`),2278 image pages.
RX4194304/file=memory7207372; R11403264/file=memory2072217;
RW13475840/file10912/memory45480. The unchanged native profile still genuinely
rejects before entry on2/4CPU128MiB, with exact reclamation and halt.
Evidence: `build/herdr-tui-original-v40-final-loader-proof/{manifest.json,main.asm}`,
`build/herdr-tui-platform-native-v40-{full-build,host-check}.log`.
This supersedes the v36 candidate identity; the kernel, core, capture, profiles
and installed UTM remain unchanged.

The original GPUI inverse dependency trace now identifies the source of mio:
herdr-shell's QuickJS HTTP client selects reqwest0.12.15, then hyper-util and
Tokio1.54.1, then mio1.2.3. Removing QuickJS would remove the app's genuine
scriptable interface, not complete its port. No such substitution is made.
Evidence: `build/herdr-gpui-mio-feature-tree.log`.

## Explicit private-profile consumer and real terminal launcher

The separately authorized kernel unit adds private spawn bit4 with a10MiB ELF
cap and4096 total owned pages. This application unit does not change the kernel,
ordinary LIGHT/LARGE profiles, Linux, or installed UTM. Native
`Command.private_native(bool)` defaults off and preserves the independent session
and LARGE bits; combining LARGE and private remains a kernel error. Only the
original TUI's self-daemon and the explicit `tui-terminal` launcher opt in.

`tui-terminal ORIGINAL_TUI [arguments]` requires actual terminal stdin/stdout.
It opens a real master/slave PTY, sets its size from the outer terminal, starts
the original executable with private+NEW_SESSION flags5 and slave stdio, and
forwards raw input/output and resize events without implementing a replacement
UI. Input backpressure is bounded to64KiB; partial writes are retained. Native
input flags/raw mode are restored and unfinished client children are terminated
and reaped on errors. The original detached daemon is not owned by the launcher.

Original native `_start` now distinguishes a Console from an attachable slave
by the real foreground-group query. The documented Console UNAVAILABLE response
skips only ctty attachment; genuine slave attachment and other errors retain
their existing semantics. The Console and real slave/new-session bridge pass
twice on2/4CPU128MiB with exact reclaim:
`build/herdr-tui-private-v3-bridge-proof/`.

All seven native dependency/launcher/profile-probe binaries pass Clippy against
the actual private PAL; launcher and profile consumer compile:
`build/herdr-tui-private-v4-{clippy,probes-build}.log`.
The complete original TUI builds against the same PAL, and the original host
check still passes: `build/herdr-tui-private-native-v4-{build,host-check}.log`.
Actual stripped v4 TUI:9,301,352 bytes, SHA
`cdf86028600d5b45c78e902c699f0d31f7843dac217ceb61c9a75d0d0605cc8a`;
launcher:82,776 bytes, SHA
`eb1fc7f1d51e8b598c18f769a834a2b21a5f484ab3b7c0f4e67d5a327c2c1d0a`.
On the unchanged legacy kernel, real launcher attempts return INVALID(-1),
normal status1 and exact reclaim twice on2/4CPU128MiB. This is a negative
compatibility/cleanup proof, **not original TUI execution**:
`build/herdr-tui-private-v4-legacy-denial-proof-02/manifest.json`.

After receiving the separately frozen private ISO, use isolated copies:

```sh
python3 tools/herdr-crossterm-native.py \
  --binary private-profile-probe --iso build/PRIVATE.iso --out build/NEW-profile-proof
python3 tools/herdr-tui-terminal.py \
  --iso build/PRIVATE.iso --tui build/ORIGINAL.elf \
  --stage-manifest build/herdr-tui-private-native-v4-stage/.minik-tui-stage.json \
  --launcher build/herdr-tui-terminal-v4.elf --out build/NEW-cli-proof
python3 tools/herdr-tui-terminal.py --full \
  --iso build/PRIVATE.iso --tui build/ORIGINAL.elf \
  --stage-manifest build/herdr-tui-private-native-v4-stage/.minik-tui-stage.json \
  --launcher build/herdr-tui-terminal-v4.elf --out build/NEW-ui-proof
```

These runners need the existing native QEMU/cross-objcopy tool environment.
Positive CLI/UI proofs retain the actual pinned source producer and reject changed
producer inputs; select the manifest corresponding to the supplied executables.
The profile probe checks actual quota/session/env/cwd, setter ordering/reset,
ordinary descendant non-inheritance and conflicting profiles. `--full` additionally
requires original UI output from live shell variable expansion, the same daemon
across detach/reconnect, original session stop, exact reclaim and halt. Neither
building the binaries nor running `--version` satisfies that full proof.

The20d-based private kernel's graphical Console still rejects geometry requests;
no invented80x24 fallback is added. Graphical presentation requires the separately
coordinated existing PTY-backed graphical-console cut. The following private
runtime follow-through supersedes the v4 pending-CLI status, but does not establish
full original TUI lifecycle or graphical presentation.

### Private runtime follow-through: v22, original UI still blocked

Consumed the separately frozen private kernel
`db8167d75542bf7be746bd49c0c379fdeee461af`, without kernel edits or composition.
Own ISO copy `build/herdr-private-db8167.iso` has SHA
`a5dc261844c92b9b395e3243cec6b9c3ebce8c0fa9a76d7084149a73e2b9e5a4`.
At this historical v22 cut, the limits were ELF10MiB,4096 total owned pages,
64KiB stacks, and C heap ceiling384 pages. Ordinary512/2048 providers and host production behavior
are not replaced by the private provider.

Native `Child.try_wait` now observes actual owned PROCESS_INFO16 entries, calls
WAIT_EXT300 only for a Zombie, and retains the typed cached result. The native
fixture covers alive observation, exit7, KILL, and repeated cached observations.
No signal0-as-exit-status proxy or new kernel operation is used.

Original Config/manifest loading and App construction are separated from the
boxed server future so their large initialization frames do not overlap.
Original configuration, deserialization, manifests, startup hooks and UI remain
present; native App initialization receives the actual preloaded summaries.
The host retains its original construction path.

The native allocator now uses real C realloc for shrink/growth, including moved
high-alignment payloads. An actual initial VM_GET_LIMIT239 value4096 enables the
private384-page virtual arena and compact layouts for allocations aligned at
most16 bytes: C already guarantees16-byte alignment. Layout mode remains stable
if VM_LIMIT238 is subsequently lowered. Reservation does not mean all pages are
physically committed. Ordinary providers and over-aligned headers retain their
existing representation.

The C allocator's optional weak `minik_alloc_extend_tail` provider reuses a free
contiguous private tail before asking for an entire new block. It does not raise
HEAP_PAGES: an allocation that would otherwise require5 new pages succeeds with
the actual4 remaining pages by extending an existing free tail. Without the
provider, or outside the actual4096-page mode, the old allocation path remains.
The provider and C allocator run under the existing native allocator lock.

Pinned regex-automata0.4.18 is extracted from its verified original lock archive,
SHA `ad8553b9b26413251cbf30e620595c7a41b3887f03da04579c0e6b0d6a06b4b2`,
with upstream licenses preserved. Native changes bound optional UTF-8 state
memoization to1024 entries, release completed compilation scratch/intermediates,
reserve exactly the retained final NFA state count, and bound optional regex
engine defaults to32KiB. Regex language, Unicode, capture semantics and original
fallback engines are retained. Host production defaults are unchanged. A default-off
`minik-memory-test` dev dependency feature exercises these actual dependency
changes on the host without spoofing the target OS.

Historical v22 original TUI:
`build/herdr-tui-private-native-v22.elf`,9,301,352 bytes, SHA
`1d35fdd1db624f8ed25d79ac158cf324fbecdb6b09d68e79d2359c2eddaea064`.
Matching launcher/PAL:
`build/herdr-tui-terminal-v21.elf`, SHA
`926ab8caf1dbdb8e00952931e0178aa076113a529b0e8d7b19788609115402a4`;
`build/herdr-tui-private-native-v21/sysroot`.
Matching C archive:
`build/herdr-self-native-v21/libminikalloc.a`, SHA
`54e056970054bf88918d09f2436c18104041d4e9039647cb57e5b67c27a01467`.
Do not reuse the old v2 archive after changing memory.c. The source producer
records the actual archive as a linker input, and the terminal runner verifies it.

Actual original CLI0.9.5 passes twice on2/4CPU128MiB, with normal0, exact reclaim
and HALT: `build/herdr-private-db8167-cli-v22-proof/manifest.json`.
Private context/allocator/process fixtures pass twice on2/4CPU128MiB:
`build/herdr-private-db8167-context-v21-proof/manifest.json`.
They cover alignment1/2/4/8/16/16384, in-place shrink, preserved aligned growth,
lowered-quota deallocation, failed growth without added mappings, physical
owned-frame accounting, mixed-block450000/320000B reuse, and the380-to384-page
tail-growth case followed by exhaustion. Source identities include memory.c.
All CPUs report64KiB dispatch-stack budgets at HALT; fixture minimum margin29184B,
final original-server negative minimum margin26928B.

The final original full TUI proof still fails:
`build/herdr-private-db8167-ui-v22-proof/failure.json`.
Its separate original foreground-server negative matrix reproduces the cause
twice on2/4CPU128MiB:
`build/herdr-private-db8167-v22-server-negative-matrix/manifest.json`.
It fails allocating32768B aligned8 with383/384 C pages assigned,
live1361824..1364544B and peak1380384..1382832B. Each foreground attempt exits
normal127, reclaims exactly to its within-boot baseline and reaches HALT.
This is C-heap pressure/fragmentation during real startup, not an ELF rejection,
kernel exception, successful daemon, or UI completion. The failed full proof is
host-stopped; do not transfer the foreground HALT claim to it.

Earlier controls remain distinct: v5/v7/v8 and subsequent initialization faults;
v15 allocation320000B from the10000-entry UTF-8 compilation memoization map;
v16/v17 final-NFA growth98304B; v18 allocation131072B; v19 exhaustion80B;
v20 allocation16384B at380 pages; v21 allocation32768B. The v13 host regex oracle
also had accidental doubled escapes, corrected in v14; that test bug is not a
guest regex diagnosis. Every retained control keeps its own ELF/log/disk identity.
No later CLI or fixture result certifies these failures as full UI success.

Native TUI and all seven native fixture binaries pass Clippy:
`build/herdr-tui-private-v22-clippy.log`,
`build/herdr-tui-private-v21-probes-clippy.log`.
The27 original manifest/native-cache tests and unchanged host production check
pass: `build/herdr-tui-private-v22-{manifest-tests,host-check}.log`.
TUI input, persistent daemon detach/reconnect, session stop and graphical/GPUI
presentation are still unverified. The shared main checkout, UTM and kernel
remain untouched; no deployment, push or pull request changes were made.

### Historical private512 follow-through: v30/v31, UI not usable

The user subsequently authorized private C512 pages (2MiB), retaining the
4096-page total process budget,10MiB ELF limit and64KiB stacks. The frozen
db8167 kernel and own ISO above are unchanged. The optional weak C page-limit
hook selects512 only for actual VM_GET_LIMIT239==4096. Other actual quotas and
standalone C retain384. Failed quota queries do not enable growth; lowering
the quota below already assigned C pages rejects further growth before unsigned
subtraction. Existing allocations retain their representation.

The private contiguous virtual reservation now contains512 pages, not an
up-front512-page physical allocation. Tail growth, demand commitment, metadata,
page tables and the rest of the process remain subject to the real4096-page
quota. No filename inference, profile inheritance, additional heap expansion,
stack enlargement or kernel change was introduced.

Fatal allocation reporting snapshots the C counters under the existing lock,
formats in a fixed256-byte stack buffer and writes through actual FD_WRITE28.
It does not initialize stdio, allocate error strings or run cleanup. A failed
stderr write reports the failure and complete diagnostic on stdout; if that
also fails, a fixed legacy-console diagnostic is attempted. Process exit is
normal127. Experimental v28/v29 reporters incorrectly used FD_FLAGS280, not
FD_WRITE28; their failed fixtures are retained and are not certified results.

The final private fixture v31 requires an unchanged4096-byte full RAM log and
the actual stdout fallback containing the2MiB allocation failure. Its
107,336-byte ELF SHA is
`5a886909b16e4d04267644ea18cfe92dc95af2b94c3896ed0a0ddb074754dec5`.
`build/herdr-private-db8167-context-v31-proof/manifest.json`, SHA
`6984b6db0f4201b19441e4ea316fcb980196baf0a9c3dc0d30e9208d234d28da`,
passes twice on2/4CPU128MiB with exact reclaim27861/27829 and HALT.
It also covers actual private512 versus legacy384,508-to512 tail growth,
exhaustion, failed1,280,000-byte growth preserving old contents and mappings,
320,000-byte reuse/coalescing, lowered-quota stability, alignment, alive/exit7/
KILL/cached child status, explicit context and non-inheritance. All CPU dispatch
stacks retain65536-byte budgets and at least29184-byte margins.

Final original TUI v30 is9,305,688 bytes:
`build/herdr-tui-private-native-v30.elf`, SHA
`b61f49ac0388f17e1e34b093c02ba12c2a4ab1bca86f473e709ddd2a7827cc83`.
Its74,568-byte native terminal launcher is
`build/herdr-tui-private-native-v30-launcher-stripped.elf`, SHA
`33bf6e82918eb3fc20c26e6f396fc2e27f920b34d0c6f6b7a63bc85648ffd67d`.
PAL is `build/herdr-tui-private-native-v30/sysroot`; actual linked C archive is
`build/herdr-self-native-v24/libminikalloc.a`, SHA
`24703adc09330c5df4df4c53c196cf13c29f21ba0904bfa0ccc60495cf686c61`.
The original source producer
`build/herdr-tui-private-native-v30-stage/.minik-tui-stage.json`, SHA
`adcccc98edb5ca94ae697394b42a3c1590b2dc0edb0c333b2831e9fa7030129a`,
matches the current source and linker inputs.

Actual original CLI0.9.5 passes twice on2/4CPU128MiB through real PTYs, normal0,
exact reclaim and HALT:
`build/herdr-private-db8167-cli-v30-proof/manifest.json`, SHA
`69cc6d3fb8e27cb4001560457c554af96effdbb6f1be6838741cf638541c1d12`.
This is not full UI acceptance. The full proof still fails before alternate
screen, with no surviving original daemon:
`build/herdr-private-db8167-ui-v30-proof/failure.json`, SHA
`df1abfee18bdf0f6cc0282a66df6395a4301e23df54598dafacc703a5516454e`.
It is host-stopped, not a HALT proof.

The original foreground `server` now exposes the failure without recursive OOM
reporting:32768B aligned8 cannot be allocated at506/512 assigned C pages,
live1800272..1800560B and peak1814592..1814912B. The separate negative matrix
`build/herdr-private-db8167-v30-server-negative-matrix/manifest.json`, SHA
`413d2a000cdfdf7c51fcc12abe87a8fcc6abe78969e5e5d32f2cc22630d9c5b8`,
reproduces it twice on2/4CPU128MiB. Each attempt exits normal127, leaves no
original daemon and reclaims exactly to baseline27861/27829. Both final guests
reach HALT with every CPU budget65536 and minimum margin26928. This identifies
C-heap pressure/fragmentation during original initialization, not the exact
allocating regex call site or a kernel/FD_POLL defect.

Current native TUI and all seven fixtures pass Clippy:
`build/herdr-tui-private-native-v30-clippy.log` and
`build/herdr-tui-private-native-v31-probes-clippy.log`.
The current pinned original manifest/manifest-update selector passes39 tests,
including the native-memory dependency tests:
`build/herdr-tui-private-native-v30-manifest-tests.log`.
Original config, Unicode, manifests and interface were not removed.

The usable original TUI, live input, persistent daemon reconnect and session
stop remain blocked. GPUI/graphical integration remains unported here. No
further budget increase is assumed. No UTM/shared checkout/deployment/push/PR
changes were made; original core artifacts and all earlier controls remain
distinct and preserved.

### Original TUI v38: live native interface

The original TUI0.9.5 (`fc0f99a5c54e40e60270c4f91c20ebaef03bb924`),
its original server, real local sockets and PTY shell now execute inside Minik.
The host only builds/emulates Minik and displays its serial terminal; it does
not run the Herdr server or shell. The frozen db8167 ISO, actual4096-page total
quota, authorized C512-page heap,10MiB ELF cap and64KiB stacks are unchanged.

The remaining startup pressure was addressed without removing manifests,
Unicode, configuration or interface:

- Native regex defaults omit optional reverse-DFA/hybrid acceleration, while
  explicit engine overrides and host production defaults remain available.
  Measurement of all127 actual bundled patterns retained2,203,864 requested
  bytes before this change versus1,363,698 afterward on the host diagnostic
  allocator. These are not guest physical-page measurements.
- Every manifest is still compiled and validated at load. Compiled automata
  are subsequently retained only when an agent's rules are inspected;
  immutable manifest identities and compiled-rule caches remain shared.
  Manifest reload still creates new identities. Loading every agent
  simultaneously is not a certified workload within the fixed budget.
- Original App construction returns before startup creates the Ghostty
  terminal. Client preparation and future construction likewise return before
  the original event loop is polled. This removes overlapping constructor/
  terminal/configuration frames rather than enlarging the stack or merely
  boxing a future inside the same large caller. Native cold-start readiness
  allows120 seconds; the host retains its original15-second timeout.
- Parent-directory persistence opens a real `OPEN_DIRECTORY` descriptor and
  uses genuine, permission-checked `STORAGE_FLUSH81`. Frozen `FD_SYNC233`
  rejects directories even after a correct directory open. The stronger
  device flush is not a no-op; its admin/availability errors propagate.
  No privilege or kernel ABI was changed. The bridge fixture checks actual
  RAM/persistent directories, missing paths, regular-file rejection and exact
  descriptor recovery.

Full original acceptance passes twice on each of2/4CPU128MiB:
original CLI, visible frame, typed command executing a native shell script,
variable-expanded output absent from the typed input, Ctrl+B then q detach,
reconnect to the same adopted parent1 daemon with previous output retained,
new live output, original session stop, eventual daemon exit, exact free-page
recovery27861/27829 and HALT. Stop acknowledges socket closure before final
process cleanup, so the proof waits for actual daemon disappearance rather
than treating that acknowledgment as resource reclamation. Every CPU retains
budget65536 with minimum dispatch-stack margin26928 bytes.

The full proof is
`build/herdr-private-db8167-ui-v38-final-proof/manifest.json`, SHA256
`42834bc5e557f9f7209b94eb4b289957dcba3257da3899c47148f994733c4c80`.
Its source/ELF/ISO identities, all-CPU guards and stopped-disk/serial hashes
are recorded in that manifest. The seed and both stopped64MiB disks have SHA256
`8d834fc252e2e40c8d9c47c125b1fe8c46ba35759805799200995f2fd5f074f3`.
The2CPU serial SHA256 is
`af50e0258352175e1819dd84cf1fe0a85d8481e4ebe02ebd5fe2530199c8beb1`;
the4CPU serial SHA256 is
`2c29ac903ec8cbf7c8bca5d24b2e9b2e507ef628fa5267bdbf2208895c52a480`.
After correcting only seed-hash placement in the proof writer, the final
runner's CLI/guard/identity matrix passes separately in
`build/herdr-private-db8167-cli-v38-proof/manifest.json`, SHA256
`d9944fa2b4a8b0cf3873b493b2536695b67bf0d28aca96e14cf09190811ed333`.
The full-runtime proof retains its actual earlier runner digest; it was not
relabeled as execution of the metadata-only correction.

The original9,309,784-byte ELF is
`build/herdr-tui-private-native-v38.elf`, SHA256
`a713a3cf06a0b292ab96631c8274af03da3de97809153d67786a28c25a776643`.
Its actual source producer is
`build/herdr-tui-private-native-v38-stage/.minik-tui-stage.json`, SHA256
`617fbbfdd8c287c9a84188a2198e194e54710fb70428e7b7b98bea6f55aa6717`.
PAL30, launcher30 and the actual linked C archive24 retain the identities
listed in the historical section. Directory-sync/bridge execution passes
twice on2/4CPU with exact reclaim and HALT:
`build/herdr-private-db8167-bridge-v38-proof/manifest.json`, SHA256
`ac0f8d00fa0d3e3289e7f6c0c63a7f20ffe182c30ec9105d6a058ecf9a23ea66`.
Native TUI/all-seven-fixture Clippy and host production checking pass. Original
manifest/Unicode/capture/update41, autodetect12, keybinding-settings19 and
session31 tests pass. Logs are the corresponding
`build/herdr-tui-private-native-v{37,38}-*.log` files.

#### Using the private serial TUI

The live app terminal panel uses a separate writable copy,
`build/herdr-tui-v38-interactive.img`; it does not mount a proof disk or touch
UTM. To start another private copy, run from this worktree:

```sh
cp -n build/herdr-private-db8167-ui-v38-final-proof/seed.img build/herdr-tui-v38-user.img
docker run --rm --pull=never --network none -it -v "$PWD:/work" -w /work \
  minik-storage-dev qemu-system-x86_64 -machine pc -cpu qemu64,+nx,+rdrand \
  -m 128M -smp 2 -display none \
  -chardev stdio,id=console,signal=off,mux=on -serial chardev:console \
  -monitor none -no-reboot -nic none \
  -drive if=none,id=data,format=raw,file=build/herdr-tui-v38-user.img,cache=writeback \
  -device virtio-blk-pci,drive=data,disable-modern=on \
  -device isa-debug-exit,iobase=0xf4,iosize=0x04 -cdrom build/herdr-private-db8167.iso
```

At Minik's prompt:

```text
write /tmp/herdr-config onboarding=false
export HERDR_CONFIG_PATH=/tmp/herdr-config
export SHELL=/bin/sh
export XDG_CONFIG_HOME=/tmp/tui-private
control profile light /data/tui-terminal /data/herdr-tui --session minik-live
```

Cold startup takes time. Type shell commands directly in the original TUI.
Ctrl+B then q detaches without stopping the server; repeat the last command
to reconnect. After detaching, stop with:

```text
control profile light /data/tui-terminal /data/herdr-tui session stop minik-live
```

Run `halt` after shutdown to stop the private VM. The example uses RAM-backed
configuration/session files, so they do not survive a reboot. The separate
persistent-directory bridge case is not a full session-restart certification.
GPUI, graphical-window integration, external coding-agent execution and
network/plugin-installation capabilities are not established by this TUI
result. The preserved v22/v30 OOM, v33 server stack, v34/v35 client stack and
v36 invalid-shell-expectation negatives remain distinct. No shared checkout,
UTM, main kernel, deployment, push or PR was changed.

## Modern native integration

The original TUI and its daemon were rebuilt against the corrected PAL:
FD_NULL307 and FD_CHMOD308. USB304/305 and Linux306 remain distinct. The build
records every ABI/PAL source, C header, allocator, target and linker input; the
native acceptance driver checks that closure before and after execution.
Changed inputs require a new producer/build, not replacement provenance.

On the modern Console composition through `a811f6e402af266f2f348ca4de7d27d622be4625`,
the original interface passed two complete cycles on each of 2 and 4 CPUs,
with 128MiB RAM: real shell input/output through a PTY, detachment, reconnection
to the same live daemon, stop, exact reclamation and clean halt.
The rebuilt TUI is 9,305,688 bytes; it is not the historical v38 binary.
Evidence in `minik-herdr-main-integration`:

```text
build/herdr-main-proxy-a811-tui/manifest.json
SHA256 aade9a73f11d5520d0c9b20e2db48aa792041d5ce715a37d46e2dd6e7c5a9362
build/herdr-main-proxy-v4.iso
SHA256 2ec29dce94b2ce34a7280619470252db4d165ef2b0d09fc6d8d171d785d90a81
```

Final runtime `a08be9a7fd8a156c150ac5aface8c7dbbfb5abb9` also restores nonzero
child-status diagnostics and preserves unread typeahead across foreground-job
exit, including a byte already read by the proxy. The shell retains its own
Console/outer PTY, each foreground job receives a real private PTY/session
through299, and Ctrl-C terminates that job rather than its parent shell.
No309 syscall or physical-Console ancestry bypass is used.
`tools/physical-shell-pty.py` exercises ten batched commands, nonzero status,
UID1000 nesting, jail, cooked I/O, EOF/Ctrl-C, root restoration, exact frames
and unchanged64KiB dispatch-stack guards on2/4CPU.
Independent unchanged C-compatibility, native tools, FPU, tmux attach/detach
and graphical terminal oracles also passed2/4CPU on this runtime.

The separate Linux306 reconciliation is
`f24eeefab165386c9228dd6a335f22d6a4cab059`. It keeps the pure ELF planner,
native profile accounting, extended environments and typed waits. The original
`tools/linux.py` passed unchanged2/4CPU, including real I/O,21 malformed files,
auxv, identity, jail, ABI isolation, cleanup and reboot. These are isolated
compositions, not certification of an unrelated main image or storage update.

GPUI is still unported. The actual original native build reaches47 missing
`mio` OS-backend definitions; native networking/selector interoperability and
the original GPUI window/render backends remain required. Disabling QuickJS,
substituting a browser client or delegating execution to macOS would not
complete that port. No external coding agent, model, plugin installation or
UTM deployment is established by these results.
