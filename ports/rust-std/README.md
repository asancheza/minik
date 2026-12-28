# Experimental Minik Rust std prerequisite

This is the native Rust standard-library PAL used by the original Herdr TUI.
It is not the still-unported GPUI backend. The CPU target is `target_os = "minik"`, without Unix or
Linux cfgs, libc startup, an interpreter, or a host-backed service. The kernel
consumes the shared PTY/process foundation without adding kernel or linker-script
changes of its own.

Implemented against the existing Minik ABI: shared-address-space threads and
join and asynchronous detach, task-keyed software TLS with destructors, futex-based std synchronization,
monotonic/wall clocks, hardware randomness, descriptor stdio, UTF-8 argv and
extended environment, and process exit. Environment uses the committed
versioned297/298 ABI (16 entries,32-byte keys,128-byte UTF-8 values), without
changing or silently truncating the legacy149 wire record. The existing checked C allocator is compiled
with private symbols and serialized with native futexes. It reuses freed blocks
and retains its reserved pages until process exit, as it does for C programs.
Blocks larger than `ALLOC_PAGES`' 64-page per-call limit use Minik's real VM
reservation syscall; a 300 KiB contiguous allocation is exercised.
The default allocator cap remains 384 pages and LIGHT retains its 512-owned-page
process budget. Only the explicitly authorized PRIVATE profile, confirmed by
quota syscall239 returning4096, permits512 allocator pages. Thread stacks remain
64 KiB and guests retain128 MiB. Larger requested stacks fail explicitly;
they are not truncated.

`prepare.py` copies rust-src into a private sysroot and adds Minik-specific
selection branches and implementations. It verifies Rust commit
`9431e4e320dee2ca9b1ddc393113a8d41d673ad5` (nightly 1.103.0, 2026-12-23);
it never edits the installed toolchain. The existing std algorithms are retained.
The build-std custom-target stability gate recognizes this added PAL; this does
not imply official Rust target support or complete std API coverage.

## Build and verify

Requires the matching installed nightly with rust-src and the existing local
`minik-storage-dev` image; the script never pulls an image or installs tools.
The builder vendors the kernel's locked dependencies from the host Cargo cache
into a private directory and selects them through a separate container Cargo
home. Missing cached dependencies fail explicitly; the guest build stays offline
without changing the shared image or exposing the host Cargo home.

```sh
python3 tools/build-rust-std-image.py
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/rust-std-native.py --cpus 2
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/rust-std-native.py --cpus 4
```

Only the private image's embedded `probe` is replaced by the test ELF.
Other embedded resources and original debug ELFs are preserved. The builder
checks the ELF load segments and records source/compiler, ELF, kernel and ISO
identities in `build/rust-std-native/identity.json`.

The guest exercises simultaneous TLS isolation, more than 32 joined and detached
thread lifetimes, destructors, Condvar/Once, timeout and sleep, aligned/zeroed
allocation, allocation failure and reuse, argv/environment, explicit rejection
of a 2 MiB stack, and the original locked Tokio 1.54.1 multi-worker runtime,
timer and mpsc implementations across 20 runtime shutdowns. Repeated success and panic-abort processes
must return to the same free-page baseline on both CPU configurations.

Strict Clippy needs the private std source, not Cargo Clippy's default
installed sysroot or a wrapper name passed as an input file:

```sh
python3 ports/rust-std/prepare.py --driver clippy \
  --sysroot "$PWD/build/rust-std-native/sysroot"
RUSTC="$PWD/build/rust-std-native/clippy-minik" CLIPPY_ARGS=-Dwarnings \
  cargo +nightly check --locked -Z json-target-spec \
  -Z build-std=std,panic_abort -Z build-std-features=compiler-builtins-mem \
  --manifest-path ports/rust-std/probe/Cargo.toml --release \
  --target "$PWD/ports/rust-std/x86_64-minik.json"
```

The generated driver preserves rustc version queries for dependency build
scripts and never changes the installed rustup toolchain.

## Opt-in local filesystem and processes

`prepare.py --local-io` adds owned native descriptors, anonymous pipes, file
I/O/metadata/directory operations, exclusive nonblocking OFD locks, current
directory/PATH, terminal detection and `std::process::Command`. Descriptor
ownership uses real close/dup operations; no libc, Unix cfg or host filesystem
is substituted. Recursive removal snapshots live directory entries before
deletion, so ordinal shifts cannot skip children.

Command uses atomic SPAWN_GENERIC302 for typed argv, per-child environment,
cwd and stdio. Its argument record
is 528 bytes (128 arguments including the program, 512 packed bytes); the
independent legacy command presentation must fit 256 bytes. Ordinary tokens
remain unquoted for original Minik utilities; other tokens retain exact typed
arguments and a quoted presentation. Dual stdout/stderr capture uses genuine
multi-FD poll, drains beyond pipe capacity and reaps on capture failure.
WAIT_EXT300 distinguishes normal exit255, a terminating native signal and a
real x86 fault; it never invents a POSIX fault signal.
`env`, `env_clear` and `env_remove` build a complete bounded child environment
without mutating the parent. Explicit cwd also governs relative executable
resolution. Minik-only unstable `Command::new_session(bool)` selects genuine
session/group creation and clears the controlling terminal; `ExitStatus::native_signal`
reports only actual terminating native signals. Both require `minik_process`.
`current_exe` consumes EXECUTABLE_INFO303's exact retained executable path,
not argv0 or a truncated process label; rename/unlink errors remain observable.
Minik-only `minik_process` conversions transfer owned child stdio into `OwnedFd`
without dup entries, allowing genuine native async pipe registration.

