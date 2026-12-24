# MicroPython on Minik

`/bin/python` is a real upstream MicroPython interpreter running as an independent
ring-3 x86_64 ELF. Minik's kernel and existing programs remain Rust. The interpreter
is C, explicitly reused rather than rewritten or represented by a fake Python
subset.

## Usage

```text
python
>>> 6 * 7
42
>>> def square(x):
...  return x*x
...
>>> square(9)
81
```

Press Ctrl-D at a prompt to return to the Minik shell. Ctrl-C cancels input,
including an unfinished block. Exceptions print a traceback and leave the REPL
usable. The REPL uses upstream line editing and continuation detection; terminate
a function or loop definition with a blank line. There is no automatic indent.

```text
python -c print('hello world', 6 * 7)
python -c exec("for i in range(3):\n print(i*i)")
write /tmp/demo.py import sys; print('RAMFS', sum(range(10)), sys.argv)
python /tmp/demo.py hello world
```

The shell does **not** remove quotes or interpret argument escapes. Python source,
spaces, and string quotes are preserved. Do not surround the whole source with
shell-style quotes. In the `exec` example literal backslash-n sequences are
decoded by Python, not the shell. Whitespace-separated pipeline/redirection
operators outside quotes and balanced `()[]{}` are shell syntax, even after `-c`.
Protect top-level Python operator statements inside `exec("...")` or parentheses.

Script paths must be absolute. Additional whitespace-separated words become
`sys.argv[1:]`; `sys.argv[0]` is the script path (`-c` for command execution).
There is no quoting for script arguments. Uncaught exceptions exit with status 1,
invalid command options with status 2, and `sys.exit(n)` uses the low eight bits
of `n`. Successful execution exits with status 0.

## Upstream and build path

- Upstream: <https://github.com/micropython/micropython>, release **v1.24.1**.
- Exact commit: `ecfdd5d6f9be971852003c2049600dc7b3e2a838`.
- The Dockerfile fetches that release into `/opt/micropython` and verifies the
  commit. No upstream source tree is vendored into this repository.
- Debian's `gcc-x86-64-linux-gnu` and `libc6-dev-amd64-cross` supply the cross
  compiler and C headers, including on an ARM build host. **Linux libc is not
  linked or called.** The binary uses upstream freestanding string/printf helpers.
- `make image` builds the existing Rust programs, runs `make python`, then builds
  the kernel with the interpreter embedded by `kernel/src/fs.rs`.
- `user/micropython/Makefile` uses upstream `py/py.mk` and `py/mkrules.mk`.
  Upstream tools generate qstrs, module registrations, root-pointer registrations,
  compressed errors, and version headers into `build/micropython-port`.
- The output is `target/x86_64-unknown-none/release/python`, linked statically
  through the existing `user/linker.ld`, not the host's default Linux linker
  script. It has no dynamic loader or runtime libc dependencies.
- Code and constants start at `0x400000`; the loader maps code RX, constants R/NX,
  and data RW/NX. The ELF's load segments stay below `0x1000000`.
- C compilation uses `-ffreestanding -fno-builtin -fno-stack-protector
  -fno-pie -mno-red-zone -mgeneral-regs-only`; linking uses `-nostdlib -static
  -no-pie`. Floating point and native emitters are disabled. Upstream's x64
  non-local-return implementation handles exceptions without libc `setjmp`.

The normal `make build`, `make run`, and `make test` commands include this port.
For an isolated development image:

```sh
make IMAGE=minik-micropython-dev build
docker run --rm --network none -v "$PWD:/work" minik-micropython-dev make check-python
```

`check-python` is an in-container target. Image creation fetches pinned upstream
sources and Debian packages; compilation and guest tests run with Docker
networking disabled. No MicroPython packages, submodules, native emitters, or
`mpy-cross` build are required.

## Runtime and syscall bridge

`user/micropython/main.c` provides the C entry point `_start` and the small bridge
MicroPython needs. The initial stack already has SysV function-entry alignment;
there is no Linux startup code, `argc`/`argv` stack, or host environment.

The bridge issues `int 0x80` with RAX holding the Minik syscall number/result and
RDI, RSI, RDX, and R10 holding arguments. Inline assembly marks memory and flags as
clobbered; Minik saves/restores the other user registers.

