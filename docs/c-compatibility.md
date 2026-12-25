# Static C compatibility foundation

`user/c` is an original MIT-licensed, freestanding **single-threaded** C
library for Minik x86_64 LP64, not Linux libc, a full POSIX implementation or
a new kernel ABI. It uses the existing `int 0x80` native IDs and layouts.
The compiler is hosted on the development machine; the resulting executable
runs in Minik. No nano, jq, rustc or Go port is claimed.

## Build and run

Inside an existing ARM-native toolchain image (do not force amd64 or use a
login shell which resets the Cargo PATH):

```sh
docker run --rm --pull=never --network none -v "$PWD:/work" -w /work \
  minik-storage-dev bash -c \
  'make image c-examples && python3 tools/c-compat.py --cpus 1 2 4'
```

This builds `build/c/crt0.o`, `build/c/libminikc.a`, `build/c/check` and
`build/c/copy`. To compile your own source inside the same toolchain:

```sh
make c-program C_SOURCE=user/c/examples/copy.c C_OUTPUT=build/c/my-copy
```

The output directory must already exist. `MINIK_CC`/`MINIK_AR` select the
x86_64 cross-toolchain; `CFLAGS` can add application-specific flags. Keep
the prescribed freestanding/static/no-red-zone/general-register flags.
No host headers, host libc, libgcc, dynamic interpreter or runtime libraries
are linked. Only compiler-provided `stddef.h` and `stdarg.h` are used;
the rest of the header surface is provided here. The archive also supplies
compiler-required `memcpy`, `memmove`, `memset` and `memcmp`.

`crt0` aligns the stack and clears the direction flag before calling C.
It fetches the complete native raw command string (at most 256 bytes),
splits **ASCII whitespace** into at most 128 pointers, appends `argv[argc] =
NULL`, and calls `main(argc, argv)`. `argv[0]` is the command's first token,
not a synthesized basename. Quotes and backslashes are literal bytes:
`/data/c-check args 'a b'` passes four tokens, including `'a` and `b'`.
There is no environment vector, POSIX initial stack, Unicode whitespace
tokenization, shell quoting, argument escaping or constructor/destructor run.
Startup failure reports an error and exits 126; returning from main exits
with the low eight bits of its result.

The additive Rust argv/environment API does not change this original C startup
contract. C native spawns inherit the kernel's bounded environment snapshot, but
this C library still provides no `environ`/`getenv` or structured-spawn wrapper.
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
| Open flags | `O_RDONLY`, `O_WRONLY`, `O_RDWR`, `O_CREAT`, `O_TRUNC`, `O_APPEND`; create requires write access and exactly mode `0644`; other flag bits return `ENOTSUP` before any syscall |
| `stat`, `fstat`, `chmod` | Only real node ID, size, type, UID/GID, permission bits; custom struct, not POSIX/Linux layout; `chmod` accepts only `0777` bits |
| `mkdir` | Exactly mode `0755`, the native creation mode; other modes return `ENOTSUP`, never create-then-chmod |
| `chdir`, `getcwd`, `rename`, `unlink`, `rmdir` | Inherited native cwd and relative paths, native namespace/DAC/open-description rules; 128-byte absolute paths and 47-byte components |
| `isatty` | Reports native console descriptors, not a POSIX terminal/session; nonconsole sets `ENOTTY`, invalid descriptor sets `EBADF` |
| `minik_spawn`, `minik_spawn_io` | Native raw command string, inherited cwd/identity, optional three existing stdio descriptors; not fork/exec or a shell |
| `waitpid` | A positive direct-child PID only, options `0` or `WNOHANG`; null status allowed; uses 64-bit native `WAIT_POLL` storage and yields until reaped |
| `minik_cancel` | Native cancellation, no POSIX signal number; resulting exit code 137 |
| `minik_yield`, `exit`, `_exit` | Native yield/exit; no atexit handlers, buffered streams or signal dispatch |
| Strings, `puts`, `perror`, `strerror` | Byte strings and unbuffered descriptor output; no FILE streams or printf formatting |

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
an unrelated process or report success. `O_EXCL`, `O_NONBLOCK`, `O_CLOEXEC`,
unsupported modes and flag combinations are rejected before mutation.
There is no full `fcntl`, `select`/`poll`, signals, pthreads, TLS, allocator,
FILE/stdio buffering, locale, floating-point printf/libm, time API, sockets
compatibility layer, links, timestamps, mmap, dynamic linking or Linux ABI.
Unavailable functions are not declared/implemented and will not link.
Do not assume programs written for a general POSIX libc can be recompiled
unchanged against this surface.

Native x87/SSE2 arithmetic has eager per-task context isolation; it does not
add libc floating-point formatting or libm. `make c-numeric` builds the original
disk-only `user/c/examples/numeric.c` using SSE2/f64 while retaining the existing
general-register-only C library and kernel flags. `make check-fpu` runs it on
private disposable disks with 1/2/4 CPUs. See [the exact state contract](fpu.md).

## Actual validation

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
