# Experimental Linux x86_64 ABI

MiniK can execute freestanding Linux x86_64 ELF programs, tested static musl
programs, and an original GNU dynamic loader with a small shared-library fixture.
The programs issue actual Linux `syscall` instructions. MiniK handles them in
its own kernel, using its own scheduler, address spaces and descriptors.
There is no Linux kernel, host service, remote CLI bridge or CPU translation
inside MiniK. Docker/QEMU remain build and test infrastructure.

**This is not general Linux compatibility. Node, Claude Code, Cursor, Bun,
Bash and general glibc applications are not established as executable.**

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
unit preserves the modern Mach-O/Darwin loader and the shared x86_64 SYSCALL
entry. Native MiniK processes cannot dispatch Linux calls through that entry.

`LINUX_SPAWN` (native call 306) takes the same checked `SpawnVector` record as
`SPAWN_VECTOR`, with zero reserved arguments. Native callers can use
`minik_user::spawn_linux`. The child inherits descriptors, environment, cwd,
identity, jail and resource-group membership. The launcher waits for the child
and returns its exit status; it is not Linux `execve`.
Cancellation of the actual Linux PID releases its resources and lets the
launcher finish. Killing only a background launcher (`kill %JOB`) does **not**
kill its Linux child: native `PROCESS_KILL` is PID-only and native reparenting
is intentional. Shell-direct Linux launch or an explicit child-lifetime
contract is a separate required integration; do not signal the inherited
background process group, which can contain the shell and other jobs.

Linux processes cannot enter MiniK's native `int 0x80` ABI or Darwin's syscall
namespace. Unsupported calls return Linux `-ENOSYS` (-38), not fake success.
The 32-bit Linux `int 0x80` interface is not implemented.

## Implemented loading and startup

- ELF64, little-endian x86_64 `ET_EXEC` or supported `ET_DYN`, OSABI System V or GNU/Linux, ABI version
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

`ET_DYN` uses an explicit fixed 4-MiB load bias. Only the planner's metadata
is normalized; mapped ELF bytes and executable fingerprints remain original.
File-backed `PT_DYNAMIC` and `PT_TLS` metadata are checked against load segments.
The kernel does not relocate an application or initialize its libc TLS:
the original loader or tested musl startup performs that work. FSBASE is
saved/restored per task. `PT_INTERP`, executable GNU stacks and unsupported
program-header features are rejected rather than ignored.

## Implemented syscalls

| Linux x86_64 numbers | Operations |
|---|---|
| 0, 1, 3 | `read`, `write`, `close` |
| 39, 110, 186 | `getpid`, `getppid`, `gettid` |
| 60, 231 | `exit`, `exit_group` |
| 102, 104, 107, 108 | `getuid`, `getgid`, `geteuid`, `getegid` |
| 63 | `uname` |
| 2, 5, 17, 21, 72, 257, 262 | Bounded read-only `open`/`openat`, descriptor `fstat`, `pread64`, access checks, supported `fcntl`, limited `newfstatat` |
| 9, 10, 11, 12 | Supported private anonymous/file `mmap`, `mprotect`, `munmap`, `brk` |
| 16 | `TIOCGWINSZ` on real Console/PTY descriptors |
| 20 | Bounded `writev` |
| 96, 201, 228, 229 | Supported timeval/UTC/monotonic clocks and resolutions |
| 158, 218, 302 | FSBASE, `set_tid_address`, read-only actual resource limits |
| 202 | Real private futex wait/wake subset and deadlines; no Linux threads |

Read/write call the existing asynchronous descriptor backend directly, without
nesting the large native dispatcher. Pipes really
block and resume; writes can be short and callers must loop. Each transfer is
limited to the native 4096-byte buffer. File descriptors use Linux's low
32-bit argument convention, including during blocked-call retries. Guest
copies check range, overflow and write permission. Errors use negative Linux
errno values, including EBADF, EFAULT, EAGAIN and EPIPE. Descriptor validity/access
is checked before copying read/write buffers. Even a zero-length transfer
rejects an address above the supported user range, while a null zero-length
buffer remains valid. Blocking retries retain the original Linux syscall.

Metadata and flags describe actual shared open-file descriptions, not an
assumed object based on FD number. Modern shell Console descriptors can be
read/write on all three standard FDs; `F_GETFL` then correctly reports
`O_RDWR` on each. Regular-file mapping holds the actual description/node;
positioned reads and stat do not consume its shared offset. Console, PTY and
local sockets are never treated as regular files. Unsupported null-device
stat currently returns `ENOSYS`.

