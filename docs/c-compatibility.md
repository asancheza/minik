# Static C compatibility foundation

`user/c` is an original MIT-licensed, freestanding **single-threaded** C
library for Minik x86_64 LP64, with selected pinned MIT-licensed math code,
not Linux libc, a full POSIX implementation or a replacement kernel ABI.
It uses the existing `int 0x80` mechanism and layouts, with additive native
descriptor resize/sync and self-PID operations (232–234).
The compiler is hosted on the development machine; the resulting executable
runs in Minik. Selected genuine sbase tools are included; no nano, jq,
rustc or Go port is claimed by this foundation.

## Build and run

Inside an existing ARM-native toolchain image (do not force amd64 or use a
login shell which resets the Cargo PATH):

```sh
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev bash -c \
  'make -j2 c-examples c-tools && python3 tools/test-c-runtime.py'
```

This builds `build/c/crt0.o`, `build/c/libminikc.a`,
`build/c/libminikc-legacy.a`, `build/c/check` and
`build/c/copy`. To compile your own source inside the same toolchain:

```sh
make c-program C_SOURCE=user/c/examples/copy.c C_OUTPUT=build/c/my-copy
```

The output directory must already exist. `MINIK_CC`/`MINIK_AR` select the
x86_64 cross-toolchain; `CFLAGS` can add application-specific flags. Keep
the prescribed freestanding/static/no-red-zone/x86-64 SSE2 flags (no AVX).
No host headers, host libc, libgcc, dynamic interpreter or runtime libraries
are linked. Compiler-provided `stddef.h`, `stdarg.h` and `stdint.h` are used;
the rest of the header surface is provided here. The archive also supplies
compiler-required `memcpy`, `memmove`, `memset` and `memcmp`.

`crt0` aligns the stack and clears the direction flag before calling C.
It first fetches the native packed argv vector (148), preserving empty arguments,
spaces and literal bytes, and initializes the native environment snapshot (149).
Malformed successful records fail explicitly. On immutable older kernels where
148 returns unknown-syscall `INVALID` or `UNAVAILABLE`, it falls back to the
complete native raw command string (at most 256 bytes), and
splits **ASCII whitespace** into at most 128 pointers, appends `argv[argc] =
NULL`, and calls `main(argc, argv)`. `argv[0]` is the command's first token,
not a synthesized basename. Quotes and backslashes are literal bytes:
`/data/c-check args 'a b'` passes four tokens, including `'a` and `b'`.
The legacy fallback has no environment vector, POSIX initial stack, Unicode
whitespace tokenization, shell quoting, argument escaping or constructor run.
Startup failure reports an error and exits 126; returning from main exits
with the low eight bits of its result.

The original `check`/`copy` examples deliberately use `crt0-legacy.o`, compiled
from the same unchanged assembly with the raw-startup symbol selected, and
`libminikc-legacy.a`, which retains the original rejection of `O_EXCL`.
This preserves the original exact C compatibility tests without editing them.
New `c-program` and selected upstream tools use structured startup and the
extended library. `C_STARTUP=build/c/crt0-legacy.o` automatically selects the
matching legacy library; `C_LIBRARY` can select an explicit archive.

The additive argv/environment API preserves the explicit legacy C startup
contract. C native spawns inherit the kernel's bounded environment snapshot;
`environ`/`getenv` expose that snapshot without a POSIX initial-stack contract.
Raw-command spawn wrappers remain available; no fork/exec semantics are implied.
Console FD reads remain raw by default; explicitly selecting `terminal cooked`
in the launching shell adds bounded line input/EOF and native foreground
cancellation without inventing POSIX termios, PTYs or signal delivery.

The existing static ELF loader's three page-separated RX/R/RW load segments,
entry/address bounds, NX/W^X checks and file-size limits apply unchanged.
C binaries are **not embedded** or added to the RAMFS manifest: the baseline
64-node RAMFS limit and explorer/pagination are unchanged. Provision them
through the existing separate-output disk installer, e.g.:

```sh
python3 tools/upgrade-image.py clean-source.img private-c.img --format 4 \
  --add /data/c-copy=build/c/copy
```

