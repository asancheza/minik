# Genuine Minik editor ports

The separate [native Vim port](VIM-README.md) builds genuine upstream Vim
9.1.0000 with its own minimal non-Unix platform and disposable-disk proof.

These are the real upstream kilo and GNU nano editing implementations, not
aliases for Minik's native `edit`. Both are disk-only static x86_64 executables.
The embedded RAMFS, original eleven package assets and catalog are untouched.

`manifest.json` pins kilo commit
`323d93b29bd89a2cb446de90c4ed4fea1764176e` and the complete official GNU nano
9.4 tarball by SHA-256. `prepare.py` verifies the bytes and applies the included
zero-fuzz platform patches. The full nano archive is corresponding source,
including its license and build-system sources; `patches/`, `nano-config.h`,
the backend and the Make recipe complete the modified corresponding source.
Distribute this directory and the required `user/c` runtime sources and Minik
build/linker recipe alongside binaries, or provide a GPL-compliant source offer.
Kilo's BSD-2-Clause notice is in `upstream/KILO-LICENSE`; nano's GPLv3 text is in
`upstream/NANO-COPYING`. Preserve these notices in binary distributions.

## Build

From this private checkout, using the existing ARM image:

```sh
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-storage-dev bash -c 'make -j2 c-editors'
```

Debug executables are `target/x86_64-unknown-none/release/{kilo,nano}`.
Separate stripped distribution files are `build/editors/dist/{kilo,nano}`.
The verified GCC 12 build in the existing ARM image measures:

| Editor | Stripped ELF bytes | PT_LOAD bytes | Loaded pages |
| --- | ---: | ---: | ---: |
| kilo | 54,712 | 51,613 | 14 |
| nano | 95,016 | 89,217 | 24 |

Both remain below 256 KiB without transport changes.
The build checks ELF machine/type, absence of dynamic loading, writable-executable
segments, and the 512-owned-frame budget. The shared allocator caps retained
heap pages at 384 (1.5 MiB). This is a cap, not a measured editing working set.
The window backend dynamically allocates its staged grid and at most four
windows within the unchanged heap and process budgets. A 256-byte rendering
buffer splits arbitrarily wide attribute runs without a variable-size stack
allocation. Real DSR dimensions require at least 20 columns and 5 rows; the
former 120-column/48-row maximum is removed. Oversized grids fail explicitly
when memory cannot be allocated, rather than inventing or clipping dimensions.

The build requires the common C runtime, native terminal 198/200/201, and real
truncate/sync 232/233. No Linux libc, dynamic interpreter, guest compiler, POSIX
signals, invented terminal state or fabricated filesystem metadata is linked.

## Terminal and supported features

The editor backend saves the actual native mode with 200, switches to raw with
198, uses blocking reads or deadline reads with 201, and restores the saved mode.
It probes stdout with the existing read-only foreground-group operation
(279/1). Only an actual PTY implements it; any successful result, including
group zero, permits the existing size query (277) on the same descriptor.
The reported PTY dimensions are used directly without cursor movement or ANSI
queries. Probe errors other than unsupported, size-query errors and invalid
dimensions fail explicitly. This uses no new kernel ABI or terminal heuristic.

The UART passes ANSI to the external terminal. Its native size metadata can
describe Minik's framebuffer rather than the external peer, so an unsupported
PTY probe retains bounded genuine ANSI cursor-position replies without calling
277. Both paths require 20 columns and 5 rows and retain the four-digit DSR
dimension range. An external terminal without DSR support fails explicitly
instead of pretending to be 80x24. Automated guests need a real terminal emulator with a configured
grid and actual replies. Host PTY tests are not evidence for Minik syscalls.

Each cursor-position reply is bounded independently to 24 received bytes and
240 milliseconds on the existing native monotonic clock. Empty polling waits
do not consume the byte budget; byte reception does not extend the deadline.
`make check-editor-platform` tests the production C helper with deterministic
host-only adapters: PTY group zero, no ANSI I/O on PTYs, UART replies distinct
from framebuffer metadata, strict fallback/error propagation, dimensions,
delayed and fragmented replies, limits, and cursor/mode restoration.
The direct PTY path avoids the ANSI round trip; it does not establish or fix
the cause of graphical-terminal reply latency.

