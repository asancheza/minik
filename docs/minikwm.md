# MinikWM native desktop v1

MinikWM is an opt-in, disk-only static Rust ELF using the native Minik ABI,
not Linux, X11, a browser or an embedded RAMFS program. The kernel obtains the
actual framebuffer from Limine. User space paints CPU-rendered RGB scanline
spans, three distinct windows, title bars, shadows and a software pointer.
Click focuses/raises a window; hold the left mouse button on its title bar
to drag it. Tab cycles focus, physical arrow keys move the focused window
by 12 pixels, and physical Escape exits to the **serial** shell.

The system and `/data` windows are **startup snapshots**, not live monitors
or an interactive file manager. Six filenames are shown, with a seventh
`(MORE ENTRIES)` line when applicable. Directory labels have a leading slash.
Case is preserved, long labels end in `...`, and unsupported/control characters
appear as `?` in the original ASCII bitmap font. Errors reading the directory
or system information abort visibly; there is no invented file listing.
The third window documents the actual controls.

There is **no graphical terminal, ANSI renderer, PTY, GUI application protocol,
Vim/nano GUI integration, GPU acceleration, USB input, Unicode font, clipboard,
window resizing or display-mode switching**. No signed package artifacts or
publisher keys are modified, and this executable is not in the existing signed
package catalog. File snapshots require mounted `/data`; the initial desktop
requires an actual mode of at least 640x480 and at most 16384 in either dimension.
An unsupported mode reports its real dimensions and fails, rather than inventing
or silently clipping the physical display. The last framebuffer remains visible
after exit/fault: the original console is serial, not a framebuffer console.

## Isolated build and native proof

Use the existing ARM-native `minik-storage-dev` image. From this checkout only:

```sh
docker run --rm --pull=never --network none \
  -e CARGO_BUILD_JOBS=2 -e CARGO_TARGET_DIR=target/minikwm \
  -v "$PWD:/work" minik-storage-dev sh -c '
    mkdir -p build/minikwm &&
    make -j2 image OUT=target/minikwm/x86_64-unknown-none/release \
      ISO=build/minikwm/minik.iso ISO_ROOT=build/minikwm/iso \
      EMBEDDED_USER_DIR=target/minikwm/embedded \
      MICROPYTHON_BUILD=/work/build/minikwm/micropython &&
    CARGO_TARGET_X86_64_UNKNOWN_NONE_RUSTFLAGS="-C link-arg=-Tuser/linker.ld -C relocation-model=static -C code-model=small -C no-redzone=yes" \
      cargo build --offline --release --target x86_64-unknown-none \
        -p minik-apps --bin minikwm --example display-probe &&
    python3 tools/minikwm.py --iso build/minikwm/minik.iso \
      --out target/minikwm/x86_64-unknown-none/release
  '
```

Keep the Cargo invocations sequential, even when Make and compilation use two
jobs. The proof exclusively creates `build/minikwm/native-*/blank.img`,
formats it in a real guest, and installs **stripped copies** into a second,
new `desktop.img` via the existing stopped-image utility. Neither debug ELF
originals nor any existing/default/user VM disk is touched. Only this checkout
is mounted into the container. Every proof QEMU is stopped in `finally`.

The resulting directory contains `serial.log`, `format.log`, `evidence.json`,
and `01-before`, `02-focus`, `03-drag` screenshots in both original QEMU PPM
and losslessly converted PNG. No browser or generated illustration is used.
The test verifies actual title-bar/cursor pixel colors, focus, exact drag
geometry and real QMP `input-send-event`/`send-key` delivery through QEMU's
i8042 PS/2 devices. In the default QEMU mode, the system window moves from
(30,64) to (130,124), the cursor moves from (640,400) to (150,136), and title
colors change from inactive to active.

It also tests invalid/overflowing spans, user/kernel/read-only copy addresses,
exclusive ownership across processes, non-root/jail denial, release/reacquire,
fault/exit/kill/identity/jail retirement, unchanged free-page baselines,
original serial commands, disk IRQ diagnostics and the original x87/SSE2
context-isolation probe. No process/page/task/stack/I/O budget is raised.
The emulator explicitly reports its existing FOP/FIP/FDP and unmasked SSE
exception limitations; those are not claimed as newly verified capabilities.

Focused host tests inside the same toolchain:

```sh
rustc --test kernel/src/display_format.rs -o /tmp/display-format && /tmp/display-format
rustc --test kernel/src/ps2_packet.rs -o /tmp/ps2-packet && /tmp/ps2-packet
cargo test --offline -p minik-apps --lib -p minik-abi
```

For existing serial/IRQ regressions select the private ISO explicitly:

```sh
MINIK_TEST_ISO=build/minikwm/minik.iso \
  EMBEDDED_USER_DIR=target/minikwm/embedded python3 tools/smoke.py
MINIK_TEST_ISO=build/minikwm/minik.iso python3 tools/device-irqs.py --cpus 2
```

## Viewing the actual guest interactively

After a successful proof, copy its stopped `desktop.img` to a **new disposable**
path, substituting the reported `native-*` directory. Do not copy/mount a running
VM disk and do not use `build/minik-data.img`. For example, inside the toolchain:

```sh
test ! -e build/minikwm/manual.img &&
  cp build/minikwm/native-REPLACE/desktop.img build/minikwm/manual.img
```

Launch a private guest with loopback-published VNC and serial shell:

