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

The shell does **not** implement quotes or escapes. Everything after `-c` is
Python source, with its spaces and Python string quotes preserved. Do not surround
the whole source with shell-style quotes. In the `exec` example the literal
backslash-n sequences are decoded by Python, not the shell.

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
| `WRITE` (1) | Console output, split into chunks no larger than 4096 bytes |
| `READ_KEY` (2) | Serial console input; `-11` means no input yet |
| `EXIT` (3) | Exit with success, exception, usage, or `SystemExit` status |
| `YIELD` (6) | Wait cooperatively when input is unavailable |
| `READ_FILE` (8) | Read the entire RAMFS script, up to 4096 bytes |
| `GET_ARGS` (9) | Read the shell's original command string, up to 256 bytes |
| `ALLOC_PAGES` (11) | Allocate 64 zeroed pages for the GC heap |

File, argument, input, and allocation failures are surfaced as interpreter errors
or explicit fatal diagnostics. Console-write failure terminates with status 1
because the failed output channel cannot reliably carry a diagnostic.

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
   whitespace) to the upstream lexer. With a path, `READ_FILE` fills a static
   4096-byte buffer and the lexer receives its explicit byte length, so a
   full-capacity file does not require a trailing NUL.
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
- No POSIX layer, file descriptors, `open`, streams, filesystem imports, packages,
  `os`, `socket`, networking modules, threads, subprocesses, or dynamic loading.
  Built-in modules such as `sys` and `gc` are importable; RAMFS modules are not.
- RAMFS scripts are read-only to this interpreter, at most 4096 bytes, with
  absolute paths. Create/change them with the existing shell `write` command.
  Files and interpreter state disappear at reboot/process exit respectively.
- Shell command lines are at most 256 ASCII bytes and script arguments are
  whitespace-separated. Use a RAMFS file or multiline REPL for larger programs.
- The heap is fixed at 256 KiB. Large programs/data can exhaust it.
- Ctrl-C cancels input only; it does not interrupt executing Python bytecode.
  An infinite Python loop requires restarting the VM. Raw/paste REPL protocols,
  terminal auto-indent, and soft-reset semantics are not implemented.
- `sys.stdin`, `sys.stdout`, and `sys.stderr` file objects are disabled. Console
  `print` works through the direct syscall output bridge.

## Validation and licensing

`tools/python-smoke.py` boots the real ISO under QEMU without a NIC. It checks
integer and big-integer arithmetic, functions/comprehensions, handled/unhandled
exceptions, source names, script arguments, RAMFS execution, multiline REPL,
input cancellation, exit codes, unsupported features, explicit/automatic GC,
local roots, heap/recursion exhaustion, repeated process-page reclamation, and
return to a working shell. It imports the existing `tools/smoke.py` guest driver.
`make check` runs both the existing OS/network regression suite and these checks.

MicroPython is MIT-licensed, copyright Damien P. George and individual upstream
contributors. The source and its per-file notices remain intact in
`/opt/micropython`. `user/micropython/LICENSE` retains the upstream MIT notice and
pin; the ISO carries that notice at `/MICROPYTHON-LICENSE.txt`. Distribute the
notice alongside a standalone copy of the interpreter ELF as well. This build
does not incorporate upstream ports or their separately licensed dependencies.