Null stdin/stdout/stderr use real FD_NULL307: EOF/discard without a parent-side
drain or pipe. Atomic `create_new` uses OPEN26's EXCLUSIVE bit and ignores
truncate as required by std. `File::set_permissions` uses FD_CHMOD308 on the
retained node, including after rename/unlink, without rebuilding a pathname.
USB retains304/305 and Linux spawn retains306; those numbers must not be reused.
Timestamps, shared/blocking locks and uncached nonblocking wait remain
explicitly Unsupported. File capacity and descriptor limits remain unchanged.
These primitives support the original-shaped native detached-service helper,
not an executing original core autostart.

Build and exercise this unit independently, preserving earlier ISO evidence:

```sh
python3 tools/build-rust-std-image.py --local
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/herdr-local-native.py --cpus 2
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/herdr-local-native.py --cpus 4

python3 tools/build-rust-std-image.py --std-regression
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/rust-std-native.py \
  --iso build/herdr-std-regression.iso --cpus 2
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev python3 tools/rust-std-native.py \
  --iso build/herdr-std-regression.iso --cpus 4
```

The separate `herdr-local`/`herdr-std-regression` sysroots, images, source
identities and logs do not relabel the frozen std/Ghostty artifacts. Local
checks cover filesystem/locks/cwd, native pipe/TTY operations, more than16
typed arguments, the exact256-byte presentation boundary, original `cat`,
dual-stream output, exit/signal/fault status, failed spawn cleanup and genuine
local-stream write half-close. They also cover inherited/cleared/removed/empty
environment entries, relative executable resolution against child cwd, exact
executable path, new-session toggling, invalid environment/cwd rejection and
unchanged parent env/cwd. Three success/panic cycles must reclaim the
same free-page baseline on both CPU configurations, with unchanged budgets.
Private-file tests check atomic0600/recursive0700 creation, existing-mode
preservation, retained-directory tightening, no-overwrite publication, foreign
owner rejection without changing bytes, and retained-file chmod after unlink.
Detached service tests check actual survival after parent exit, clean environment,
new session without controlling tty, EOF stdin,32KiB discarded output, real
log output, live-parent reaping and failed-spawn cleanup.
Use the Clippy command above with `--local-io`, the `herdr-local-native`
sysroot/driver and `ports/herdr-native/local-probe/Cargo.toml`.

## Still blocking original Herdr

The default runtime PAL does not select the opt-in filesystem/process unit.
Neither mode implements general std sockets, signal handlers or Mio. Unsupported std surfaces
remain unsupported. Implicit `last_os_error` aborts explicitly instead of
inventing a last error; implemented syscalls preserve their actual errors.
Dropping an unjoined Rust thread handle uses the shared foundation's genuine
THREAD_DETACH296: no synchronous join or simulated cleanup. A successful join
consumes ownership and cannot detach an already-reaped worker.

Inspected official source revisions:

| Source | Revision |
|---|---|
| herdr-core 0.1.23 | `b7a5ad18f4c96ed49d1242d7aa43dc07abfde70e` |
| herdr TUI 0.9.5 | `fc0f99a5c54e40e60270c4f91c20ebaef03bb924` |
| herdr-app 0.1.21 | `3178841720b12451d9a09e21ec2a09a6b5279776` |
| core's Ghostty submodule | `1e5cdb865807abc990181efb8ebfa9122955cce2` |

`../herdr-native/pty.rs` now implements and directly exercises the terminal
slice against the shared foundation. It is not yet connected to the original
holder/core; see its README for bounded environment and remaining integration gaps.
Its separate native reactor now implements actual local readiness with
original Tokio I/O traits. This does not add general std socket/process
surfaces or claim upstream Mio compatibility.
The next integration must complete core's real platform interface against the shared
PTY foundation: atomic explicit argv/env/cwd spawn with a new session and
controlling tty; cloned nonblocking master reads/writes; two-fd cancellable
poll; foreground group signals; resize notifications and observed wait status.
Do not emulate fork, claim SIGCONT support when unavailable, or turn failed
operations into success.

`iroh`, `noq` and AWS-LC are currently unconditional core dependencies. A
local-only feature is not just a manifest change: runtime state contains
network types and the shared API re-exports network/remote types and actions.
It requires explicit feature gating across those seams while retaining the
original terminal/core protocol and explicit unsupported remote-method errors.
No remote functionality has been silently removed here.

The original TUI additionally needs libc/portable-pty, crossterm and terminal
parsing compatibility. Ghostty's current build script maps an unrecognized
target to Linux; that mapping is not a Minik backend. The GPUI desktop app
needs a genuine Minik window/render/input backend and QuickJS/Ghostty native
dependencies; it is not a browser app. Neither UI nor the core daemon has
executed in the guest in this unit.

The separate original Ghostty binding now has explicit freestanding target
selection and a native allocator/VM backend; see `../herdr-native/README.md`.
Its private probe/image does not replace the std/Tokio probe or imply original
core, TUI, or GPUI execution. The std heap cap and native512-page budget remain
unchanged; large Ghostty-owned mappings are genuinely released on free.

Rust std sources retain their upstream MIT/Apache-2.0 licensing in the installed
rust-src distribution; Tokio is MIT-licensed and fetched at the checked Cargo
lockfile revision. The reused C allocator remains in `user/c/memory.c` under
its original MIT license. No upstream source or license is replaced or renamed.
