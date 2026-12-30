# Minik

An educational x86_64 operating system written in Rust: its own kernel,
user-mode processes, RAM filesystem, `init`, shell, and standalone commands.
It does not use the Linux kernel, a host libc, BusyBox, or an existing shell.
It also runs the real upstream MicroPython interpreter as a separate user process.

## Website

The project website is published from `docs/` using GitHub Pages:
<https://asancheza.github.io/minik/>.
It includes a getting-started guide, architecture overview, command reference,
the complete syscall list, and an explicit current-feature/roadmap distinction.
Detailed implementation notes explain each subsystem and its source files:
<https://asancheza.github.io/minik/implementation.html>.
The static site has no JavaScript dependencies or external runtime requests;
Inter is bundled under the SIL Open Font License in `docs/Inter-LICENSE.txt`.

The [home benchmarks](https://asancheza.github.io/minik/#benchmarks) compare
measured image sizes and seven offline QEMU boots of Minik, Alpine virtual and
CorePure64 with one vCPU and 128 MiB each. KolibriOS is size-only; Menuet64's
diskette size is explicitly upstream-reported. Raw samples, image hashes and
console evidence are published in [the comparison JSON](docs/os-comparison.json).
[Reproduction and limitations](docs/performance.md#cross-os-image-and-boot-comparison)
distinguish assigned RAM from usage, serial latency from CPU speed, and the
separate Minik-only native CPU/I/O results. This is not a fastest/lightest claim.
Memory diagnostics and lowest successful tested RAM are visible on the home.
Shell-builtin echo and explicit external `/bin/echo` are measured separately;
normal child-wait optimization and the private O3 compiler experiment retain
their original before/after evidence.

To preview it locally:

```sh
python3 -m http.server 8000 --directory docs --bind 127.0.0.1
```

Open <http://127.0.0.1:8000/>. The site follows your system color scheme and
remembers an explicit light/dark choice. Recorded terminal excerpts are
read-only examples, not a browser-based kernel emulator.

## Run on your Mac

Requirement: a running Docker Desktop installation or equivalent Linux Docker
environment. From this directory:

```sh
make run
```

The default is **2 CPUs and 128 MiB**. `make run CPUS=1` is the fallback;
`make run CPUS=4` enables four CPUs without increasing memory.
`CPUS` also propagates through Docker and the test drivers.

The first run builds the toolchain image. Compilation happens in Docker;
QEMU emulates an x86_64 PC **inside the container**, including on ARM Macs.
Docker alone cannot boot a custom kernel.

```text
minik> help
minik> ls /bin
minik> ps
minik> mem
minik> ip
minik> ping
minik> nslookup google.com
minik> ping google.com 1
minik> python -c print(6 * 7)
minik> free
minik> arp
minik> mkdir /tmp/demo
minik> write /tmp/demo/note hello from minik
minik> cat /tmp/demo/note
minik> halt
```

`halt` shuts down the VM. `Ctrl-a x` exits QEMU. Alternatively, use `docker ps`
and `docker stop <minik-container-ID>` from another terminal. The guest only
has a virtual CD, RAM, and the image file `build/minik-data.img`; no physical
Mac disks are attached. The Docker project mount
is used for compilation and is not exposed to Minik's filesystem.

```sh
make build  # create build/minik.iso and ELF binaries under target/
make test   # exercise the operating system actually running in QEMU
make fmt    # format Rust sources inside Docker
```

Original debug-capable ELFs remain under
`target/x86_64-unknown-none/release/`. Before building the kernel, `make image`
uses the existing cross-toolchain `objcopy --strip-all` to stage production
copies, including MicroPython, in `$(OUT)/embedded/`. The kernel's
`MINIK_USER_DIR` points there. `EMBEDDED_USER_DIR` can override that staging
directory; alternate `OUT` builds get separate copies by default.
Every copy is checked for unchanged entry, loadable segment addresses,
file/memory sizes, permissions/alignment and complete loadable bytes. This keeps
host debug sections out of the guest's embedded executables without changing
program code, the ABI, the original debug artifacts, or the default 128 MiB RAM.
Guest `/bin` file lengths refer to these stripped copies.

Eleven separately installed native applications (`edit`, `calc`, `less`,
`sysmon`, `httpd`, `json`, `notes`, `mdview`, `2048`, `tetris`, `sudoku`)
are documented in [the optional application guide](apps/README.md).
They build with `make optional-apps` inside the toolchain and are not
automatically embedded in the ISO/kernel.

[MinikWM](docs/minikwm.md) adds an opt-in native framebuffer desktop as a
separate disk-only Rust ELF: real PS/2 pointer/keyboard, focus and movable
windows, photographic wallpaper, dark rounded chrome, Inter labels, an original
dock, working minimize/maximize controls and an independent F11 fullscreen toggle.
`/data/minikwm term` adds a bounded native graphical console running
the actual shell and children, with PS/2 input and ANSI/DSR rendering, including
native nano editing. `/data/minikwm browser` provides an own native graphical
HTTP(S) text browser with focused PS/2 URL entry, real links, back/reload and
scrolling. It is not Chromium, X11 or a POSIX PTY. Original serial boots remain unchanged.

The [corrected combined NORMAL2 qualification](user/editors/README.md#corrected-combined-normal2-qualification)
covers quiet startup, desktop controls and three core desktop lifecycles plus
native Nano/Vim/Kilo editing in one isolated 128 MiB guest. This is scoped
functional evidence, not universal web fidelity, host-audio or UTM acceptance.

[Native video](docs/media.md) adds a bounded MPEG-1 software player, trusted
local/HTTPS clip loading, and a clear MPEG-TS HLS VOD subset with measured
adaptive downloads. The optional `mediaprobe` provides genuine native display
and PS/2 proofs. Native MP2 audio uses bounded, PID-owned AC97 output;
DRM and TS/HLS audio remain unsupported. A separate opt-in
[`modern-media` backend](apps/media-modern/README.md) decodes a bounded
WebM VP9/Opus profile; it does not add YouTube or modern network streaming.
The reusable Music
player and optional terminal interface play twelve complete CC0 recordings.
Desktop Library supports bounded search, paging and official source/license
metadata; online streaming is not implemented.
Guest WAV proofs do not establish physical UTM/Mac speaker audibility.

Small **single-threaded static C programs** can use the project's own
freestanding `crt0`, headers and `libminikc.a`, translating a bounded
POSIX-style subset to the original Minik ABI. `make c-examples` builds a
streaming copy utility and a file/process/error test; they run from private
`/data` images, not embedded `/bin`. See [C compatibility](docs/c-compatibility.md)
for the build path, actual QEMU checks and deliberately unsupported features.

[Experimental Linux ABI](docs/linux.md) adds an explicit `linux PATH [ARG ...]`
launcher for freestanding static x86_64 Linux ELF programs. The guest kernel
provides a Linux startup stack and a small syscall subset, with no host bridge.
This does not yet run libc applications, Bash, Node/Bun or Claude Code.

[Experimental Mach-O execution](docs/macho.md) runs locally imported, unchanged
macOS `true`, `false`, `echo`, `pwd`, `dirname`, `basename`, `cat`, `head`, `cut`,
`comm` and `paste`,
using real Darwin syscalls and Minik-owned libc/libm compatibility code.
Use `make run-macos` on your Mac, then `/data/mac-cat`, `/data/mac-head`,
`/data/mac-cut -d : -f 1`, `/data/mac-paste -s -d , -` in pipelines,
or the other imported commands. No Apple binary or library is
downloaded or distributed. Native ELF execution is unchanged.
This remains a bounded x86_64 command-line subset, not macOS or Notes:
general dyld, Objective-C/Foundation/AppKit, ARM64 translation and bundles
are not implemented. `make run-darwin` retains the freestanding demos.

## Initial architecture

[Native USB foundation](docs/usb.md) adds opt-in QEMU `qemu-xhci` boot
enumeration and the `usb` command. Actual device/configuration descriptors are
read in the guest; the controller stops and DMA is released before user startup.
This is not yet Wi-Fi, Bluetooth, USB HID input or physical USB support.

```text
Virtual firmware -> Limine -> Rust kernel (ring 0)
                                  |
                             int 0x80 ABI
                                  |
                          /bin/init (PID 1)
                                  |
                              /bin/sh
                                  |
                      /bin/ls, /bin/cat, ...
```

| Component | Implementation |
|---|---|
| Boot | Limine v8.7.0 pinned to a commit; 64-bit kernel entry |
| Physical memory | 4 KiB page bitmap initialized from the boot memory map; 512 MiB ceiling |
| Virtual memory | Per-process page tables and bounded anonymous demand-paged regions; dynamic charged frame ownership; supervisor-only kernel, W^X/NX |
| Processes | Up to 16 slots; static ELF64, ring 3, private stacks, `spawn`, `wait`, `exit`, reparenting, and page reclamation |
| Scheduling | 1/2/4 CPUs, per-CPU 100 Hz local APIC preemption and exclusive task ownership; parallel user mode and bounded gate-protected kernel steps |
| Native threads | 32 tasks globally, shared process memory/heap/descriptors/sockets, independent guarded stacks, join, sleep, futexes and Rust mutexes |
| Exceptions | User faults terminate that process; kernel faults print a panic |
| Filesystem | Ephemeral RAMFS (64 nodes, 4 KiB mutable files), MinikFS v3/v4 (32 nodes, 2 MiB/file), and opt-in v5 with disk-resident inodes and allocated blocks; numeric ownership/modes, 47-byte names, 128-byte paths, inherited cwd, RAMFS/v4/v5 unlink/rename; v4 undo and v5 bounded redo recovery; legacy v1/v2 supported |
| Identities and quotas | Process-owned UID/GID, inherited on spawn/shared by threads; 16 hierarchical groups with aggregate physical frame, task and CPU limits |
| Block device | Guest legacy virtio-blk PCI driver, ordered bounded DMA requests, deferred completion, device flush and fail-closed timeout |
| I/O | Owned cooperative syscall jobs; independent processes progress during network/disk waits; shared descriptor offsets, inheritance and blocking pipes |
| Console | Polled UART 16550 serial port; standard descriptors 0/1/2 |
| Network device | PCI RTL8139 with contiguous DMA buffers and polled RX/TX |
| Network protocols | Ethernet, ARP, IPv4, ICMP, UDP, bounded TCP client/server streams, and user-space DNS |
| User space | Custom `no_std` Rust runtime and commands, plus a freestanding upstream C MicroPython port; separate ELF executables |

There are no external Rust crate dependencies. Reused components are Rust/LLVM
and `core`, Limine, QEMU, image-building tools, and MicroPython v1.24.1 for Python.
The kernel, memory manager,
scheduler, ELF loader, RAMFS, and user-space programs are implemented here.

### Intentional limitations

- This is not Linux. An explicit experimental Linux x86_64 static ELF/ABI
  subset is available; general Linux binary compatibility is not.
- No USB class drivers/runtime hotplug, GPU acceleration, login/password database,
  or supplementary groups. USB support is bounded boot enumeration only.
  [Bounded native jails](docs/jails.md) are available, not full containers.
  `/bin`, `/etc`, and `/tmp` remain ephemeral; only `/data` persists.
- The filesystem has no hardlinks or symlinks. Unlink/rename work on RAMFS and
  explicit v4/v5 disks. Built-in executables remain
  embedded and read-only; native static ELF files can also run from `/data`.
  Mutable RAMFS and legacy v1/v2 files hold 4096 bytes; v3/v4 files hold 2 MiB.
  V5 instead shares its allocated block capacity among files.
- The shell supports ASCII lines up to 256 bytes, foreground execution, and
  absolute paths, bounded pipelines, and redirections described below.
  There is no `cd`, expansion, shell unquoting, or job control.
- `exit` closes the shell; `init` starts a new one. `Ctrl-C` cancels input,
  not a running process.
- Timer preemption applies to user mode, not individual kernel steps. The
  fair kernel gate protects bounded syscall-job polls, scheduling and drivers;
  network/disk waits yield to independent user and kernel work, even on one
  CPU. One syscall per process is active at a time; sibling syscalls queue.
  Disk transactions and shared descriptor offsets retain explicit FIFO
  ownership. Exit/fault inhibits sibling returns immediately, then drains
  pending owned I/O before teardown. Local APIC timers/IPIs are enabled;
  devices remain polled. Eager [x87/SSE2 context isolation](docs/fpu.md)
  supports native numerical code. There is no AVX state support, preemptible
  kernel, NUMA awareness or CPU hotplug. See [the ownership and validation
  contracts](docs/io-concurrency.md).
- User pages are allocated on request and reclaimed on process exit. There
  is no general-purpose Rust user allocator, `fork`, `exec`, or kernel heap yet.
  MicroPython has its own bounded 256 KiB garbage-collected heap.
- This is an educational prototype, not a sandbox for untrusted code or an
  operating system ready to boot on physical hardware.

## Persistent storage

Opt-in MinikFS v4 adds atomic unlink/rename and bounded undo recovery; RAMFS
supports the same namespace operations and processes have inherited cwd/relative
paths. See [filesystem API and recovery contract](docs/filesystem.md) for safe
separate-output migration, descriptor lifetimes and the additive ABI.

Opt-in **MinikFS v5** stores inodes on disk and allocates 4 KiB blocks carrying
3584-byte file extents as files grow. Its provisioning-time inode quota is
64..65536 (128 by default); a 64 MiB volume shares 58,652,160 payload bytes
among files. Files larger than 2 MiB and more than 32 linked nodes are supported.
Use `python3 tools/disk-image.py --format 5 NEW_IMAGE` for a new volume;
conversion requires a stopped clean source and a separate new output.
V5 redo recovery is atomic per bounded transaction, not per large write or
whole-file replacement. Existing v1-v4 images and normal v3 provisioning
remain unchanged; there is no automatic conversion.

`make run` preserves and attaches **`build/minik-data.img`**, an ordinary raw
virtual-disk image, across boots. When that path does not exist, the host
`tools/disk-image.py` tool exclusively creates a 67,111,936-byte (131,078-sector)
image with an explicit `MINIKNEW` provisioning marker. The **guest kernel**
initializes MinikFS only when that marker and the entire filesystem region's
remaining zero bytes match. A blank image is not a request to format.
Existing images are never overwritten by the provisioning tool; existing
symlinks/non-regular paths are rejected. No physical host device is attached.

```text
minik> disk
minik> mkdir /data/demo
minik> write /data/demo/note survives a VM reboot
minik> write /tmp/temporary disappears on reboot
minik> disk flush
minik> halt
```

Run `make run` again, then `cat /data/demo/note`: its bytes remain, while
`cat /tmp/temporary` reports not found. The existing file commands, explorer,
and Python script loader accept `/data` paths. Explicit `/data/PROGRAM` commands
load the actual disk bytes through normal spawn, including redirections and
pipelines; there is no embedded executable fallback by basename.

MinikFS is our own filesystem, not FAT/ext or a host directory proxy.
The default v3 format has 32 nodes including its root (31 usable files/directories),
47-byte UTF-8 component names, 128-byte absolute paths including `/data`, and
2 MiB per v3 file. Every node has a fixed extent; directories consume a
node too. There is no deletion, resize, journal, recovery tool, timestamps,
disk-space quotas. [Bounded native jails](docs/jails.md) restrict access to a
rooted tree. Numeric ownership and modes persist in v2/v3.
More image space does not raise these fixed limits. Full directories/filesystems return errors without modifying
existing files; existing files can still be replaced when all nodes are used.

Successful create/write calls are synchronous: write and flush a dirty
superblock, write and flush changed data and metadata, then write and flush
the clean superblock. `disk flush` explicitly flushes the device; `halt`
also flushes a mounted filesystem before reporting shutdown. Write/flush
failures report errors and disable the mount until reboot. Missing disks,
unknown/corrupt/unclean images, unsupported versions, or unavailable flush
support leave RAMFS boot usable, with `/data` reporting the failure, not an
empty successful filesystem. Invalid mounts never write the image.

**This is corruption detection, not crash recovery.** An interrupted commit
may leave the entire filesystem unmountable. Do not exit QEMU while a write
is in progress. A completed write survives QEMU exit without a guest halt,
subject to the host filesystem/storage honoring QEMU's flush. A failed
commit has an indeterminate outcome; no persistence is acknowledged.
Keep backups of valuable images while the VM is stopped. To start over,
move the old image to a backup name while stopped; the next `make run`
creates a new one. There is no implicit repair or automatic reformat.
Do not attach one writable image to concurrent guests.

`disk` exposes device sectors, mount/read-only state, used/total nodes,
file capacity, commit generation, and the last mount/I/O error.
ABI 80 (`STORAGE_INFO`) returns the integer-only `StorageInfo` record;
81 (`STORAGE_FLUSH`) reports completion or an error. Storage-specific errors
are -80 through -85; ABI 1–34 and 64–66 are unchanged. The versioned on-disk contract
and descriptor integration hooks are documented in
[implementation notes](docs/implementation.html#storage).

`make test` includes `tools/storage.py`: separate QEMU instances verify exact
4 KiB binary contents, nested directories, Python scripts, `/tmp` ephemerality,
acknowledged writes without halt, missing/read-only/full/invalid/corrupt disks,
and injected real block write/flush failures. Tests use private named disposable
images under `build/storage-test-*/`, never the default disk, and no external
network. The other test guests attach no disk. Storage transcripts are saved
to `build/storage-test.log`. `tools/disk-exec.py` additionally uses private
`build/disk-exec-*/` images for real Rust/C execution and reboot, larger exact
files, seek/partial-write/hole bounds, ELF rejection, W^X/NX faults, execute-only
permissions, inherited descriptors/credentials, quota rollback and exact
frame/task/process reclamation. It also checks v3 corrupt/full/read-only media,
data/metadata/flush failures, larger curl output, visible explorer truncation,
and v1/v2 upgrades. Its transcript is `build/disk-exec-test.log`.

### Legacy image safety

New provisioned images use **MinikFS v3**. Valid v1 images mount **read-only**,
with root:root ownership, directories 0755 and files 0644. The kernel announces
legacy mode; mutations (including chmod/chown and write-mode opens) return
`READ_ONLY`. Existing v2 images retain their original writable 4 KiB format.
Neither legacy version is silently rewritten or expanded.

With the guest **stopped**, create a separate upgraded copy:

```sh
python3 tools/upgrade-image.py build/minik-data.img build/minik-data-v3.img
```

The tool strictly validates clean v1/v2/v3 checksums/tree/extents, exclusively
creates a new output, flushes it, and retains the original byte-for-byte as
the backup. It never replaces an existing output or repairs malformed images.
Boot and verify the copy before choosing it as your normal disk. To use it
with the existing run target: `make run DISK=build/minik-data-v3.img`.
Node IDs, names, file contents and v2/v3 credentials/modes survive conversion;
v1 receives the defaults above. `--format 2` retains explicit v1-to-v2 copying
for compatibility. No repair, replacement, or automatic migration occurs.

### Provision and run native executables

Stop the VM before host-side copying. After `make build`, the following commands
use the existing Docker toolchain (default image `minik-dev`; substitute your
already-built image name if different):

```sh
docker run --rm --network none -v "$PWD:/work" minik-dev make disk-examples
docker run --rm --network none -v "$PWD:/work" minik-dev \
  python3 tools/upgrade-image.py build/minik-data.img build/minik-programs.img \
  --add /data/bin/cat=build/disk-examples/cat \
  --add /data/bin/hello-c=build/disk-examples/hello-c
make run DISK=build/minik-programs.img
```

The source must be a clean initialized image: for a new disk, boot it once and
`halt` before copying. The output must not exist. `--add` creates missing
directories and new files (root:root, 0755), rejects existing destination names,
and never changes the source. It can copy/upgrade a v3 volume too. Check the
new image before selecting it as your normal disk; retain the old image.

```text
minik> /data/bin/hello-c
disk-C: native static ELF
minik> /data/bin/cat /etc/motd
Welcome to Minik: our own Rust kernel and user programs.
minik> halt
```

Both programs run again after a new VM boot without rebuilding the kernel or
adding `/bin` nodes. `make disk-examples` strips separate Rust copies with the
x86_64 cross tool, preserving original debug artifacts, and builds the tiny
freestanding `user/examples/disk-hello.c`. Measured `cat`: 1,413,832-byte debug
ELF, 21,328-byte provisioned copy; C demo: 13,064 bytes (sizes may vary by build).
This C demo calls Minik's native ABI, not Linux or libc; a C/POSIX runtime is
still future work.

Normal descriptor/Python binary reads and writes can also copy executable
bytes into `/data`; `control chmod 755 /data/PROGRAM` then enables execution.
Bare commands still resolve only in `/bin`; use the absolute disk path.
Ancestor search and file execute bits apply, including nonroot execute-only
programs. Loading streams headers/segments through at most 4 KiB buffers,
enforcing static ELF64 x86_64 ET_EXEC, bounds, W^X, executable entry and NX data.
There is no dynamic linker, relocation, Linux startup stack, fork or exec.
Process/group page limits still apply even to a valid file that fits on disk.
The kernel keeps legacy v1/v2's 133,632-byte cache for compatibility but v3 uses
only its first 3,072 bytes as metadata, never a 32-by-2-MiB resident file array.
Mount reads/checks only used file bytes; append checksums are incremental,
while overwrites rescan the affected file. Block operations remain synchronous.

ABI **112 FILE_LIMIT(path_ptr, path_len)** returns backend byte capacity, or an
error. It accepts a file or a not-yet-created child of an existing directory.
`FileStat` remains 40 bytes. Descriptor calls still transfer at most 4096 bytes;
legacy READ_FILE/WRITE_FILE remain bounded prefix-read/replace helpers, not
large-file interfaces. Seek uses backend capacity (or embedded executable size).
V3 metadata/checksum layout and crash semantics are in the implementation notes.

## Numeric identities, permissions and resource groups

Boot starts UID/GID 0 in unlimited root group **1**. Credentials belong to the
process, are inherited by spawn, and are shared immediately by every native
thread. IDs are unsigned 32-bit integers, not names or login accounts. UID 0
can set either ID; after dropping to a nonzero UID, only an unchanged pair is
accepted. Overflow IDs and modes outside 0000–0777 are rejected, not truncated.
There are no saved IDs, set-ID bits, ACLs, umask, or supplementary groups.

DAC selects owner, primary group, then other bits, without fallback between
classes. Search (execute) is checked on every ancestor directory. Listing
requires read+search, creating requires parent write+search, path reads/writes
require the respective file bit, and spawn requires execute on its selected
executable. Open checks all requested access before truncate/append; compatibility
file APIs use the same policy. New files/directories belong to their creator
with modes 0644/0755. `/tmp` is 0777 without sticky-bit semantics; `/data` starts
0755. UID 0 explicitly bypasses DAC, except file execution still requires some
execute bit. Built-in executable bytes remain immutable even to root.
Owners or root may chmod; only root may chown, change resource membership/limits,
create/remove groups, halt, or globally flush storage.

An already-open descriptor is a capability: chmod/chown or credential drops
do not revoke its checked read/write flags, shared offset, or inheritance.
`fstat` reports current metadata through that capability. Pipes/consoles are
not filesystem nodes and return `INVALID` from fstat. [Jail entry](docs/jails.md)
closes all inherited descriptors and installs fresh console stdio; permissions
alone are **not a jail**.

```text
minik> control id
minik> mkdir /data/private
minik> write /data/private/note owner-only
minik> control chown 1001 77 /data/private
minik> control chown 1001 77 /data/private/note
minik> control chmod 700 /data/private
minik> control chmod 600 /data/private/note
minik> control stat /data/private/note
minik> control run 1001 77 0 cat /data/private/note
minik> control run 1002 77 0 cat /data/private/note
minik> control create 1
```

Use the returned group handle (for example **2** on a fresh boot):

```text
minik> control limit 2 400 4 20
minik> control run 1001 77 2 python -c print(6 * 7)
minik> control group 2
minik> control create 2
minik> control remove 3
minik> control remove 2
minik> probe groups
minik> probe groups-cpu
```

`control` alone lists all subcommands, including `attach PID GROUP` (PID 0
means self). `run UID GID GROUP COMMAND` attaches before dropping credentials
and spawning; its waiting wrapper also consumes a process/task allocation.
Group 0 in `run` means keep membership; `group 0` queries the caller's group.
Group IDs are monotonically allocated handles, never recycled, even when a
slot is reused. There are 16 slots including root. Empty leaf groups are
explicitly removed; live processes or children prevent removal. Creation,
reassignment and limit changes cannot bypass ancestor caps, and failures
leave membership/counters unchanged. Lowering page/task limits below current
usage returns `QUOTA`. Only an administrator can rearrange this policy.

Limits are **physical 4 KiB pages, tasks, CPU milliseconds per fixed 100 ms
period**. Zero means unlimited for that dimension, including root defaults.
CPU values above 100 are invalid. Every ancestor receives aggregate charges.
Memory counts address-space-owned frames once: ELF/data/heap/main and worker
user stacks, page tables and dynamically allocated ownership metadata, not a second full process per thread. Allocation
charges before taking frames and rolls back partial mappings/task reservations
on failure. Worker stacks/empty tables release after switching; unjoined worker
zombies retain task quota. Process leader slots, pages and membership remain
charged until wait/orphan reaping. Exits/faults release shared resources once.
Fixed kernel/global storage, per-task static kernel stacks, network/block DMA,
RAMFS contents and device buffers are **not quota-accounted process memory**;
their existing fixed bounds remain. Disk usage is not a group page quota.
The existing 128 MiB VM, default 512 owned frames/process, original eager
1–64 pages/allocation and 64 KiB user stacks remain. Privileged callers can
explicitly authorize a larger process ceiling, up to 8192 frames, for
[bounded demand-paged regions](docs/memory.md); group limits still apply.

CPU uses calibrated TSC dispatch intervals with microsecond accumulation, so
many short syscalls do not discard sub-millisecond usage. User execution and
nonpreemptible syscall time are charged per CPU; gate-wait/scheduler/idle time
is excluded. Parallel siblings' CPU milliseconds add, rather than sharing a
single timestamp. Reassignment snapshots all CPUs before changing membership.
All ancestors must have budget before a ready task runs. Periods replenish
against the monotonic clock even when idle. **This is not hard real-time**:
user loops may overrun by roughly one 10 ms timer tick per active CPU;
synchronous kernel network/block calls can overrun longer and delay every group. Budgets have
1 ms configuration units, not 1 ms preemption. Total CPU is reported rounded
down to milliseconds and current-period use rounded up; CPU time remains
historical in a group after migration, rather than migrating/resetting budgets.

ABI **128–138** adds identity/set-identity, stat/fstat/chmod/chown and group
create/remove/limit/attach/info. All existing layouts stay unchanged.
`user/src/control.rs` exposes small typed native wrappers; `Identity`,
`FileStat`, `GroupLimits`, `GroupInfo` live in the shared ABI crate.
Errors -140/-141/-142/-143 are permission/quota/stale-or-missing-group/group-table-full.
`tools/groups.py` exercises actual guest privilege/path/FD enforcement, exact
shared page deltas, ancestor and sibling aggregate caps, failed move/allocation
rollback, zombie/fault/wait reclamation, stale handles and no-syscall CPU throttling
with a progressing sibling and bounded idle wake. Repeated free-page baselines
and separate-boot storage permissions are tested, not inferred from constants.
Jails and a static-C POSIX runtime remain separate future work.

## SMP foundation

`probe smp` checks actual hardware CPU IDs from user mode, not merely AP boot
messages. `python3 tools/smp.py` in the toolchain runs 1/2/4 CPUs at 128 MiB,
including sparse LAPIC IDs, local preemption, IPIs, concurrent teardown/reuse,
mapping revocation and exact resource baselines. It also runs the existing
thread/mutex/futex/join exercise and checks unsupported-topology diagnostics.

The existing 62 syscall numbers/layouts and native ABI 1 are unchanged;
**67 CPU_INFO** and **68 CPU_CURRENT** are additive diagnostics. `FileStat`
remains 40 bytes. [Bounded jails](docs/jails.md) add IDs 160-161;
IDs 162-191 remain reserved.
[SMP contracts and limitations](docs/smp.md) document CPU ownership, entry/
iret windows, rendezvous, reclamation, accounting and the still-global I/O gate.
NUMA-aware placement/allocation is not implemented.

## Native threads and timer scheduling

Run `probe threads` in the guest for a working native concurrency exercise:
syscall-free CPU loops, shared heap/data, independent stacks, contended counters,
blocking pipes, join, sleep, error bounds and repeated cleanup checks. It reuses
the existing executable rather than consuming another RAMFS node.

The kernel has **16 process slots and 32 task slots** (including main tasks).
A process owns one address space and its default 512-frame quota, heap cursor, descriptors,
socket handles, arguments and children. Tasks share these resources without copying
or charging shared pages again. Each has an independent general-register context,
32 KiB kernel stack, and 64 KiB user stack. Worker stacks occupy reserved slots
starting at `0x60000000`, separated by unmapped 64 KiB gaps; callers cannot supply
arbitrary stacks/register contexts. Entries and return trampolines must be mapped,
user-accessible executable addresses. Stack pages are writable and NX.

Each CPU has its own GDT/TSS and a local APIC timer at approximately 100 Hz.
The legacy PIC stays masked; PIT channel 2 calibrates the shared TSC clock.
User RFLAGS enables IF; interrupt gates disable it throughout kernel execution.
A fair global ticket gate protects allocator, descriptor and driver globals
across CPUs. Timers/IPIs received in kernel idle are acknowledged without
overwriting user contexts. Idle releases the gate and uses `sti; hlt; cli`;
wakeup IPIs and local timers restart scheduling. Sleep deadlines use
monotonic milliseconds; wakeups can be late by a timer tick, runnable-task load,
or synchronous kernel calls, and are not real-time guarantees.

```rust
use minik_user::thread::{Mutex, Thread, sleep_ms};
static COUNTER: Mutex<u64> = Mutex::new(0);

extern "C" fn worker(n: usize) -> i64 {
    for _ in 0..n {
        *COUNTER.lock().unwrap() += 1;
        sleep_ms(1).unwrap();
    }
    37
}
// Inside a native command:
// let child = Thread::spawn(worker, 20).unwrap();
// assert_eq!(child.join().unwrap(), 37);
// assert_eq!(*COUNTER.lock().unwrap(), 20);
```

`user/src/thread.rs` exposes `Thread::spawn`, `id`, consuming `join` (signed
64-bit return values), `thread::exit`, `sleep_ms`, `futex_wait`, `futex_wake`,
and `Mutex<T>` with RAII guards. Sleep accepts 0 (yield) through 60,000 ms.
Futex wait atomically compares an aligned, writable process-local `AtomicU32`
and blocks only if equal, closing the compare/sleep lost-wakeup race. A mismatch
returns `WOULD_BLOCK`; timeout 1-60,000 ms returns `TIMED_OUT`; zero waits
indefinitely. Wake releases at most 32 matching waiters in the same process;
callers must recheck their condition. Mutex uses acquire/release atomics and
futex waits/wakes, not syscall-spinning.

Only one task can claim a thread join or child-process wait (`BUSY`, -42).
Joining a foreign/stale TID gives `NO_TASK` (-40); self, main-task and cyclic
thread joins give `DEADLOCK` (-41). Join has no timeout. General application
deadlocks (locks, futex protocols or mixed dependency chains) are not detected.
A finished worker's stack and empty page tables are freed after switching;
its task slot and result remain until joined. Dropping a `Thread` handle does
not detach/reap it; process exit cleans it up. There is no cancellation,
robust-mutex recovery or unwinding.

`EXIT`, user panic and **any user fault** terminate the whole process, including
workers, and release shared resources once. `THREAD_EXIT` (also used on worker
function return) ends only that task. Main-task `THREAD_EXIT` lets workers
continue with the process resources; the last live task's exit ends the process
with status zero. Normal process exit preserves the existing low-eight-bit exit
status; faults report 128 + exception vector. PID 1 exiting remains fatal.
Threads share a trust boundary: memory safety still requires normal Rust
synchronization and unsafe-pointer discipline. Raw shared-fd close/reuse affects
blocked retries too; coordinate descriptor lifetime in user space.

General registers and x87/SSE2 state are supported: no AVX, per-thread FS/GS/TLS,
POSIX/pthreads ABI or Linux binary compatibility. Native threads do not
enable MicroPython `_thread`. The native HTTPS bridge has one C arena/context
per process: concurrent session ownership is explicitly rejected with `BUSY`
before accessing C state; sequential reuse remains supported. HTTP response
allocations remain independent, bounded and process-lifetime allocations.

`tools/threads.py` exercises these cases in the actual 128 MiB QEMU guest,
including invalid entries/pointers, stack guards/NX, task/memory exhaustion
rollback and repeated equal free-page baselines. `make check` runs it alongside
the existing smoke/network/Python/commands/I/O/TLS/storage/server/group suites,
disconnected from external networks. Synchronous block commits, like network
calls, run with IRQs disabled and can delay task scheduling.

## Networking

The additional native `dig`, `nc`, `ssh`, `ss`, `telnet`, `traceroute`,
`ifconfig` and `route`
are built as disk-only executables, preserving the existing RAMFS budget.
See [native network tools](user/NETWORK.md) for private-disk installation,
protocol support and limits. The embedded `curl` also supports HEAD, methods,
literal request bodies, checked custom headers and end-to-end deadlines.
`ip addr/link/route/neigh`, `ifconfig`, `route -n` and `arp -s/-d` configure
the real single-interface IPv4 stack, including longest-prefix routing and
permanent neighbors. This is a bounded native subset, not Linux's full
`iproute2`/net-tools suite; see the linked support and lifecycle rules.

The kernel drives the emulated RTL8139 itself. `ping` is a Minik user process
calling our kernel's IPv4/ICMP implementation, not a Linux command or a
forwarded host ping.

```text
minik> ip
minik> ping
minik> ping 10.0.2.2 4
minik> arp
minik> ping 10.0.2.15 1
minik> nslookup google.com
minik> ping google.com 1
```

`ip` shows the MAC address, IPv4 settings, and RX/TX/drop counters. `arp` lists
resolved neighbors. `ping [HOST] [COUNT]` defaults to four requests to the QEMU
gateway; the count must be between 1 and 100.

The static configuration matches QEMU user-mode networking:

Boot remains deliberately static for compatibility. `ip dhcp [MS]` explicitly
opts in to a real DHCP DISCOVER/OFFER/REQUEST/ACK exchange (default 5000 ms,
maximum 5000 ms total, retries every 500 ms). `ip renew [MS]` explicitly renews
a bound lease: unicast to the selected server before T2, broadcast rebinding
after T2. Renewal is manual; the displayed T1/T2/expiry values are absolute
monotonic milliseconds, not a background renewal service. `ip static` restores
the defaults below. Configuration requires UID 0 and no allocated sockets or
pending pings; competing jobs get `BUSY`, not rewritten endpoints. A committed
configuration clears ARP. No socket can be created during a transaction.

DHCP validates transaction/MAC/server, UDP length/checksum, option bounds and
duplicates, subnet/router/DNS, and lease/timer ordering. Unsupported overload,
relays, and incomplete offers are rejected. Failure reports an error and retains
the previous usable configuration, never silently switches to static. A renewal
NAK or expiry disables the address, clears ARP, and marks existing sockets
`NETWORK_DOWN` while retaining handles/endpoints for diagnostics and cleanup.
Close all sockets before reconfiguration. Missing NIC is an explicit error.
Native process kill cancels pending DHCP without publishing a late reply or
changing the previous configuration/lease error; transaction cleanup releases
the configuration guard before the killed process is reaped.

`ip sockets` enumerates only the calling process's real sockets; `ip sockets
--all` requires UID 0. Output includes owner/handle/protocol/endpoints,
connecting/connected/listening/closing/error state, queued receive bytes and
datagrams, unacknowledged bytes and socket error. Snapshots are per-call, not an
atomic multi-process listing. ABI 208 configures via `NetworkConfig`, 209 reads
`NetworkLease`, and 210 enumerates `SocketDiagnostic` (index, output, all=0/1).
Existing network ABI and record layouts are unchanged.

`tools/dhcp.py` runs the actual 128 MiB guest against QEMU user networking and
private localhost Ethernet fixtures: malformed/duplicate/truncated packets,
bad UDP checksums/lengths, no server/retries, NAK, manual renewal/T2 rebinding,
expiry with UDP/TCP sockets, configuration competition and independent-job
progress, ownership/pointer checks, and exact text/binary HTTP file output.
It saves `build/dhcp-*.pcap` and `build/dhcp-*.txt`; `make test` includes it.

| Setting | Value |
|---|---|
| Guest interface | `eth0`, RTL8139, MTU 1500 |
| Guest IPv4 | `10.0.2.15/24` |
| Netmask | `255.255.255.0` |
| Default gateway | `10.0.2.2` |
| Default DNS server | `10.0.2.3`, QEMU's DNS proxy |
| ARP cache | Eight entries, 60-second lifetime |
| Echo payload | 32 bytes |

QEMU answers the virtual gateway ping locally; this works even when the Docker
container has no external network. Pinging the guest's own address traverses
the local IPv4/ICMP stack without using the physical TX/RX rings.

`make run` uses Docker's bridge network so QEMU can route outbound traffic.
External ICMP replies depend on Docker, the host's networking permissions,
firewalls, and the destination; they are not guaranteed. No TAP device,
privileged container, host networking, or port forwarding is required.
To disconnect the container from external networks:

```sh
make run DOCKER_NETWORK=none
```

Build and test containers always use `--network none` after the toolchain
image has been built. The integration checks ping only QEMU's virtual
gateway and the guest itself, exercise TX-slot/RX-ring wraparound, and
independently verify captured ARP and IPv4/ICMP packets and their checksums
in `build/network-test.pcap`.

### DNS and sockets

The original six socket syscalls use IDs 20-25; listen/accept/local-address
use 96-98. TLS platform services use 64-66 and storage uses 80-81
(64 implemented syscalls, including CPU diagnostics 67-68, capacity query 112, advisory descriptor lock 113, identity/group calls 128-138, descriptor calls 26-34 and scheduler/thread
calls 48-54). Socket handles are
owned by a process, are not file descriptors, and are released on process exit
or fault. The Rust `Socket` wrapper abortively releases an unclosed socket on
drop; explicit `close()` performs the TCP FIN exchange with a one-second limit.

- UDP: bind, optional connect/peer filtering, send/receive, four queued
  datagrams per socket, maximum 1472-byte datagrams. A too-small or invalid
  receive buffer does not consume the datagram.
- TCP: client and accepted connections, three-way handshake, checksummed streams, 536-byte
  transmit segments (or the peer's smaller MSS), a 4096-byte receive window,
  stop-and-wait acknowledgements, retransmission every 400 ms, EOF, reset,
  and FIN handling. Native listen/accept uses the same stream machinery.
- DNS: user-space IPv4 A lookups, compressed names, CNAME chains up to eight
  hops, three UDP attempts, and TCP fallback for truncated responses.
  Responses are checked against the server, transaction ID, and question.
  The response limit is 4096 bytes; there is no cache, EDNS, AAAA or IDNA yet.

#### Native TCP servers

`tcp --listen PORT [COUNT]` binds the guest address and echoes each received
chunk until peer EOF, serving 1..100 connections sequentially (default one).
It waits at most five seconds for each accept/read/write. Existing
`tcp HOST PORT TEXT` client usage is unchanged. No additional executable
or RAMFS node is needed.

All UDP sockets, TCP clients, listeners, half-open children, queued established
children, and accepted streams share **16 fixed socket slots**. Backlog is
1..8, counting both half-open and established-but-unaccepted children.
Saturation refuses new handshakes with TCP reset; socket creation still returns
NO_MEMORY (-3) when the table is full. No per-packet kernel allocation occurs.
SYN/ACK retries occur every 400 ms with a three-second handshake deadline.
An established child not accepted within five seconds is reset and reclaimed.
Duplicate SYNs do not extend these deadlines or allocate more slots.

The added native ABI calls (RDI/RSI arguments, RAX result) are:

| ID | Call | Contract |
|---|---|---|
| 96 | SOCKET_LISTEN(handle, backlog) | TCP only, backlog 1..8, once per socket; existing bind selects a port, otherwise uses its ephemeral port |
| 97 | SOCKET_ACCEPT(listener, peer_out) | Nonblocking; returns a new PID-owned handle or WOULD_BLOCK (-11); writes the existing 8-byte SocketAddress |
| 98 | SOCKET_LOCAL(handle, local_out) | Writes the effective guest address and port using the existing SocketAddress; returns zero |

Both output pointers must be writable before any child can be handed out.
NOT_LISTENING (-101) distinguishes accepting on a non-listener. NO_SOCKETS
(-100) is the internal passive-admission exhaustion result; the remote caller
sees connection refusal. Invalid/backlog/address/state errors use INVALID (-1).
Sockets bind only `0.0.0.0` or `10.0.2.15`, with a nonzero port and zero reserved
bytes. Bind conflicts are per transport; an accepted stream retains its port
reservation even after listener closure, so rebinding waits for all streams
on that port to close. Handles are PID-owned, not inherited or TID-owned.
Hidden queued handles cannot be operated on by guessed handle values.

Rust provides `Socket::listen`, `try_accept`, `accept(timeout_ms)`, and
`local_address`. `try_accept` is one nonblocking syscall;
`accept(0)` is equivalent. Positive accept timeouts (up to 5000 ms) poll with
MONOTONIC_MS and yield in user space, allowing other processes to progress.
The existing connect/send/recv/close syscalls still synchronously poll for
bounded network waits; this is **not** fully asynchronous networking.
Polling at syscall/idle boundaries drives retries and cleanup.

Closing a listener immediately resets and frees only its half-open and queued
children. **Already accepted streams live independently** and retain their
PID owner until close, drop, exit, or fault. Listener exit/fault also reclaims
all process-owned streams. Accepted connections support the same bidirectional
data, peer MSS, FIN/EOF, reset, and receive-buffer validation as clients.
There is no production congestion control, TIME-WAIT, window scaling, SACK,
out-of-order queue, or zero-window persist probing; this is not a production
TCP stack or a TLS server.

QEMU does not expose a host port by default. To try the echo demo with an
already built ISO and QEMU on your host, add a loopback-only forward:

```sh
qemu-system-x86_64 -machine pc -cpu qemu64,+nx,+rdrand -rtc base=utc \
  -m 128M -smp 2 -display none -serial stdio -monitor none -no-reboot \
  -netdev user,id=net0,hostfwd=tcp:127.0.0.1:18080-10.0.2.15:8080 \
  -device rtl8139,netdev=net0 -cdrom build/minik.iso
```

In the guest run `tcp --listen 8080`, then connect from the same host with
`nc 127.0.0.1 18080` and send EOF when finished. With QEMU inside Docker,
the forward listens on the container's loopback, not the Mac's; connect from
inside that same container. Do not bind a public host interface or publish
Docker ports for this educational demo.

`tools/servers.py` runs actual QEMU localhost forwarding and raw Ethernet/TCP
fixtures through the RTL8139 with Docker `--network none`. It verifies host
SYN/accept/data in both directions/FIN, duplicate/retried SYN/ACK/data,
malformed headers/options/checksums, early data/FIN on the final handshake
ACK, backlog/table bounds, handshake/queue expiry, reset, listener/stream
lifetime, invalid pointers, foreign handles, repeated accepts, and exit/fault
reclamation. Captures are saved as `build/server-*.pcap`.

#### Client examples and shared network limits

```text
minik> nslookup google.com
minik> nslookup example.com 10.0.2.3 53
minik> ping google.com 1
minik> udp 10.0.2.2 9000 hello-from-minik
minik> tcp 10.0.2.2 9001 hello-from-minik
minik> netprobe
```

The UDP/TCP examples require your own host server listening on those ports.
`udp` prints one response; `tcp` sends text and reads until the peer closes its
send side. A server that keeps the stream open without sending more data will
produce a receive timeout. These are plain sockets, not TLS/HTTPS.

Current network limits: no automatic DHCP renewal, IPv6, fragmentation/reassembly, multicast,
or `127.0.0.1` interface. TCP deliberately has no congestion-control algorithm,
out-of-order receive queue, TIME-WAIT table, SACK, or window scaling; it is an
educational client/server stack, not a production TCP implementation. Zero-window
peers are waited for up to the operation's timeout, without persist probing.
Invalid destinations and buffers are rejected. Receive timeout zero is
nonblocking; timeouts above 5000 ms are rejected. ARP resolution has a separate
timeout from the following transport operation. DNS stream reads have
per-read timeouts rather than a single end-to-end resolution deadline.
Network I/O and retransmission timers are polled at syscalls; blocking network
calls temporarily block scheduling, even with user-mode preemption. A missing NIC is reported
without preventing the shell from running.

`make test` also runs deterministic UDP, TCP, and DNS fixture servers inside
the disposable, externally disconnected Docker container. It tests maximum
datagrams, queue bounds, invalid buffers, ownership/stale handles, socket
cleanup on exit, TCP segmentation/EOF/refusal, DNS aliases/truncation/malformed
replies, and default-resolver hostname ping. A delayed QEMU link forces actual
SYN retransmission. Captures in `build/transport-test.pcap` and
`build/retry-test.pcap` are independently checked for IPv4/UDP/TCP checksums.
The DNS test temporarily redirects only that test container's resolver to
its own local DNS fixture and restores the original file afterward.

### HTTP, verified HTTPS, and text browsing

These are small native Minik programs, not the upstream curl or a host proxy:

```text
minik> curl -i http://example.com/
minik> curl -o /tmp/page.html http://example.com/
minik> browse http://example.com/
minik> curl -i https://google.com/
minik> browse https://google.com/
minik> grep -ni example /tmp/page.html
```

`curl [-i] [-f] [-o /PATH] URL` sends an HTTP/1.1 GET with the correct Host header,
requests identity encoding, and supports Content-Length, chunked bodies with
trailers, or connection-close framing. It follows up to five HTTP redirects,
including relative locations. `-i` includes final response headers. `-o`
stores exact bytes in RAMFS or `/data` (including headers with `-i`), preflighting
the destination's backend capacity before opening/truncating it: 4096 bytes for
RAMFS/v1/v2, 2 MiB for v3. An oversized download does not overwrite the destination;
HTTP's smaller response budget still applies.

`--help`, `--include`, `--output` and `--fail` are also accepted, before or
after the URL. `-f`/`--fail` returns 22 on HTTP 4xx/5xx without touching the output
file; legacy behavior without `-f` still saves the error body and returns 22.
Output paths must be absolute and are checked before sending a request. Downloads
use the same verified HTTP/HTTPS path as browsing, without a second TLS engine.

Responses have a 4 KiB per-header-block limit and a 256 KiB decoded body limit,
with additional 512 KiB plaintext and 4096 receive-call budgets per connection.
Connect/send/receive each use three-second operation timeouts, not one
end-to-end deadline. Unsupported encodings, conflicting lengths, truncation,
invalid URLs, and capacity failures are reported. HTTP 4xx/5xx responses print
their body/status and exit with status 22.

`browse URL` opens an 80x24 ANSI terminal browser when both stdin and stdout
are consoles. Arrows or j/k select numbered links, Enter follows, Left/Backspace/b
returns, r reloads, and q/Ctrl-C exits. PgUp/PgDn (K/J) scroll pages; u/d
scroll individual lines. Selection reveals its link row; the footer shows its
destination (clipped for display only). Back refetches the page and restores its
selection/scroll; failed fetches leave the current document usable. Network
operations are blocking, so keys are processed after the request finishes.
Exiting on an HTTP error page returns status 22 and prints the HTTP status to
stderr; initial transport/parse errors return status 1 without entering the TUI.
`browse --dump URL` prints the complete wrapped text without interaction; this
is also automatic when either stdin or stdout is not a console, including pipes.
The interactive view stores at most 1024 lines, 64 selectable links and 16 back
entries; truncation is visible, and a full history refuses further navigation
until Back. HTTP buffers and document/history pages are allocated once and
reused. The HTTP body remains bounded to 256 KiB. URLs retain their full
supported destination (253-byte host, 768-byte path/query), even when clipped.
It skips head/script/style/comments, decodes common and ASCII numeric entities,
and resolves supported relative links against the final redirect URL. Unsupported
targets are marked unresolved and are not selectable. It is a text browser,
not a full browser: no CSS, JavaScript, images, forms, login, cookies, or DOM.
HTTP-to-HTTPS redirects work;
HTTPS-to-HTTP redirects are refused, including across redirect chains.
Console output escapes binary/control bytes rather than executing terminal
escape sequences. Saved files and redirected/piped output retain original bytes;
only console display gains escaping and a final newline.

## Descriptors, pipes, and redirection

```text
minik> echo hello > /tmp/note
minik> echo again >> /tmp/note
minik> wc < /tmp/note
minik> curl http://example.com/ | grep -ni example
minik> python -c print('hello world', 6 * 7) > /tmp/python
minik> cat /tmp/python | head -n 1
minik> cat /missing 2> /tmp/errors
```

Processes initially have stdin (0), stdout (1), and stderr (2). Each process has
16 descriptor slots; 128 shared open descriptions and 16 pipes exist globally.
Opening a file creates an independent offset; `dup2` and normal `spawn` share the
same reference-counted open description and offset. Exit and faults close every
descriptor. File writes support creation, truncation, append, and zero-filled
gaps; append selects the current file end on each write.

Pipes hold 1024 bytes. Reads/writes may be partial, with at most 4096 bytes per
syscall. Empty pipes with writers and full pipes with readers suspend only the
calling task, retrying after data, space, or endpoint closure becomes
available. Readers drain buffered bytes before EOF after the last writer closes;
writes with no readers return `BROKEN_PIPE` (no signals). The
scheduler can run other stages while one is blocked. Existing network syscalls
still poll synchronously and may temporarily delay all processes.

The shell accepts up to eight concurrent stages and four redirection actions
per stage, within the existing 256-byte ASCII line limit. Supported operators
are **whitespace-separated tokens**: `|`, `<`, `>`, `>>`, `2>`, `2>>`, `2>&1`,
and `1>&2`. Redirections must follow a stage's command/arguments, use unquoted
absolute paths without spaces, and are applied left to right after pipeline
wiring. `>` truncates before spawning, even if execution subsequently fails;
unlike `curl -o`, shell redirection does not preflight whole-output capacity.
Pipeline children receive only the selected descriptors 0/1/2; the parent closes
all unused pipe ends, waits for every started child in stage order, and reports
each nonzero status. Failed setup closes endpoints and reaps earlier stages.

Single/double quotes, backslash-protected bytes, and balanced `()[]{}` protect
operator-looking content from shell recognition; they are passed **unchanged**,
not removed or expanded. This preserves raw Python `-c` source and string quotes.
Standalone top-level operator tokens remain reserved, including inside `-c`;
put such Python statements inside `exec("...")` or parenthesized expressions.
No general shell argument quoting, escapes/unquoting, variables, globbing,
command substitution, `;`/`&&`/`||`, background jobs, or fork/exec is implemented.
The UART remains raw, without terminal line discipline or Ctrl-D EOF for generic
tools; use files/pipes for finite stdin. MicroPython's REPL still handles Ctrl-D.

ABI IDs 26-34 add `FD_OPEN`, `FD_READ`, `FD_WRITE`, `FD_CLOSE`, `FD_DUP2`,
`FD_PIPE`, `SPAWN_IO`, `FD_SEEK`, and `FD_CONSOLE`. IDs 1-25 and socket records
are unchanged. Legacy `WRITE` now targets fd 1 (and may return a partial write);
`READ_KEY` reads fd 0 nonblockingly, returning an error at EOF.
The Rust runtime loops for complete output and reports diagnostics on fd 2.
This is a Minik API, not a POSIX ABI or a PTY layer.

Desktop clients additionally use `FD_FLAGS` (280), `FD_POLL` (281),
`FD_COUNT` (295), and `THREAD_DETACH` (296). Nonblocking flags belong to the
shared open description. Poll reports actual pipe/file/console readiness,
hangup and invalid descriptors, with bounded arrays of at most `MAX_FDS`
records and monotonic timeouts; native socket IDs are not descriptors.
The `user::pty` module exposes only these descriptor operations, not PTYs.
Detached native tasks release their task slots and guarded stacks on completion.

Audio calls 267-271 expose PID-owned, administrator-only ICH AC97 output at
48 kHz stereo S16. Writes contain at most 2048 samples; no user DMA or MMIO
addresses are accepted. Pause, resume, volume, flush and drain report real
hardware state. Missing devices fail explicitly. The driver uses 33 kernel
DMA pages when present and retires ownership on exit or privilege loss.
CONTROL 270 operations 6/7 additionally set/get the Minik master level and
mute, restricted to an administrator holding the current root display lease,
without acquiring another process's stream. The default 1000/unmuted master
preserves old output; stream and master levels/mutes combine in the existing
AC97 codec and master state survives stream reopen. Unused arguments and
invalid packed values fail explicitly. The existing AudioStatus ABI and all
syscall numbers are unchanged; see `docs/media.md`.
`tools/app-runtime.py --iso PATH --cpus 2 --evidence NEW_DIRECTORY` verifies
descriptor semantics, 100 detached tasks, exact process-memory reclamation,
and nonzero captured PCM in the actual guest; repeat with `--cpus 4`.

## Verified HTTPS implementation

HTTPS runs **inside the ring-3 guest**, using Mbed TLS **3.6.8 LTS** pinned at
`82e69999f91126589a28b70dd75b69fbcabe2711`, not handwritten crypto, a host
proxy, or insecure curl options. It supports TLS 1.2 with ECDHE-RSA/ECDHE-ECDSA
and AES-GCM, SNI, HTTP/1.1 ALPN, mandatory chain/hostname/validity verification,
and authenticated TLS EOF. No TLS 1.3, client certificates, AIA fetching,
online revocation/OCSP, certificate pinning, session cache, or TLS server API.
SHA-1 is compiled only to parse legacy root signatures; the library's default
certificate policy still excludes SHA-1-signed leaf/intermediate certificates.
The 3.6 maintenance window ends **28 March 2027**; upgrade before then.

Public trust is Mozilla's CA bundle from certifi commit
`bf6a4859116b0cba96673893e394298bbe529b1f` (PEM SHA-256
`bb92c6ac31c92f4f553bffd6bf093db02c858c23e111b0b4df9bafa3fdbe00d1`).
The build converts the pinned PEM to immutable DER with no runtime downloads.
The upstream Apache-2.0-option Mbed TLS license, MPL-2.0 root notice, and
`user/tls/NOTICE` accompany the ISO and built user binaries. For updates,
review upstream security/root changes, update the exact Dockerfile pins and
notice, rebuild the toolchain and ISO, and rerun guest checks.

The kernel adds `UNIX_TIME` (64, UTC epoch seconds), `RANDOM_BYTES` (65,
RDI=checked writable pointer, RSI=1..256 bytes, returns byte count), and
`MONOTONIC_MS` (66). `UNAVAILABLE` (-23) reports missing platform services.
RTC reads require a stable, valid battery-backed QEMU PC CMOS date, century
register 0x32, and year 2000..2099. Set the virtual RTC to **UTC**. Hardware
`RDRAND` is CPUID-checked and retried at most ten times per word; there is no
time seed or fallback. Mbed TLS seeds its CTR-DRBG from this service. QEMU
uses `-cpu qemu64,+nx,+rdrand -rtc base=utc`; its TCG RDRAND implementation uses
the host's cryptographic random source. The hypervisor, CPU entropy source,
RTC configuration, and host remain trusted; there is no authenticated time
sync or defense against a malicious host. Missing entropy/time fails closed.

A fixed 512 KiB library arena is reused and erased per TLS connection; roots
are parsed without copying DER. The 256 KiB body uses a separate 64-page
allocation plus one header page. The default 512-owned-frame process limit, 64 KiB
stack, 64-page allocation limit, and 16 MiB heap range are **unchanged**.
TLS additionally limits each connection to 1 MiB transport bytes, 8192 I/O
callbacks, and 60 seconds measured by the monotonic clock (a blocking syscall
may add up to three seconds). Connect/DNS have their existing separate limits.
There is no full-command deadline across all redirects. Oversized responses
fail explicitly; nothing is silently truncated. Large modern pages may still
exceed these bounds, and Google is a text view, not a functional search UI.

`make check` adds `tools/tls.py`: real QEMU handshakes against disposable
local certificates, production-root rejection of the test CA, wrong host,
expired/future certificates, fragmented records, authenticated/abrupt EOF,
redirects, exact 256 KiB bodies, overflow, cleanup, and unavailable entropy/RTC.
It builds `build/tls-test.iso` with an isolated target/trust bundle, never
modifies `build/minik.iso`, and runs with Docker `--network none`.
For an optional actual public check, after building the ISO:

```sh
docker run --rm --network bridge -v "$PWD:/work" minik-dev python3 tools/tls-public.py
```

This separately exercises both guest `curl` and `browse` against
`https://google.com/` and saves `build/tls-public.log`/`.pcap`. Public
connectivity and returned content depend on Google, Docker, and host policy;
they are not prerequisites for deterministic checks.

## Text utilities and the visual explorer

```text
minik> wc -lwc /etc/motd
minik> head -n 5 /etc/motd
minik> tail -n 5 /etc/motd
minik> grep -ni minik /etc/motd
minik> free
minik> explore /tmp
minik> explore --processes
```

`wc` counts LF bytes, ASCII-whitespace-separated words, and bytes. `head` and
`tail` default to ten lines; `-n COUNT` or `-nCOUNT` accepts zero. `grep`
performs **literal**, not regex, matching; `-n` adds line numbers, `-i` ignores
ASCII case, `-v` selects nonmatching lines, and `--` ends options. Its statuses
are 0 for matches, 1 for none, and 2 for errors. These commands accept one
absolute file path, `-`, or omitted path for stdin. `cat`, `wc`, and `head`
stream without a whole-input size limit. `grep` rejects lines exceeding 4096
bytes (including LF); `tail` retains up to 4096 bytes of requested final lines
and errors rather than silently truncating that suffix. Displayed fragments gain
a final newline only on the console; pipes/files preserve exact bytes. `free` reports the
physical allocator's total/used/free KiB, not swap/cache or process RSS.

`explore [/PATH | --processes]` is our read-only ANSI TUI, not ncurses or
Ratatui. It uses the existing console, directory, file, process, and memory
syscalls: no additional ABI calls. It requires an ANSI terminal of at least
80 columns by 24 rows. Tab switches files/processes; arrows or j/k move;
Enter opens a directory or a bounded file preview; Backspace returns;
Page Up/Down scroll; r refreshes the directory/process snapshot; q or Ctrl-C
exits. It restores the cursor and alternate screen on normal/error returns.
Preview/control bytes are replaced by dots. No automatic refresh, terminal
size discovery, resize handling, file editing, or CPU-time accounting yet.
The host terminal renders ANSI; the separate [MinikWM](docs/minikwm.md)
framebuffer desktop also provides an opt-in native graphical terminal (`term`),
without claiming POSIX PTY compatibility.

## Native terminal games

```text
minik> snake
minik> mines
minik> connect4
```

These are three distinct original native Rust static ELF user programs in
`/bin/snake`, `/bin/mines`, and `/bin/connect4`, not aliases, host programs or
browser simulations. The old multiplexed command has been removed. Use an ANSI
console at least 80x24; there is no terminal-size discovery or resize handling.
Each command accepts `--help`. Arrows or WASD move in Snake/Minesweeper;
`r` restarts, and `q` or Ctrl-C exits and restores the
alternate screen and cursor. Non-console stdin/stdout is rejected with a
diagnostic on stderr and status 1, without emitting ANSI to a pipe or file.

Snake has a 24x14 board, food (`*`), a head (`@`), and body (`o`). Each food adds
one point and one segment; filling the board wins. Walls and self-collisions
end the round, except moving into the tail cell that leaves on that step.
Motion advances every 180 ms; `p` or Space pauses/resumes. Only the first legal
turn between steps is accepted, preventing queued reversal into the body.

Minesweeper (Buscaminas) has a 9x9 board and 10 mines. Enter or Space reveals;
`f` toggles a flag. The first unflagged reveal is always safe. `#` is hidden,
`F` is flagged, `.` is an empty revealed cell, and digits count neighboring
mines. Empty areas expand automatically without crossing flags. Revealing a
mine loses and displays all mines (`*`); revealing all 71 safe cells wins.
Flags are optional and do not themselves win the round.

Connect4 is for two local players sharing the terminal: player 1 is `X`, player
2 is `O`. Left/Right or A/D selects a column; Enter or Space drops a piece into
the lowest empty slot of a standard 7x6 board. Players alternate after each
successful drop. Full columns reject the move without consuming a turn.
Four consecutive pieces horizontally, vertically or on either diagonal win;
a full board without a winner is a draw. `r` resets the round to player 1.
There is no AI opponent or network play.

All three use fixed-capacity arrays, allocation-free restarts and sleeping
input polls. Snake uses monotonic timing. Snake/Minesweeper gameplay uses a
clock-seeded noncryptographic PRNG; no
scores, layouts or settings persist. `probe games` checks deterministic rules
and backward-compatible terminal decoding. `tools/games.py` drives all three actual
QEMU TUIs, verifies distinct static ELF images, and checks exact page/process/task
reclamation; it also runs in disconnected `make check`.
Games add no syscalls, assets or libraries. The three executable nodes replace
one, using 41 of the unchanged 64 RAMFS nodes at boot. The 20-file explorer test
uses an independently initialized private guest to avoid retaining unrelated
HTTP fixture files; its complete fixture uses 63 nodes.
The complete Python import fixture likewise uses its own private guest,
reaching 64/64 nodes without retaining unrelated earlier scripts.

## Layout

- `abi/`: syscall numbers, errors, and shared records.
- `kernel/src/boot.rs`: Limine requests.
- `kernel/src/arch.rs`: GDT, TSS, IDT, and ring-3 entry/exit.
- `kernel/src/memory.rs`: physical frames, paging, and validated buffer copies.
- `kernel/src/process.rs`: ELF loading, processes, scheduler, and syscalls.
- `kernel/src/fs.rs`: RAMFS and initial executables.
- `kernel/src/descriptor.rs`: descriptor tables, shared offsets, and bounded pipes.
- `kernel/src/io.rs`: shared x86 port I/O.
- `kernel/src/clock.rs`: PIT-calibrated TSC clock for polled deadlines.
- `kernel/src/rtl8139.rs`: PCI discovery, DMA, and Ethernet packet I/O.
- `kernel/src/net.rs`: ARP cache, IPv4, and ICMP.
- `kernel/src/socket.rs`: owned UDP sockets and bounded TCP client/server state.
- `user/src/lib.rs`: runtime, console, and syscall wrappers.
- `user/src/dns.rs`: user-space DNS queries, parsing, and TCP fallback.
- `user/src/http.rs`, `html.rs`: bounded HTTP framing, redirects, and HTML text.
- `user/src/{buffer,terminal,text}.rs`: bounded formatting, safe output, and file helpers.
- `user/src/games.rs`, `gameterminal.rs`, `bin/{snake,mines,connect4}.rs`:
  fixed-capacity game rules, shared terminal helpers, and distinct native views.
- `user/src/shell.rs`: raw-source-preserving pipeline parser and descriptor setup.
- `user/micropython/`: upstream MicroPython port configuration, entry point,
  syscall adapter, and license.
- `user/src/bin/`: `init`, `sh`, and standalone commands.
- `tools/smoke.py`: guest integration tests, including user faults and memory
  reclamation after repeated process execution.
- `tools/network.py`: deterministic transport/DNS fixtures and packet checks.
- `tools/servers.py`: native server checks, localhost hostfwd, and raw TCP wire fixtures.
- `tools/python-smoke.py`: real guest MicroPython, REPL, GC, and script checks.
- `tools/commands.py`: local HTTP/DNS fixtures, text utilities, and raw-key ANSI TUI checks.
- `tools/games.py`: three native game ELFs, rules, controls, restarts, and resource baselines.
- `tools/io.py`: real-guest descriptor, pipe, shell, binary-stream, and Python-file checks.

## Add a command

Create `user/src/bin/hello.rs`:

```rust
#![no_std]
#![no_main]
use minik_user as os;
os::entry!(main);

fn main() -> i32 {
    os::println!("Hello from a user process");
    0
}
```

Add `executable!("hello");` inside `init` in `kernel/src/fs.rs`, then run
`make run`. Cargo discovers the binary, and the kernel embeds it as `/bin/hello`.
The command runs in ring 3, not as a function inside the kernel.

`probe`, `fault`, `fault kernel`, and `fault nx` are diagnostic commands that
exercise syscall validation, invalid instructions, kernel-memory access, and
execution from NX pages. The shell should survive all of them.

## Python inside Minik

`python` runs **upstream MicroPython v1.24.1**, not a host Python subprocess or
a custom imitation. It is a static x86_64 ELF running in ring 3. The kernel
and existing commands remain Rust; the interpreter is explicitly reused C.

```text
minik> python -c print(6 * 7)
42
minik> python -c print([x*x for x in range(5)])
[0, 1, 4, 9, 16]
minik> write /tmp/demo.py import sys; print('RAMFS', sum(range(10)), sys.argv)
minik> python /tmp/demo.py hello world
minik> python
>>> 2 ** 100
1267650600228229401496703205376
```

In the REPL, Ctrl-D returns to the shell. Ctrl-C cancels input but does not
interrupt executing bytecode; an infinite loop requires restarting the VM.
There is no shell quoting: pass Python source directly after `-c`, without
wrapping the entire expression in outer quotes. Python string quotes inside
that source work normally.

Source modules and packages are real guest files, imported by upstream MicroPython:

```text
minik> write /tmp/calc.py def twice(value): return value*2
minik> mkdir /tmp/greeting
minik> write /tmp/greeting/__init__.py from .message import text
minik> write /tmp/greeting/message.py text='hello from a guest package'
minik> python -c import calc,greeting; print(greeting.text,calc.twice(21))
hello from a guest package 42
```

`sys.path` defaults to `['/tmp']`; an absolute script's directory comes first.
There is no current working directory: use absolute guest search paths, not `''`,
`.` or `..`. Nested/relative package imports, `__file__`, and the `sys.modules`
cache use upstream semantics. For a provisioned persistent disk, create
`/data/lib`, place source modules/packages there, and explicitly add it with
`import sys; sys.path.append('/data/lib')`. This is opt-in so diskless boots
do not hide storage failures behind a missing-module error. `/tmp` disappears
on reboot; `/data` persists. Interpreter state never persists between processes.

The port supports core Python features, arbitrary-size integers, `sys`, `gc`,
and `io`. It has a fixed 256 KiB GC heap. Floating point/complex arithmetic,
native emitters, frozen/native/`.mpy` modules, pip/PyPI, the full CPython standard
library, and Python socket/network modules are not enabled.
`open(path[, mode])` provides real guest text/binary file objects
with `r/w/a`, optional `+` and `b/t`, read/readinto/readline/readlines/iteration,
write, seek/tell, flush, close, and context managers. `sys.stdin/stdout/stderr`
use descriptors 0/1/2; files close on GC finalization or process exit as well.
There is no keyword-argument `open`, encoding/newline configuration, or `.buffer`
standard-stream attribute. RAMFS or `/data` scripts must be absolute paths,
within the backend file limit and interpreter heap/stack budgets; RAMFS/v1/v2
remain 4096 bytes while v3 permits larger source. Shell lines remain 256 ASCII bytes.
Scripts and imported source use a streaming reader through actual guest
descriptors, not a silently truncated source buffer or host import bridge.

See the [port implementation document](docs/micropython.md) for the exact
upstream commit, build/link process, syscall bridge, garbage-collection roots,
REPL/compiler flow, supported features, tests, and licensing.
The upstream MIT notice is retained in `user/micropython/LICENSE` and included
in the ISO as `/MICROPYTHON-LICENSE.txt`; retain it when distributing the ELF.

## Native packages

The built-in `pkg` installs optional native x86_64 Minik ABI 1 ELFs from the
public HTTPS repository at <https://alejandrosanchezacosta.com/minik/pkg/>.
It verifies the exact detached P-256/SHA-256 catalog signature against the pinned
publisher public key, then checks payload size, SHA-256, ELF compatibility and
disk readback before executable activation and an installed receipt.

```
pkg update
pkg search
pkg install calc
pkg upgrade calc
pkg remove calc
pkg list
pkg run calc 6 * 7
```

Mutations require uid 0 and writable storage. Legacy update/install still support
MinikFSv3; upgrades, removal and dependency transactions require explicitly
provisioned MinikFSv4, never an automatic migration. Packages live in
`/data/apps`; use `pkg run NAME [ARGS]` rather than expecting the shell to search
that directory. Limits are 16 packages, 256 KiB per artifact, and a 16 KiB strict
signed catalog. A generic nonblocking advisory `FD_LOCK(113)` coordinates package
processes and releases through final descriptor close/exit/fault. No unsigned
fallback, insecure mode or hooks are provided. Signed format-2 catalogs add bounded
exact-version dependencies; legacy format 1 remains accepted unchanged. V4 stages
verified payloads and uses a recoverable per-package intent/receipt protocol with
atomic namespace operations; `pkg recover` rolls forward offline after interruption.
Graphs are not atomic, and legacy v3 interrupted metadata writes can still require
offline inspection. See [the package guide](docs/packages.md)
for exact formats, bounds, recovery semantics, offline signing/publication,
third-party notices and disposable test trust. Private signing keys never belong
in Git or the public repository.

## License

Original Minik code and applications are available under the [MIT License](LICENSE).
Third-party components retain their own licenses and notices, including
[MicroPython](user/micropython/LICENSE), the dependencies listed in
[TLS-NOTICE](user/tls/NOTICE), and [Inter](docs/Inter-LICENSE.txt).
Redistributed images and packages must retain the applicable third-party notices.

## Next milestones

Numeric credentials/DAC, memory/task/CPU resource groups, and native executable
loading from persistent disk are implemented. [Bounded native jails](docs/jails.md)
add a rooted filesystem, non-root identity, sanitized descriptors, scoped
process views and a no-network policy. They are not production containers.

The initial compatibility target is a bounded POSIX subset for cross-compiled
static C programs, not a Linux binary ABI or full POSIX implementation.
IPv6 and fork/exec remain longer-term extensions.