`clean-source.img` must already be a clean initialized filesystem, not a
`MINIKNEW` marker; retain it unchanged. Only boot a private disposable image.
The test driver creates, initializes and copies its own named temporary
v4 disks; it never reads or attaches `build/minik-data.img`, another worktree's
disk or an existing VM. `make check-c` runs the selected `CPUS` value and is
also included in `make check`.

## Supported surface and native differences

| Surface | Contract |
| --- | --- |
| `open`, `read`, `write`, `close`, `dup2`, `pipe`, `lseek` | Native descriptors (16/process), inherited offsets and blocking I/O; short reads/writes require caller loops |
| Open flags | `O_RDONLY`, `O_WRONLY`, `O_RDWR`, `O_CREAT`, `O_EXCL`, `O_TRUNC`, `O_APPEND`; create requires write access and exactly mode `0644`; `O_EXCL` requires `O_CREAT` and uses native atomic exclusive creation; other flag bits return `ENOTSUP` before any syscall |
| `stat`, `fstat`, `chmod` | Only real node ID, size, type, UID/GID, permission bits; custom struct, not POSIX/Linux layout; `chmod` accepts only `0777` bits |
| `mkdir` | Exactly mode `0755`, the native creation mode; other modes return `ENOTSUP`, never create-then-chmod |
| `chdir`, `getcwd`, `rename`, `unlink`, `rmdir` | Inherited native cwd and relative paths, native namespace/DAC/open-description rules; 128-byte absolute paths and 47-byte components |
| `isatty` | Reports native console descriptors, not a POSIX terminal/session; nonconsole sets `ENOTTY`, invalid descriptor sets `EBADF` |
| `minik_spawn`, `minik_spawn_io` | Native raw command string, inherited cwd/identity, optional three existing stdio descriptors; not fork/exec or a shell |
| `waitpid` | A positive direct-child PID only, options `0` or `WNOHANG`; null status allowed; uses 64-bit native `WAIT_POLL` storage and yields until reaped |
| `minik_cancel` | Native cancellation, no POSIX signal number; resulting exit code 137 |
| `minik_yield`, `exit`, `_exit`, `atexit` | Native yield/exit; 32 exit handlers in reverse registration order; `_exit` bypasses them |
| Allocation | 16-byte aligned split/coalesce allocator; retains up to 384 native pages (1536 KiB) until process exit, reuses freed blocks; native quota may fail earlier |
| `FILE`, stdio, `getline` | Unbuffered descriptor streams, independent EOF/error indicators, one-byte pushback, short I/O loops, checked seek and close |
| Formatting | Integer/string/pointer and binary64 `%e/%E/%f/%F/%g/%G` `printf` family, width/precision/star flags and LP64 integer lengths; floating `%L`, `%a/%A` and `%n` return `-1`/`ENOTSUP` |
| Strings, ctype, conversion | Byte strings, ASCII C-locale ctype, checked integer conversions, binary64 decimal/hex `strtod` (not correctly rounded), allocation-free heapsort and bsearch |
| Terminal wrappers | Native mode get/set and timed console reads (198/200/201), bounded sleep (48); requires merged shell checkpoint |
| Environment | Native 16-entry/32-byte-name/128-byte-value snapshot (297/298), with checked legacy eight-entry/16-byte-name fallback (149–151); updates affect native inheritance, no pretend TLS |
| Time and entropy | `time` uses native UTC CMOS seconds (64), `getentropy` uses checked hardware entropy (65), at most256 bytes; no fallback randomness |
| Paths and getopt | Checked native-stat canonical paths (no symlinks), basename/dirname, POSIX-order getopt/long options (no argv permutation) |
| `ftruncate`, `fsync` | Additive232/233: writable regular descriptor resize with unchanged shared offset and zero-filled growth, persistent resize v4-only with existing undo/flush; real descriptor/backend sync, synchronous-memory RAMFS has no backing persistence |

