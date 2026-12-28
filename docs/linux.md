# Experimental Linux x86_64 ABI

MiniK can now execute freestanding static Linux x86_64 ELF programs in ring 3.
The programs issue actual Linux `syscall` instructions. MiniK handles them in
its own kernel, using its own scheduler, address spaces and descriptors.
There is no Linux kernel, host service, remote CLI bridge or CPU translation
inside MiniK. Docker/QEMU remain build and test infrastructure.

**This is the first execution milestone, not general Linux compatibility.
Claude Code, Node/Bun, Bash, musl/glibc applications and shared libraries do
not run with this subset.**

## Execution and ABI selection

The native `/bin/linux` launcher accepts:

```text
linux /data/hello
linux /data/probe 'a b' '' tail
echo input | linux /data/copy
linux /data/hello > /data/output
```

These are disk-installed examples, not files preinstalled on the usual data
disk. The acceptance harness provisions them on private temporary disks.

Explicit selection is necessary: native MiniK ELF files and many Linux ELF
files both use the System V OSABI byte. ELF magic alone cannot select a syscall
ABI. Ordinary native launches retain MiniK's `int 0x80` interface. This
standalone unit does not include a Mach-O loader or Darwin syscall handlers.
The separate shared x86_64 SYSCALL-entry prerequisite supplies the generic
`syscall64_entry` and rejects fast syscalls from native MiniK processes.

`LINUX_SPAWN` (native call 306) takes the same checked `SpawnVector` record as
`SPAWN_VECTOR`, with zero reserved arguments. Native callers can use
`minik_user::spawn_linux`. The child inherits descriptors, environment, cwd,
identity, jail and resource-group membership. The launcher waits for the child
and returns its exit status; it is not Linux `execve`.

Linux processes cannot enter MiniK's native `int 0x80` ABI or Darwin's syscall
namespace. Unsupported calls return Linux `-ENOSYS` (-38), not fake success.
The 32-bit Linux `int 0x80` interface is not implemented.

## Implemented loading and startup

- ELF64, little-endian x86_64 `ET_EXEC`, OSABI System V or GNU/Linux, ABI version
  zero; at most 16 program headers.
- Existing executable address range `0x400000..0x1000000`, private zero-filled
  data/BSS, readable segments, W^X and a nonexecutable 64-KiB stack.
- Checked file/memory ranges and alignment, nonoverlapping mapped pages and an
  entry point inside file-backed executable bytes.
- The complete program-header table must be covered by a file-backed load
  segment, so `AT_PHDR` points to actual mapped headers.
- Initial RSP is 16-byte aligned, with `argc`, NUL-terminated `argv`, `envp` and
  auxiliary-vector pairs. Quoted and empty arguments survive the native launcher.
- Auxv supplies PHDR/PHENT/PHNUM, PAGESZ, BASE, FLAGS, ENTRY, UID/EUID/GID/EGID,
  CLKTCK, SECURE, RANDOM, EXECFN and NULL. RANDOM points to 16 guest-generated
  random bytes; unavailable entropy makes launch fail explicitly.
- Current native limits apply: up to 128 arguments within 512 encoded bytes,
  eight environment entries within 1280 encoded bytes, and bounded paths.

The loader rejects PIE/`ET_DYN`, `PT_INTERP`, `PT_DYNAMIC`, `PT_TLS`,
executable GNU stacks and unsupported program-header types. It does not
silently ignore a required dynamic linker or TLS setup.

## Implemented syscalls

| Linux x86_64 numbers | Operations |
|---|---|
| 0, 1, 3 | `read`, `write`, `close` |
| 39, 110, 186 | `getpid`, `getppid`, `gettid` |
| 60, 231 | `exit`, `exit_group` |
| 102, 104, 107, 108 | `getuid`, `getgid`, `geteuid`, `getegid` |
| 63 | `uname` |

Read/write reuse native bounded asynchronous descriptor jobs. Pipes really
block and resume; writes can be short and callers must loop. Each transfer is
limited to the native 4096-byte buffer. File descriptors use Linux's low
32-bit argument convention, including during blocked-call retries. Guest
copies check range, overflow and write permission. Errors use negative Linux
errno values, including EBADF, EFAULT, EAGAIN and EPIPE.