Nano uses a real small ASCII window backend rather than ncurses/terminfo:
window cells, attributes, cursor positioning, staging, redraw and scrolling
are implemented. Nano's upstream raw CSI/SS3 decoder handles keys. It supports
editing, open/save, movement, literal search/replace, cut/paste and prompts.
The upstream tiny configuration disables color syntax, multibuffer, nanorc,
spell/formatter tools, history, help texts, mouse, UTF-8 and suspension.
The Minik patch additionally removes regex and temporary-file integrations.
It does not advertise ncurses capabilities or implement fake signal handlers.
Permissions and jails are enforced by native open/save, not an unsupported
POSIX access preflight. Normal nano saves request Minik's actual fixed 0644
creation mode; arbitrary atomic creation modes are not supported.
Changed-file warnings use real inode and size; same-size
in-place changes cannot be detected without timestamps. Emergency `.save`
creation is unavailable until native atomic exclusive-create exists; failures
are reported, never replaced by unsafe check-then-create. Append streams are
unsupported by the shared runtime.
Tiny nano's omitted fsync is restored: neither editor clears its dirty state
or reports a successful save until native sync and close succeed.

Kilo uses Ctrl-S to save, Ctrl-Q to quit, Ctrl-F to search; repeated Ctrl-Q
discards unsaved changes. Nano uses Ctrl-O to save, Ctrl-X to quit, Ctrl-W to
search and Ctrl-C to cancel a prompt. Ctrl-D in native raw mode is a byte, not
EOF. No POSIX signal delivery is promised.

## Evidence

`make check-editors-host` compiles the genuine patched sources with test-only
real POSIX PTY adapters. The PTY-metadata variant uses actual `tcgetpgrp` and
`TIOCGWINSZ`, rejects ANSI queries and checks editing/saving plus mode restoration
at 80x24 and 172x62. The UART variant retains real DSR emulation. Both link the
actual shipped helper and use configured pyte grids to check actual screen
and saved file bytes. The UART cases also check unsaved quit and prove
missing DSR fails and restores actual terminal state.
The adapter is never part of a guest executable. Install the declared test-only
dependencies into the private build directory, not a shared Python environment:

```sh
python3 -m pip install --target build/editors/test-python \
  -r user/editors/test-requirements.txt
```

These are host checks, not a new native graphical-editor pass. Vim shares
`platform.c`, but an already linked Vim executable is unchanged; distributing
this update in Vim requires a separate reproducible Vim rebuild and qualification.

`tools/native-editors.py --inputs SEALED_DIRECTORY` only validates a separate
three-editor candidate; it does not boot. All three rebuilt executables,
including Vim, must be present and checked before its explicit `--run-native`
latch can be used with separate native-run authorization. The isolated runner
reuses the accepted WM/kernel/ISO, one private disk and one guest without a
formatter boot. It requires actual opened/edited/saved glyph captures, native
exact file readback, visible shell return, retained shell mode selection,
stopped V5 exact inventory and saved notes, whole-desktop page/process
reclamation and clean guest halt. Mode checks are functional shell/editor
round trips, not a direct termios snapshot before the shell restores its mode.
It does not inherit earlier core acceptance or relabel historical failed gates.
`tools/test-native-editors.py` preflights imports and oracles with process/socket
creation forbidden and retained real evidence; it is not native acceptance.
It checks Kilo's save acknowledgement against the actual prepared production C
source. Sealed inputs also pin the runner, its checkout helpers and glyph atlas.

`make check-editors-guest CPUS=1` uses the same real pyte grid and a private v4 disk
with `build/editors/minik.iso`. Build that isolated ISO without starting guests:

```sh
make -j2 image CPUS=1 ISO=build/editors/minik.iso ISO_ROOT=build/editors/iso
```

The guest target checks actual editor rendering, raw keys,
search, cancellation, saved bytes, frame recovery, reboot persistence and
readonly save failures. It must only run after the shared host is cleared
for heavy guests; this target does not build an ISO or access the user's disk.
One serialized native invocation passed on the private ISO at **128 MiB,
CPU=1**, in **16.4 seconds**: genuine screens, raw keys, calculated DSR replies,
actual search cursor, saves and cancellation, new-file bytes and native 0644
mode, exact frame recovery, v4 validation, reboot persistence and readonly
save failures. Captures are `build/editors-guest-1.log` (122,379 bytes) and
`build/editors-guest-readonly-1.log` (39,408 bytes), each below the 512 KiB cap.
No host timeout allowance or device/action bound was increased.

CPUs 2/4, native EOF/deadline edge cases, broader DAC/jail/quota tests, and
actual guest peak heap remain unperformed. The optional DAC helper is prepared
but deliberately not invoked by the default guest proof. Host checks alone
cannot establish native behavior.