Successful wrappers leave `errno` unchanged, as ordinary C callers expect.
Failures return `-1` (or NULL/false for pointer/predicate APIs) and map native
negative results to the provided C error constants. Common mappings include
missing file `ENOENT`, invalid descriptor `EBADF`, no descriptors `EMFILE`,
broken pipe `EPIPE`, denied access `EACCES`, read-only `EROFS`, nonempty
directory `ENOTEMPTY`, cross-device rename `EXDEV`, quota `EDQUOT`, storage
failure `EIO`. Unknown native errors become an explicit `EIO`, never success.
Null buffer/path arguments are checked where applicable; arbitrary invalid
C pointers still obey the native checked-memory/fault behavior, not a promise
that every bad pointer becomes `EFAULT`. `getcwd` needs caller storage including
the terminator: an undersized buffer sets `ERANGE`; allocating `getcwd(NULL, 0)`
is not supported.

`waitpid` encodes a native exit byte in bits 8–15 for `WIFEXITED`/
`WEXITSTATUS`. Cancellation and native faults are **exits**, not invented
`WIFSIGNALED` states. Missing/reaped/nonchild PIDs return `ECHILD`.
`pid <= 0`, wait-any/group requests and other options return `ENOTSUP`.
No process IDs are narrowed to 32 bits.

This is intentionally not exact POSIX semantics. Native seeking cannot
exceed the file capacity; seeking a pipe/console returns native `EINVAL`,
not `ESPIPE`. Native errors do not distinguish every POSIX error cause.
Open-create-with-read-only is rejected with `EINVAL`. Native filesystem
rules, quotas, bounded tables and existing non-v4 limitations still apply.
Extended exclusive creation uses flag 32 of native open 26. Existing names
return `EEXIST` before truncation or replacement; there is no stat/open fallback.
The separate legacy archive retains the immutable old flag contract and its
original exact tests.
`unlink`/`rmdir` check the type with `stat` before the shared native removal
call, so callers must serialize competing type-changing namespace operations:
this is not a POSIX atomic type-check/removal guarantee. The underlying
native unlink/rename operation and v4 commit remain atomic.

**Thread scope:** `errno` is a process-local global, not thread-local storage.
The complete library is supported only in programs which do not create native
threads. The native kernel has no compiler FS/GS TLS ABI; neither `_Thread_local`
errno nor pthread safety is claimed.

## Explicitly unsupported

`fork` and `execve` are declared only to return `ENOSYS`; they never spawn
an unrelated process or report success. `O_NONBLOCK`, `O_CLOEXEC`,
unsupported modes and flag combinations are rejected before mutation.
There is no full `fcntl`, `select`/`poll`, signals, pthreads, TLS,
FILE/stdio buffering, non-C locale, local timezone conversion, microsecond wall
time, general strftime, sockets
compatibility layer, links, timestamps, mmap, dynamic linking or Linux ABI.
Unavailable functions are not declared/implemented and will not link.
The explicitly declared timezone/gettimeofday/strftime and mkstemp paths reject
unsupported operations with `ENOTSUP`; UTC `gmtime` is implemented.
Access mode checks other than existence reject `ENOTSUP`, rather than inventing
DAC results. Math uses binary64 and genuine x87/SSE2, not AVX; it is not a full
libm or a correctly-rounded transcendental implementation.
`pow` uses the pinned musl 1.2.5 portable binary64 implementation and tables,
not an intermediate `exp2(y * log2(x))` approximation. Positive square roots
use native SSE2's correctly-rounded operation. Provenance and exact adaptations
are recorded in `user/c/upstream/musl-math/MINIK.md`. The same pin supplies
`sin`, `cos`, `atan` and `atan2` with full large-argument reduction.
Floating formatting narrowly extracts musl's decimal digit/rounding algorithm
through the original Minik FILE/count/truncation writer, not musl's FILE ABI;
see `user/c/upstream/musl-stdio/MINIK.md` for limits and the explicit glibc
alternate-general-format carry difference.
Twelve fixed exact-result cases cover adjacent inputs around sqrt(9),
near-one large powers, large and subnormal inputs/results in both the host-x86
suite and the native foundation guest. They are not a universal rounding claim.
Do not assume programs written for a general POSIX libc can be recompiled
unchanged against this surface.