| Syscall | Interpreter use |
| --- | --- |
| `EXIT` (3) | Exit with success, exception, usage, or `SystemExit` status |
| `GET_ARGS` (9) | Read the shell's original command string, up to 256 bytes |
| `ALLOC_PAGES` (11) | Allocate 64 zeroed pages for the GC heap |
| `FD_OPEN` (26) | Open guest files, or probe import candidates read-only |
| `FD_READ` (27) | Read a file, console, or pipe with offsets/EOF, blocking only the calling task |
| `FD_WRITE` (28) | Write at most 4096 bytes, handling partial writes |
| `FD_CLOSE` (29) | Release a descriptor, including context-manager and GC cleanup |
| `FD_SEEK` (33) | File seek/tell with start/current/end origins |

Imports add no syscalls or ABI changes; they reuse the descriptor/filesystem ABI.
The interpreter no longer uses the whole-file `READ_FILE` syscall for scripts.
File, argument, input, and allocation failures are surfaced as interpreter errors
or explicit fatal diagnostics. Console-write failure terminates with status 1
because the failed output channel cannot reliably carry a diagnostic.

## Real guest file objects and standard streams

The port implements upstream's `mp_stream_p_t` read/write/ioctl protocol over
Minik descriptors; it does not use host Python, host files, libc, or a VFS shim.
The enabled upstream `io`/`sys` support supplies the generic stream methods and
standard-stream output machinery. Port file objects provide text and binary
variants and `open(path[, mode])` with `r`, `w`, or `a`, optional `+`, and one
`b` or `t` modifier. The default is `r`; paths are absolute and embedded NULs
are rejected. Only positional open arguments are implemented.

```text
python -c f=open('/tmp/note','w'); f.write('hello\n'); f.close()
python -c print(open('/tmp/note').read())
python -c exec("with open('/tmp/note','a') as f:\n f.write('again\\n')")
python -c import sys; print(sys.stdin.read()) < /tmp/note
python -c import sys; sys.stderr.write('diagnostic\n') 2> /tmp/errors
```

`read`, `readinto`, `readline`, `readlines`, iteration, `write`, `seek`, `tell`,
`flush`, `close`, and `with` use the real upstream stream helpers. `flush` is
an unbuffered no-op after validating that the file object remains open. `close`
is idempotent on an already-closed object. Unreachable file objects have a GC
finalizer; all remaining fds close on process exit/fault. Prefer explicit
close/context managers because collection is conservative and not immediate.
The descriptor limit is 16 per process, including stdin/stdout/stderr.

`sys.stdin`, `sys.stdout`, and `sys.stderr` are text objects backed by fds 0/1/2.
Redirected/piped output has no UART newline translation or console escaping.
Tracebacks go to fd 2. Interactive readline uses blocking reads from fd 0, with EOF
mapped to its Ctrl-D action. There is no `.buffer` standard-stream attribute,
keyword-argument open, encoding/newline configuration, `fileno` method, or
general POSIX compatibility. Seek on pipes/console fails explicitly. Writable
RAMFS and legacy MinikFS v1/v2 files remain limited to 4096 bytes; MinikFSv3
streams files up to 2 MiB. Exceeding backend capacity raises an error
after any accepted partial write, never a successful truncated result.

## Source imports and packages

The port enables upstream `MICROPY_ENABLE_EXTERNAL_IMPORT`, not a replacement
parser or host importer. Create these files at the **Minik shell**:

```text
write /tmp/calc.py def twice(value): return value*2
mkdir /tmp/greeting
write /tmp/greeting/__init__.py from .message import text
write /tmp/greeting/message.py text='hello from a guest package'
python -c import calc,greeting; print(greeting.text,calc.twice(21))
```

The last command prints `hello from a guest package 42`. `greeting` is a source
package directory with an executed `__init__.py`; `.message` is an actual relative
import. Nested packages and `from ..module import name` also work. Upstream
resolves these relative **module names**, so no forbidden `.`/`..` filesystem
components are sent to the kernel.

The search policy is deliberately guest-only:

- REPL and `-c`: `sys.path == ['/tmp']`.
- Absolute scripts: the script directory precedes `/tmp`, without duplicating
  `/tmp` when it is already the script directory. For example
  `python /data/app/main.py` starts with `['/data/app', '/tmp']`, allowing
  `import helper` to find `/data/app/helper.py`.
- Change `sys.path` with normal list operations or assignment. Entries must be
  absolute guest paths. Empty/relative entries raise `ValueError` when searched;
  there is no kernel cwd, host path, environment search path, or automatic
  `sys.path` change when opening an ordinary file.
