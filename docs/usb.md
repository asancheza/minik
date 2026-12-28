# Native USB foundation for QEMU

MiniK now has an original, bounded xHCI **boot-time enumerator**, not a Wi-Fi,
Bluetooth or USB HID driver. It runs in the guest kernel and fetches actual
USB device/configuration descriptors through the emulated controller.
No host USB APIs or fabricated device inventory are used.

## Scope

Only QEMU's PCI `qemu-xhci` (`1b36:000d`, class `0c0330`) is supported, on bus
zero of the existing `pc` machine. Its documented 16-KiB, 64-bit MMIO BAR is
validated before mapping; no destructive BAR-size probe is performed.
One controller, at most 16 root ports, 32-byte contexts and no scratchpad
buffers are accepted. Other controllers, duplicate instances and unsupported
topologies fail explicitly. This is not physical-hardware certification.

The kernel initializes a command ring, event ring, device-context array,
event-ring segment table, input/output contexts and endpoint-zero transfer
ring. Eight boot-owned DMA pages are sufficient: only one device slot is
addressed at a time. Root ports are reset as needed; standard device and first
configuration descriptors are fetched with real Setup/Data/Status transfers.
Endpoint-zero packet sizes follow the reported USB speed. Descriptor lengths,
interface/endpoint counts, completion pointers/codes and deadlines are checked.
The producer rings deliberately reject exhaustion instead of wrapping an
unbounded workload. Each hardware wait has a one-second bound.

The controller is halted/reset, bus mastering disabled and all eight DMA pages
released **before user processes start**. If stopping fails, possibly active
DMA is quarantined, never reused. MMIO page tables remain boot-owned.
No new runtime I/O job, interrupt handler, user MMIO or enlarged quota is added.
The original serial/PS2 console, NIC and disk remain independent.

## Native command and ABI

Run `usb` to inspect the read-only **boot snapshot**. An absent controller or
failed initialization returns a real error and a nonzero command status.
Successful enumeration reports VID/PID, USB version/speed, device class and
the first interface's class/subclass/protocol, endpoint count and configuration
value. The reported configuration is a descriptor value, **not an applied
SET_CONFIGURATION**. No device is left configured or serviced.

`make run USB=1` adds an emulated xHCI controller, keyboard and mouse; `usb`
then reports their real boot descriptors. These USB devices do not provide
runtime input: the existing serial/PS2 paths remain in use. The default
`USB=0` adds no controller and allocates no USB DMA.

| Call | Arguments | Result |
|---|---|---|
| 304 `USB_CONTROLLER_INFO` | writable `UsbControllerInfo*`, 0, 0, 0 | 0 or native error |
| 305 `USB_DEVICE_INFO` | index, writable `UsbDeviceInfo*`, 0, 0 | 1 record, 0 end, or native error |

Records contain five and sixteen initialized 64-bit fields, respectively.
Indices must be below 16; reserved arguments and output memory are checked.
Both calls are denied inside native jails, like other global-device diagnostics.
Queries cannot rescan, reset or take ownership of hardware.

## Reproduce without physical adapters

Use an existing cached toolchain image and private output paths:

```sh
docker run --rm --pull=never --network none -e CARGO_BUILD_JOBS=2 \
  -e CARGO_TARGET_DIR=target/usb -v "$PWD:/work" minik-storage-dev \
  make -j2 image OUT=target/usb/x86_64-unknown-none/release \
    ISO=build/usb.iso ISO_ROOT=build/usb-iso \
    EMBEDDED_USER_DIR=target/usb/embedded \
    MICROPYTHON_BUILD=/work/build/usb-micropython
docker run --rm --pull=never --network none -v "$PWD:/work" minik-storage-dev \
  python3 tools/usb.py --iso build/usb.iso --cpus 1 2 4
```

The focused driver boots private diskless QEMU guests with no controller, an
empty controller, real `usb-kbd`/`usb-mouse`/`usb-net` descriptors, eight devices,
unsupported port counts, unsupported NEC controllers and duplicate controllers.
`usb-net` is enumerated, not configured as a network interface. The proof checks
native fields, ABI copy/argument bounds, jail denial, repeated resource baselines,
serial, network and threads.
Logs are `build/usb-CPUS-CASE.log`; every QEMU is stopped in `finally`.
Descriptor parsing can also be checked with:

```sh
rustc --edition 2021 --test kernel/src/usb_descriptor.rs -o /tmp/usb-descriptors
/tmp/usb-descriptors
```

The final private `build/usb.iso` passed all eight guest cases on 1, 2 and
4 CPUs (24 boots at 128 MiB), four descriptor parser tests and the existing
native smoke suite. Ordinary serial/network/thread checks and exact repeated
process-frame baselines passed. No physical adapter, live disk, Wi-Fi radio
or Bluetooth controller was used. Halt/reset failure quarantine is implemented
but was not hardware-fault-injected by this proof.

## What remains

There is no hotplug/rescan, downstream hub traversal, alternate-configuration
selection, class endpoint operation, HID input, USB storage, Wi-Fi, Bluetooth,
firmware loading, pairing or wireless scanning. USB enumeration is only their
foundation. Wi-Fi requires a supported chipset driver and association/security
stack; Bluetooth requires HCI transport and selected host protocols/profiles.
Physical USB passthrough also needs an available adapter and suitable QEMU host.
Docker on macOS does not automatically expose Mac USB devices to its Linux VM.

MiniK already accesses the host's network through virtual Ethernet, even when
the host uses Wi-Fi. That does not expose SSIDs or Bluetooth radios to the guest.

The implementation is original Rust based on standard xHCI/USB wire formats;
QEMU 7.2's `include/hw/usb/xhci.h` and `hw/usb/hcd-xhci.h` were consulted for
the emulated device's register-window bound and standard TRB/completion codes.
No QEMU driver code or third-party firmware is included.
