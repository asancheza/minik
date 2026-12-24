# Minik

An educational x86_64 operating system written in Rust: its own kernel,
user-mode processes, RAM filesystem, `init`, shell, and standalone commands.
It does not use the Linux kernel, libc, BusyBox, or an existing shell.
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
| Network protocols | Ethernet, ARP, IPv4, ICMP, UDP, bounded TCP client streams, and user-space DNS |
| User space | Custom `no_std` Rust runtime and commands, plus a freestanding upstream C MicroPython port; separate ELF executables |

There are no external Rust crate dependencies. Reused components are Rust/LLVM
and `core`, Limine, QEMU, image-building tools, and MicroPython v1.24.1 for Python.
The kernel, memory manager,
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
  is no general-purpose Rust user allocator, `fork`, `exec`, or kernel heap yet.
  MicroPython has its own bounded 256 KiB garbage-collected heap.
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
minik> nslookup google.com
minik> ping google.com 1
```

`ip` shows the MAC address, IPv4 settings, and RX/TX/drop counters. `arp` lists
resolved neighbors. `ping [HOST] [COUNT]` defaults to four requests to the QEMU
gateway; the count must be between 1 and 100.

The static configuration matches QEMU user-mode networking:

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

The six socket syscalls bring the ABI to **25 syscalls**. Socket handles are
owned by a process, are not file descriptors, and are released on process exit
or fault. The Rust `Socket` wrapper abortively releases an unclosed socket on
drop; explicit `close()` performs the TCP FIN exchange with a one-second limit.

- UDP: bind, optional connect/peer filtering, send/receive, four queued
  datagrams per socket, maximum 1472-byte datagrams. A too-small or invalid
  receive buffer does not consume the datagram.
- TCP: client connections, three-way handshake, checksummed streams, 536-byte
  transmit segments (or the peer's smaller MSS), a 4096-byte receive window,
  stop-and-wait acknowledgements, retransmission every 400 ms, EOF, reset,
  and FIN handling. There is no listen/accept server API yet.
- DNS: user-space IPv4 A lookups, compressed names, CNAME chains up to eight
  hops, three UDP attempts, and TCP fallback for truncated responses.
  Responses are checked against the server, transaction ID, and question.
  The response limit is 4096 bytes; there is no cache, EDNS, AAAA or IDNA yet.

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

Current network limits: no DHCP, IPv6, fragmentation/reassembly, multicast,
or `127.0.0.1` interface. TCP deliberately has no congestion-control algorithm,
out-of-order receive queue, TIME-WAIT table, SACK, or window scaling; it is an
educational client stack, not a production TCP implementation. Zero-window
peers are waited for up to the operation's timeout, without persist probing.
Invalid destinations and buffers are rejected. Receive timeout zero is
nonblocking; timeouts above 5000 ms are rejected. ARP resolution has a separate
timeout from the following transport operation. DNS stream reads have
per-read timeouts rather than a single end-to-end resolution deadline.
Network I/O and retransmission timers are polled at syscalls; blocking network
calls temporarily block the cooperative scheduler. A missing NIC is reported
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

### HTTP and text browsing

These are small native Minik programs, not the upstream curl or a host proxy:

```text
minik> curl -i http://example.com/
minik> curl -o /tmp/page.html http://example.com/
minik> browse http://example.com/
minik> grep -ni example /tmp/page.html
```

`curl [-i] [-o /PATH] URL` sends an HTTP/1.1 GET with the correct Host header,
requests identity encoding, and supports Content-Length, chunked bodies with
trailers, or connection-close framing. It follows up to five HTTP redirects,
including relative locations. `-i` includes final response headers. `-o`
stores exact bytes in RAMFS (including headers with `-i`), limited to 4096
bytes; an oversized download does not overwrite the destination.

Responses have a 4 KiB per-header-block limit and a 32 KiB decoded body limit,
with additional 96 KiB wire and 512 receive-call budgets per connection.
Connect/send/receive each use three-second operation timeouts, not one
end-to-end deadline. Unsupported encodings, conflicting lengths, truncation,
invalid URLs, and capacity failures are reported. HTTP 4xx/5xx responses print
their body/status and exit with status 22.

`browse URL` displays wrapped ASCII-oriented HTML text and link targets.
It skips head/script/style/comments, decodes common and ASCII numeric entities,
and resolves supported relative HTTP links. Unsupported targets are marked
unresolved. It is a noninteractive text viewer, not a full browser: no CSS,
JavaScript, images, forms, cookies, or DOM. Both commands reject HTTPS
explicitly because TLS is not available; redirects to HTTPS fail clearly.
Console output escapes binary/control bytes rather than executing terminal
escape sequences. Saved files retain their original bytes.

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
absolute file path, no stdin/pipes, and reject files larger than 4 KiB instead
of reporting counts for a silently truncated prefix. Displayed fragments gain
a final newline if needed; counts use original bytes. `free` reports the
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
The host terminal renders ANSI; Minik still has no framebuffer UI or PTYs.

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
- `kernel/src/socket.rs`: owned UDP sockets and bounded TCP client state.
- `user/src/lib.rs`: runtime, console, and syscall wrappers.
- `user/src/dns.rs`: user-space DNS queries, parsing, and TCP fallback.
- `user/src/http.rs`, `html.rs`: bounded HTTP framing, redirects, and HTML text.
- `user/src/{buffer,terminal,text}.rs`: bounded formatting, safe output, and file helpers.
- `user/micropython/`: upstream MicroPython port configuration, entry point,
  syscall adapter, and license.
- `user/src/bin/`: `init`, `sh`, and standalone commands.
- `tools/smoke.py`: guest integration tests, including user faults and memory
  reclamation after repeated process execution.
- `tools/network.py`: deterministic transport/DNS fixtures and packet checks.
- `tools/python-smoke.py`: real guest MicroPython, REPL, GC, and script checks.
- `tools/commands.py`: local HTTP/DNS fixtures, text utilities, and raw-key ANSI TUI checks.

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

The port supports core Python features, arbitrary-size integers, `sys`, and
`gc`. It has a fixed 256 KiB GC heap. Floating point/complex arithmetic,
native emitters, file streams/open, filesystem imports/packages, and Python
socket/network modules are not enabled. RAMFS scripts must be absolute paths
and at most 4096 bytes; shell command lines remain limited to 256 ASCII bytes.

See the [port implementation document](docs/micropython.md) for the exact
upstream commit, build/link process, syscall bridge, garbage-collection roots,
REPL/compiler flow, supported features, tests, and licensing.
The upstream MIT notice is retained in `user/micropython/LICENSE` and included
in the ISO as `/MICROPYTHON-LICENSE.txt`; retain it when distributing the ELF.

Natural next extensions: a timer and preemption, file and console descriptors,
a persistent filesystem on a virtual disk, DHCP and TCP server sockets, and loading
programs without recompiling the kernel.