- `/` and trailing/redundant separators in search entries work; the port
  collapses separators for guest lookup. `.`/`..` components are still invalid.
  Kernel limits remain 128 path bytes and 47 bytes per component, including
  source suffixes. Invalid/oversized paths raise errors, not a prefix lookup.
- `/data/lib` is an explicit persistent library location, not an unconditional
  default. Create it on a provisioned mounted disk, then use
  `import sys; sys.path.append('/data/lib')`. A missing disk or storage failure
  must not be silently treated as a nonexistent Python module.

For example, after provisioning the normal `/data` disk:

```text
mkdir /data/lib
mkdir /data/lib/greeting
write /data/lib/greeting/__init__.py from .message import text
write /data/lib/greeting/message.py text='survives reboot'
python -c import sys; sys.path.append('/data/lib'); import greeting; print(greeting.text)
```

After a genuine reboot, repeat only the last command to import the saved package.
The files persist; `sys.path`, module objects, and all other interpreter state
are rebuilt in each process. No boot script or automatic package installer runs.

Upstream provides `sys.modules` caching and single initialization within a
process, package `__path__`, relative-import resolution, and removal of failed
modules from the cache. `__file__` and traceback filenames identify the guest
source path; a directly executed script also has `__file__`. Upstream MicroPython
uses a string `__path__` and permits a directory without `__init__.py` as an empty
package; it is not CPython's full multi-location namespace-package machinery.
Relative imports require a package context, not a directly executed script.
An empty `sys.path` restricts upstream imports to built-ins, even if a source
module was previously cached.

`mp_import_stat` probes with read-only `FD_OPEN`, closes a successful probe
immediately, and recognizes the kernel's directory error as a package candidate.
Only `NOT_FOUND` means "try the next candidate"; invalid paths, wrong directory
types, descriptor exhaustion, unavailable disks, and real I/O errors propagate
as `OSError` with the actual Minik error number. A genuinely absent module raises
upstream `ImportError`; syntax errors and exceptions *inside* a module retain
their original types and guest traceback filenames.

The port's `mp_lexer_new_from_file` feeds upstream `mp_lexer_new` through
`mp_reader_t`, using a 128-byte buffer and the same descriptor read/close hooks
as guest file objects. EOF is distinct from an I/O error. Scripts share this
reader, so neither execution nor import ever silently parses only the first
4096 bytes. Mutable RAMFS/v1/v2 files remain bounded to 4096 bytes by
RAMFS/MinikFS; tokens, parse trees, and compiled modules still consume the fixed
GC heap. Larger future files can stream, subject to heap/stack/backend limits.
There is no write of `.pyc` or `.mpy` cache files.

The reader is allocated before opening its descriptor. An NLR jump callback
closes it if lexer allocation or the initial token read fails; after creation,
upstream parser cleanup closes it on success or parse failure, before execution
begins. Runtime/import failures therefore do not retain source descriptors.
This cleanup does not wait for GC. Unreferenced parser/module objects remain
the responsibility of the normal bounded collector.

Imports work inside `-c`, scripts, the interactive REPL, and newline-terminated
REPL input redirected from a file or pipe. This does not add a `python -` mode or
change upstream readline's interactive EOF behavior; use an absolute script
path for batch execution.

## Heap, GC, and stack roots

Startup requests one 64-page allocation (256 KiB) and calls upstream `gc_init`.
There is no system `malloc`: MicroPython allocations use its bounded, non-moving
mark/sweep collector. The kernel reclaims all code, stack, heap, and page-table
frames when the process exits, including exception exits.

`mp_cstack_init_with_sp_here(48 * 1024)` captures the stack top before interpreter
initialization. With a 4096-byte stack-check margin this gives MicroPython a
44 KiB checked stack budget within Minik's 64 KiB initial stack, reserving room
for C frames and exception handling. It is not a general C memory-safety proof.
Python recursion exhaustion raises `RuntimeError`; heap exhaustion raises
`MemoryError` instead of expanding the address space.

`gc_collect` calls upstream `gc_collect_start`, then
`gc_helper_collect_regs_and_stack`, then `gc_collect_end`. The upstream x64
helper captures callee-saved RBX, RBP, R12-R15 and conservatively scans the stack
through the captured top, so objects held in C frames/registers remain roots.
The collector also scans MicroPython's registered VM/global roots. This is not
the incomplete minimal-example collector that omits register roots.

## Compilation, execution, and REPL flow

The port starts from upstream's core-feature configuration with the compiler,
GC, source-line information, REPL helpers, MPZ arbitrary-size integers, `sys`,
and `gc` enabled.