MiniK has one UID/GID pair, so real and effective IDs are equal. Linux clone is
not available, and the sole thread reports TID equal to PID. Existing MiniK
jail visibility controls `getppid`. `uname` identifies the kernel as MiniK,
not a fabricated Linux release.

This is not a full implementation of every Linux side effect. In particular,
there is no signal delivery, including SIGPIPE, Linux terminal ioctl layer,
filesystem-opening/stat ABI or Linux socket ABI. Inherited native descriptors
are the only I/O handles this subset can use.

## Reproducible private acceptance

With the existing `minik-dev` toolchain image available, from the repository:

```sh
docker run --rm --pull=never --network bridge \
  -e CARGO_HOME=/work/build/linux-cargo \
  -e CARGO_TARGET_DIR=target/linux -e CARGO_BUILD_JOBS=2 \
  -v "$PWD:/work" minik-dev sh -c '
    cargo fetch --locked &&
    make image OUT=target/linux/x86_64-unknown-none/release \
      ISO=build/linux.iso ISO_ROOT=build/linux-iso \
      EMBEDDED_USER_DIR=target/linux/embedded \
      MICROPYTHON_BUILD=/work/build/linux-micropython &&
    python3 tools/linux-build.py &&
    EMBEDDED_USER_DIR=target/linux/embedded \
      python3 tools/linux.py --iso build/linux.iso --cpus 1 2 4
  '
```

The fetch restores public dependencies missing from older toolchain caches;
subsequent builds can use `--network none`. It does not run Claude Code.
After a matching ordinary ISO build, `make check-linux CPUS=2` runs the focused
suite; `make linux-examples` only builds the test ELFs.

The GNU-built fixtures also execute unchanged in the Linux toolchain as a
baseline. On ARM this requires the existing x86_64 QEMU user-mode/binfmt
support. The ABI-isolation fixture is MiniK-only.

The private ISO passed the guest suite on 1, 2 and 4 CPUs at 128 MiB:
startup vectors, BSS, identity, checked copies/errno, inherited file and pipe
I/O, repeated backpressure with wide FD arguments, nonzero exit, jailed
execution, 21 malformed/unsupported ELF cases, exact repeated frame baselines
and persistence after reboot. Logs are `build/linux-{1,2,4}.log`.
The existing native smoke suite and ABI unit tests also passed. The original
shared-workspace build additionally passed the separate Darwin Mach-O suite;
that loader and its tests are not included in this standalone Linux unit.
The standalone extraction was independently rebuilt without USB or Darwin and
passed the same 1/2/4-CPU suite, native smoke and ABI unit tests. Its native
probe additionally verifies that Linux/Darwin fast syscall numbers cannot
dispatch from a native MiniK process.

## Remaining path to Claude Code

1. **Memory and a real libc baseline:** implement Linux `brk`, anonymous and
   file-backed `mmap`, `munmap`, `mprotect`, per-thread FS/TLS and `arch_prctl`;
   validate unmodified musl programs, then the required libc/runtime.
2. **Files, processes and synchronization:** Linux layouts and semantics for
   `openat`/stat/getdents/fcntl, cwd/path operations, `execve`, clone/fork,
   wait, futexes, clocks and random bytes. Preserve descriptors and cleanup
   across failure, cancellation and exec.
3. **Signals and terminals:** delivery/masks/return frames, process groups and
   sessions, controlling terminals, PTYs, termios/ioctls, resize and poll/epoll.
   Native terminal or thread support alone does not provide these Linux ABIs.
4. **Dynamic binaries:** ELF PIE, interpreter loading, shared-object mappings,
   relocations and TLS initialization with a real Linux dynamic linker/libc.
5. **Application dependencies and networking:** real Linux socket/readiness
   semantics and the runtime's filesystem interfaces, shell, search tools,
   certificates and credential storage. Native MiniK HTTPS alone is not the
   Linux socket ABI expected by a bundled TLS library.
6. **The actual pinned Claude Code Linux binary:** inspect its interpreter,
   libraries and runtime requirements, inventory required syscalls, then prove
   version/startup, authentication and useful CLI work entirely in the guest.
   Do not assume the native installer requires a separate Node.js installation.

Resource limits must also change deliberately: the current physical-frame
allocator covers at most 512 MiB, user addresses are below 2 GiB and per-process
ownership defaults to 512 pages with an 8192-page ceiling. Merely increasing
QEMU's `-m` does not remove these kernel limits or establish enough memory for
Claude Code.