Native x87/SSE2 arithmetic has eager per-task context isolation.
`make c-numeric` builds the original disk-only `user/c/examples/numeric.c`
using SSE2/f64, plus real formatting/trig checks across yield/sleep and printf
and fprintf output. The C library uses x86-64 SSE2; kernel floating-point computation
remains disabled. `make check-fpu` runs the numeric example on
private disposable disks with 1/2/4 CPUs. See [the exact state contract](fpu.md).

## Actual validation

`make c-tools` builds pinned sbase `c-wc`/`c-sort` as disk-only static ELFs.
Source provenance and exact adaptations are in
`user/c/upstream/sbase/MINIK.md`. `tools/test-c-runtime.py` runs focused
native-host tests with renamed runtime symbols and an explicit page/I/O shim:
allocation alignment, splitting/coalescing/reuse, realloc preservation on OOM,
overflow, short I/O, EOF/error/pushback, formatting/truncation and conversions.
It also executes the real selected upstream code for UTF-8 wc, numeric/reverse/
key/unique/check/output-file sort and missing-file failures.
These host tests alone are not native-kernel or guest evidence.
The optional host-only x86-64 execution mode also tests the actual x87/SSE2 math
implementation under qemu-user (included in the toolchain manifest):

```sh
HOST_CC=x86_64-linux-gnu-gcc HOST_OBJCOPY=x86_64-linux-gnu-objcopy \
  C_RUNTIME_RUNNER='qemu-x86_64 -L /usr/x86_64-linux-gnu' \
  python3 tools/test-c-runtime.py
```

Append `--numerical-only` to run just the new binary64 differential and native
FILE-format/error probes, independently of environment/setup shim coverage.
It checks 2,144 floating fixtures at six capacities, mixed variadic types,
explicit unsupported/overflow errors, and trig edges/large arguments within
two ULP of host libm. It does not boot Minik or validate kernel scheduling.

This mode links the explicitly renamed **test-only shim** against host Linux
libc; guest `c-library`/`c-tools` builds never do so.

`tools/c-foundation.py --cpus 1` passed on source revision
`85e00d4eff8424b4e4e8f561b37b2e5603b76d21` with the merged argv/environment and
per-task FPU foundations, using only serialized private 128 MiB v4 disks.
It checked native allocation/stdio/environment, twelve exact pow cases,
resize/sync, actual PID/entropy, reverse exit handlers, packed argv, original C
checks/legacy quotes/copy, genuine wc/sort UTF/options/pipes/files/OOM and frame
recovery. A read-only reboot checked rejection and byte-identical disk contents.
The initializer/writable/readonly first prompts took 3.03/1.29/1.46 seconds;
writable checks took 27.76 seconds. Only first-prompt host waits allowed
120 seconds; all were below the ordinary 30 seconds, and action/device/
retirement deadlines were unchanged.
This is not CPU2/4 or full DAC/jail/quota/failed-or-late-DMA certification;
additional dup/shared-offset resize cases and broader regression drivers remain
unperformed on this combined revision.

`tools/c-compat.py` checks linked ELFs for unresolved symbols, absence of
dynamic/interpreter segments and the three non-WX LOAD segments. It executes
the compiled C checks three times per guest at **128 MiB, 1/2/4 CPUs**, compares
exact free-frame baselines, and exercises cwd inheritance, open flags/modes,
seek/EOF/append, shared dup offsets, stat types/permissions, rename/unlink with
live descriptors, pipe widths/EOF/broken-pipe, descriptor exhaustion,
spawn/stdio inheritance, nonblocking wait, reaping, cancellation and error cases.
The streaming C copy example copies 6000 exact bytes across several I/O calls;
a read-only reboot verifies persisted bytes and explicit write rejection.
Native `probe fs-disk` and `probe io` regressions run in the same private guests.
Separately, the existing runtime and filesystem drivers validate the unchanged
native cancellation/diagnostics and RAMFS/v4 namespace contracts.