```sh
docker run --rm --pull=never --network bridge -it \
  -p 127.0.0.1:5909:5900 -v "$PWD:/work" minik-storage-dev \
  qemu-system-x86_64 -machine pc -cpu qemu64,+nx,+rdrand \
    -m 128M -smp 2 -rtc base=utc -no-reboot -nic none \
    -vnc 0.0.0.0:0 -serial stdio -monitor none \
    -cdrom build/minikwm/minik.iso \
    -drive if=none,id=data,format=raw,file=build/minikwm/manual.img \
    -device virtio-blk-pci,drive=data,disable-modern=on \
    -device isa-debug-exit,iobase=0xf4,iosize=0x04
```

Connect a VNC viewer to `127.0.0.1:5909`; no authentication is provided by this
local disposable viewer endpoint, so keep the published bind on loopback.
At the serial `minik>` prompt run `/data/minikwm` as root. The physical keyboard
and pointer events from the QEMU viewer control the desktop; typing an ANSI
arrow escape sequence on the serial shell does not. Escape in the viewer exits
the WM; `halt` on serial shuts down this guest.

## Additive protocol v1

All records are `repr(C)`, initialized integer fields without padding. Calls
use existing `int 0x80` number/result RAX, first argument RDI; RSI/RDX/R10 must
be zero. Negative results are existing Minik errors. The four calls require
root **and** no jail. Ownership is a process PID lease, shared only with that
process's threads, never inherited by spawned processes.

| Number | Call | RDI / result |
|---|---|---|
| 245 | `DISPLAY_ACQUIRE` | Writable pointer to `DisplayInfo`; zero on success, `BUSY` if leased, `UNAVAILABLE` for absent/unsupported framebuffer or i8042 initialization failure |
| 246 | `DISPLAY_SPAN` | Readable pointer to `DisplaySpan`; zero on success |
| 247 | `DISPLAY_INPUT` | Writable pointer to `DisplayInput`; one for an event, zero for none |
| 248 | `DISPLAY_RELEASE` | Zero; releases lease, reports controller-restoration failure if any |

`DisplayInfo` contains eight u64 fields: actual width, height, pitch, bpp,
red/green/blue shifts and maximum span (1024 pixels). There is deliberately no
physical address or user device mapping. `DisplaySpan` contains four u64 fields:
x, y, count, pixels pointer; pixels are native-endian u32 values `0x00RRGGBB`,
independent of the hardware channel shifts. A span must be 1..1024 pixels,
fully within one physical scanline. Coordinates, addition, buffer pointers
and reserved arguments are checked; a complete bounded user copy precedes
device writes, so a failed copy produces no partially uploaded span.

`DisplayInput` is six 64-bit fields: kind, key, signed dx, signed dy, buttons,
cumulative errors. Kind 1 is raw translated PS/2 set-1 scan code (bit 8 extended,
bit 7 release); kind 2 is relative motion (positive y down) and three button
bits; kind 3 reports detected input loss and cancels any current drag.
ABI 249..254 remain unused; 235..244 are not used by display. Existing ABI
layouts, numbers, signed binaries and original security boundaries remain
unchanged. `user/src/display.rs` provides a safe lease/Drop wrapper.

## Mapping, input bounds and retirement

Bootstrap validates RGB memory model 1, exactly 32 bpp, three nonoverlapping
8-bit masks, aligned pitch at least width*4, nonzero geometry, checked arithmetic,
at most 64 MiB framebuffer bytes, physical alignment and containment in the
Limine framebuffer-reserved memory-map entry. The existing direct mapping is
walked in full and checked for present/writable/expected physical leaves
before modification. Its containing leaf mappings become supervisor-only
and NX, including any inherited huge leaf, while preserving Limine's cache
attributes; no absent mapping is
created, no read-only mapping made writable, no differently cached alias added,
and no MMIO frame charged to or retired as owned RAM. Publication precedes AP
startup and user address spaces. The MMIO mapping is permanent kernel state,
not a per-process allocation. Unsupported/missing modes leave serial boot
functional with an explicit diagnostic.

Each upload uses at most 4096 bytes of kernel/user scanline scratch, not a
full-framebuffer copy. The user WM redraws dirty rectangles and cursor regions;
it has no heap requirement. Under the existing global gate and exclusive task
lease, display calls neither await nor retain user pointers across scheduling.
Existing IRQ top halves, FPU hooks, IOAPIC routes, PIC masks and EOIs are not
modified. Baseline 128 MiB, 512 owned frames per process, 16 processes and
32 tasks are unchanged.

Input supports QEMU PC's i8042, translated set-1 keyboard and standard
three-byte relative PS/2 mouse. Acquisition saves the controller command byte,
enables clocks/translation, disables keyboard/mouse IRQ generation, and enables
mouse reports with acknowledged device commands. Input is genuinely polled,
not delivered by a new IRQ route: each call reads at most 64 hardware bytes,
the parser stores only three mouse bytes and bounded keyboard-prefix state,
the WM handles at most 32 events before repainting and sleeps 4 ms when done.
No new software event queue can grow without bound. Controller waits and
initialization drains are bounded and fail explicitly.

Parity/timeout flags, keyboard overrun bytes, packet sync errors and PS/2 mouse
overflow produce a loss event with a saturating error count. Hardware FIFO
losses not reported by the controller cannot be detected or reconstructed;
very fast input during a long repaint/CPU stall can be lost. Partial packets
are discarded on detected loss or lease retirement. No lossless-input or
hardware-portability guarantee is claimed.

Normal release, process exit, fault, native kill, jail entry and dropping root
identity all discard parser/ownership state, disable mouse reports, restore
the saved controller command byte and drain pending bytes. Cleanup failures
are logged/returned rather than hidden; lease state is still retired. Firmware
mouse settings are reset to standard defaults on acquisition, not restored as
an arbitrary previous mouse driver's session. There is no other PS/2 consumer
in the baseline kernel. This is intentionally separate from serial/PTY input.
