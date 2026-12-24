# Minik

An educational x86_64 operating system written in Rust: its own kernel,
user-mode processes, RAM filesystem, `init`, shell, and standalone commands.
It does not use the Linux kernel, libc, BusyBox, or an existing shell.

## Website

The project website is published from `docs/` using GitHub Pages:
<https://asancheza.github.io/minik/>.
It includes a getting-started guide, architecture overview, command reference,
the complete syscall list, and an explicit current-feature/roadmap distinction.
The static site has no JavaScript dependencies or external runtime requests;
Inter is bundled under the SIL Open Font License in `docs/Inter-LICENSE.txt`.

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
minik> arp
minik> mkdir /tmp/demo
minik> write /tmp/demo/note hello from minik
minik> cat /tmp/demo/note
minik> halt
```

`halt` shuts down the VM. `Ctrl-a x` exits QEMU. Alternatively, use `docker ps`
and `docker stop <minik-container-ID>` from another terminal. The guest only
has a virtual CD and RAM; no Mac disks are attached. The Docker project mount
is used for compilation and is not exposed to Minik's filesystem.

```sh
make build  # create build/minik.iso and ELF binaries under target/
make test   # exercise the operating system actually running in QEMU
make fmt    # format Rust sources inside Docker
```

## Initial architecture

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
| Virtual memory | Per-process page tables; supervisor-only kernel; NX user data and read-only code |
| Processes | Up to 16 slots; static ELF64, ring 3, private stacks, `spawn`, `wait`, `exit`, reparenting, and page reclamation |
| Scheduling | Cooperative round-robin at system calls; single CPU |
| Exceptions | User faults terminate that process; kernel faults print a panic |
| Filesystem | Hierarchical RAMFS, 64 nodes, 47-byte names, absolute paths up to 128 bytes, mutable files up to 4 KiB |
| Console | Polled UART 16550 serial port |
| Network device | PCI RTL8139 with contiguous DMA buffers and polled RX/TX |
| Network protocols | Ethernet, ARP, IPv4, ICMP echo requests/replies and basic ICMP error reporting |
| User space | Custom `no_std` runtime; init, shell, and commands are separate ELF executables |

There are no external Rust crate dependencies. Reused components are Rust/LLVM
and `core`, Limine, QEMU, and image-building tools. The kernel, memory manager,
scheduler, ELF loader, RAMFS, and user-space programs are implemented here.

### Intentional limitations

- This is not Linux and does not implement its binary format conventions or
  syscall ABI.
- No persistent disk, USB, graphics, file permissions, or multiple
  users. Files disappear on reboot.
- The filesystem has no descriptors, offsets, links, or deletion yet.
  Initial executables are embedded and read-only.
- The shell supports ASCII lines up to 256 bytes, foreground execution, and
  absolute paths. There is no `cd`, piping, redirection, or quoting.
- `exit` closes the shell; `init` starts a new one. `Ctrl-C` cancels input,
  not a running process.
- Scheduling is cooperative: a program that never makes a syscall can
  monopolize the CPU. There is no timer/preemption, device IRQ handling,
  SIMD/FPU support, or multiprocessing; external interrupts are masked.
- User pages are allocated on request and reclaimed on process exit. There
  is no `malloc`, `fork`, `exec`, or general-purpose kernel heap yet.
- This is an educational prototype, not a sandbox for untrusted code or an
  operating system ready to boot on physical hardware.

## Networking

The kernel drives the emulated RTL8139 itself. `ping` is a Minik user process
calling our kernel's IPv4/ICMP implementation, not a Linux command or a
forwarded host ping.

```text
minik> ip
minik> ping
minik> ping 10.0.2.2 4
minik> arp
minik> ping 10.0.2.15 1
```

`ip` shows the MAC address, IPv4 settings, and RX/TX/drop counters. `arp` lists
resolved neighbors. `ping [IPv4] [COUNT]` defaults to four requests to the QEMU
gateway; the count must be between 1 and 100.

The static configuration matches QEMU user-mode networking:

| Setting | Value |
|---|---|
| Guest interface | `eth0`, RTL8139, MTU 1500 |
| Guest IPv4 | `10.0.2.15/24` |
| Netmask | `255.255.255.0` |
| Default gateway | `10.0.2.2` |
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

Current network limits: numeric IPv4 only; no DHCP, DNS, IPv6, TCP, UDP,
IP fragmentation/reassembly, multicast, or `127.0.0.1` interface. Invalid
destinations and buffers are rejected, and timeouts are reported explicitly.
ARP resolution and each echo reply have separate one-second timeouts in the
`ping` command. Network I/O is polled at syscalls; a ping syscall can block the
cooperative scheduler while waiting. A missing NIC is reported at boot and
by network commands without preventing the shell from running.

## Layout

- `abi/`: syscall numbers, errors, and shared records.
- `kernel/src/boot.rs`: Limine requests.
- `kernel/src/arch.rs`: GDT, TSS, IDT, and ring-3 entry/exit.
- `kernel/src/memory.rs`: physical frames, paging, and validated buffer copies.
- `kernel/src/process.rs`: ELF loading, processes, scheduler, and syscalls.
- `kernel/src/fs.rs`: RAMFS and initial executables.
- `kernel/src/io.rs`: shared x86 port I/O.
- `kernel/src/clock.rs`: PIT-calibrated TSC clock for polled deadlines.
- `kernel/src/rtl8139.rs`: PCI discovery, DMA, and Ethernet packet I/O.
- `kernel/src/net.rs`: ARP cache, IPv4, and ICMP.
- `user/src/lib.rs`: runtime, console, and syscall wrappers.
- `user/src/bin/`: `init`, `sh`, and standalone commands.
- `tools/smoke.py`: guest integration tests, including user faults and memory
  reclamation after repeated process execution.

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

Natural next extensions: a timer and preemption, file and console descriptors,
a persistent filesystem on a virtual disk, DHCP/DNS and TCP/UDP, and loading
programs without recompiling the kernel.