MiniK has one UID/GID pair, so real and effective IDs are equal. Linux clone is
not available, and the sole thread reports TID equal to PID. Existing MiniK
jail visibility controls `getppid`. `uname` identifies the kernel as MiniK,
not a fabricated Linux release.

This is not a full implementation of every Linux side effect. In particular,
there is no signal delivery, including SIGPIPE, general Linux termios layer,
directory descriptors/enumeration or Linux socket ABI. Unsupported flags and
operations, including robust-list registration, are rejected explicitly.

## Reduced modern replay and resource contract

The source reference is frozen Linux revision
`851cc7ec7324faa59838531d9c600ea7ae9b4583`; this is a semantic port onto modern
runtimeCore base `857214c36d0852b442ec71b496d1d4dab9ad84f6`, not an overlay of
the old Process, AddressSpace, ELF, ABI or architecture implementations.
Native/Darwin admission, executable byte fingerprints/auditing, OFD ownership,
physical Console loans and native process/session conventions are retained.

Only existing `LINUX_SPAWN306` LIGHT is admitted: **512 owned pages, 32 VMAs,
64-KiB user stack, 64-KiB dispatch stacks, 128-MiB default guests**.
Native 512/2048/4096 profiles, the 8192-page allocator ceiling, 512-MiB
physical ceiling and 2-GiB user-address ceiling are unchanged. The frozen
153 selectors, 65536-page budget, 48 VMAs and 128-KiB user stack are **not**
ported or inferred from file size, inheritance or ELF OSABI.

Linux mappings remain low: images `0x400000..0x1000000`, heap
`0x10000000..0x11000000`, private mappings `0x40000000..0x50000000`.
File staging, scratch/data/table frames and retained backing nodes have real
ownership, permission checks and rollback. V5's 3584-byte payload hint avoids
misaligned repeated I/O; it does not bypass backend validation or create a cache.

The pinned original Linux Node from the frozen branch needs **29434 PT_LOAD
pages**, already exceeding even modern PRIVATE4096 before stack/TLS/heap or
staging. Its 8-library namespace and NodeStart experiments are excluded here.
On the frozen larger profile, `--version` reached the real
`pthread_sigmask(SIG_SETMASK,{SIGUSR1},NULL)` and failed at Linux14 `ENOSYS`;
there was **no version or JavaScript output**. Those historical results are not
modern-port passes. Do not store masks/actions and return success without real
signal delivery/return machinery.

The modern focused harness is:

```sh
# Existing minik-dev image and musl1.2.5 toolchain in build/musl/install.
docker run --rm --network none --memory=768m --memory-swap=768m \
  -v "$PWD:/work" -w /work minik-dev \
  python3 tools/linux-compat.py --cpus 2
# Repeat with --cpus 4.
```

It uses original Linux toolchains, a hash-pinned original GNU loader, new
private V5 disks and CLI ISOs. It exercises GNU static/PIE startup/argv/env,
musl TLS/allocation, VM/heap/protection/rollback, actual metadata/clocks,
small-library loader resolution, genuine faults and actual-Linux-PID
cancellation with exact reclamation. Each persistent run directory contains
the exact fixtures, hashes, transcript and kernel/ISO. It does not run Node
or authenticate an agent.

The fixture ELF preflight below includes 16 user-stack pages, six root/page-table
pages and one ownership-record page in each total; no initial heap is allocated.
These are initial loading budgets, not claimed peaks after libc allocation or
file staging. Musl's checked TLS template has 4 file bytes, 5 memory bytes and
4-byte alignment. Subsequent allocations/staging remain charged to LIGHT512.

| Fixture | Image pages | Read-only image pages | Initial owned-page preflight |
|---|---:|---:|---:|
| GNU freestanding static | 7 | 3 | 30 |
| GNU freestanding PIE | 8 | 3 | 31 |
| Static musl | 10 | 8 | 33 |
| Original GNU loader | 52 | 48 | 75 |
| File/VM probe | 7 | 4 | 30 |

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

Historical first-milestone evidence (before this semantic port): its private
ISO passed the guest suite on 1, 2 and 4 CPUs at 128 MiB:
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

1. **Beyond the measured libc subset:** extend the proven static musl/low-VM
   subset to the actual libc/runtime requirements. Do not equate small
   GNU-loader resolution or static musl with general glibc/Node support.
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