1. `_start` reads the raw shell command and removes the executable name.
2. With no arguments it initializes upstream readline and enters the REPL.
   `mp_repl_continue_with_input` detects unfinished compound statements;
   Ctrl-C discards the current input and Ctrl-D exits.
3. With `-c`, the remainder of the command is passed unchanged (except leading
   whitespace) to the upstream lexer. With a path, the guest descriptor-backed
   reader streams the complete file to that same lexer; a full-capacity file
   does not require a trailing NUL.
4. Upstream `mp_parse` builds a parse tree, `mp_compile` produces bytecode, and
   `mp_call_function_0` runs the module. REPL input uses single-input mode so
   expression values print; scripts and `-c` use file-input mode.
5. Upstream non-local-return exception handling catches syntax/runtime errors
   and prints tracebacks with source names. The REPL continues; batch execution
   returns status 1. `SystemExit` terminates the process in either mode.

## Supported features and deliberate limits

Functions, loops, comprehensions, classes, generators, exceptions, strings,
bytes, lists, dictionaries, sets, tuples, and arbitrary-size integer arithmetic
come from upstream MicroPython. This is MicroPython's core configuration, **not
CPython or the full MicroPython Unix port**.

- No floats or complex arithmetic, FPU/SIMD process context, or native/Viper/inline
  assembly emitters. Floating-point literals produce an explicit syntax error.
- Source `.py` modules/packages and built-in `sys`/`gc`/`io` are supported, but
  there is no pip/PyPI installer, full CPython standard library, or promise of
  arbitrary third-party compatibility. Frozen, native, shared-library and `.mpy`
  imports are disabled. This change enables no unrelated built-in modules.
- No POSIX layer, `os`, `socket`, networking modules, Python threads,
  subprocesses, or dynamic loading.
- Mutable RAMFS/v1/v2 scripts/modules are at most 4096 bytes; v3 supports
  larger source through the same streaming reader, within compiler/heap budgets. Use absolute
  paths. Create/change them with guest `open` or the shell `write` command.
  `/tmp` files disappear at reboot; `/data` files persist on a mounted disk.
  Interpreter state disappears on process exit.
- Shell command lines are at most 256 ASCII bytes and script arguments are
  whitespace-separated. Use a RAMFS file or multiline REPL for larger programs.
- The heap is fixed at 256 KiB. Large programs/data can exhaust it.
- Ctrl-C cancels input only; it does not interrupt executing Python bytecode.
  An infinite Python loop requires restarting the VM. Raw/paste REPL protocols,
  terminal auto-indent, and soft-reset semantics are not implemented.
- UART input remains raw without a general terminal line discipline; the
  interpreter's own REPL handles Ctrl-D/Ctrl-C input actions.

## Validation and licensing

`tools/python-smoke.py` boots the real ISO under QEMU without a NIC. It checks
integer and big-integer arithmetic, functions/comprehensions, handled/unhandled
exceptions, source names, script arguments, RAMFS execution, multiline REPL,
input cancellation, exit codes, unsupported features, explicit/automatic GC,
local roots, heap/recursion exhaustion, repeated process-page reclamation, and
return to a working shell. Guest-created imports cover modules, package
initialization, nested/relative imports, script directories, `sys.path`,
single-initialization caching, missing modules versus code/syntax/I/O/resource
errors, guest traceback names, exactly 4096-byte source and errors at its end,
file/pipe-driven input, repeated successful/failed imports, all 13 available
nonstandard fds after failures, GC recovery, and page reclamation.
`build/python-test.log` retains its serial transcript. It imports the existing
`tools/smoke.py` guest driver. `tools/storage.py` additionally imports a persistent
source package with relative imports before and after separate QEMU boots, on a
read-only disk, and verifies that failed storage produces `OSError`, using only
private disposable images.
`tools/io.py` additionally checks real guest file/context-manager round trips,
binary-byte equality, shared descriptor offsets, standard-stream redirection,
closed/missing/invalid files and modes, GC finalizers, pipe capacity, EOF, broken
pipe, and exit/fault cleanup. `make check` runs all suites, with no external
network dependence.

MicroPython is MIT-licensed, copyright Damien P. George and individual upstream
contributors. The source and its per-file notices remain intact in
`/opt/micropython`. `user/micropython/LICENSE` retains the upstream MIT notice and
pin; the ISO carries that notice at `/MICROPYTHON-LICENSE.txt`. Distribute the
notice alongside a standalone copy of the interpreter ELF as well. This build
does not incorporate upstream ports or their separately licensed dependencies.
