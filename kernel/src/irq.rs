//! Bounded PC INTx top half. Only port I/O and atomics are used after publication.
use core::{
    ptr,
    sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering::*},
};
use minik_abi::INVALID;

pub const FIRST: u64 = 48;
pub const NETWORK: usize = 0;
pub const DISK: usize = 1;
const RX_ERRORS: u16 = 0x52;
const NIC_MASK: u16 = 0xe07f;

static PORTS: [AtomicU16; 2] = [const { AtomicU16::new(0) }; 2];
static LINES: [AtomicU16; 2] = [const { AtomicU16::new(0) }; 2];
static STATUS: [AtomicU16; 2] = [const { AtomicU16::new(0) }; 2];
static GENERATIONS: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static HANDLED: [AtomicU64; 2] = [const { AtomicU64::new(0) }; 2];
static SPURIOUS: AtomicU64 = AtomicU64::new(0);
static EARLY: AtomicU64 = AtomicU64::new(0);
static HALT_WAKE: AtomicU64 = AtomicU64::new(0);
static EVIDENCE: [AtomicU16; 2] = [const { AtomicU16::new(0) }; 2];
static ENABLED: AtomicBool = AtomicBool::new(false);
static mut IOAPIC: *mut u32 = ptr::null_mut();
static mut PINS: u32 = 0;
static mut UNROUTABLE: u16 = 0;

unsafe fn firmware(address: u64, length: usize) -> &'static [u8] {
    assert!(address != 0 && address < 1 << 32 && length <= 65536);
    assert!(address + length as u64 <= 1 << 32);
    for page in (address & !4095..(address + length as u64).next_multiple_of(4096)).step_by(4096) {
        crate::memory::map_device(page);
    }
    core::slice::from_raw_parts(crate::memory::direct(address), length)
}

fn word(data: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(data[offset..offset + 4].try_into().unwrap())
}

unsafe fn table(address: u64) -> &'static [u8] {
    let length = word(firmware(address, 36), 4) as usize;
    assert!((36..=65536).contains(&length), "invalid ACPI table length");
    let bytes = firmware(address, length);
    assert_eq!(
        bytes.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)),
        0,
        "ACPI checksum"
    );
    bytes
}

unsafe fn read(register: u32) -> u32 {
    IOAPIC.write_volatile(register);
    IOAPIC.add(4).read_volatile()
}

unsafe fn write(register: u32, value: u32) {
    IOAPIC.write_volatile(register);
    IOAPIC.add(4).write_volatile(value);
    let readonly = if register >= 0x10 && register & 1 == 0 {
        (1 << 12) | (1 << 14)
    } else {
        0
    };
    assert_eq!(read(register) & !readonly, value, "IOAPIC write readback");
}

pub fn init() {
    unsafe {
        let rsdp = firmware(
            crate::boot::rsdp().expect("PC IRQ routing requires ACPI RSDP"),
            20,
        );
        assert_eq!(&rsdp[..8], b"RSD PTR ", "invalid RSDP");
        assert_eq!(
            rsdp.iter().fold(0u8, |sum, byte| sum.wrapping_add(*byte)),
            0,
            "RSDP checksum"
        );
        let rsdt = table(u64::from(word(rsdp, 16)));
        assert_eq!(&rsdt[..4], b"RSDT", "PC IRQ routing requires RSDT");
        assert_eq!((rsdt.len() - 36) % 4, 0);
        let mut found = None;
        for entry in rsdt[36..].chunks_exact(4) {
            let candidate = table(u64::from(word(entry, 0)));
            if &candidate[..4] == b"APIC" {
                assert!(found.is_none(), "duplicate MADT");
                found = Some(candidate);
            }
        }
        let madt = found.expect("missing MADT");
        assert!(madt.len() >= 44, "short MADT");
        let mut offset = 44;
        let mut address = None;
        let mut id = 0;
        while offset < madt.len() {
            assert!(offset + 2 <= madt.len(), "truncated MADT");
            let length = madt[offset + 1] as usize;
            assert!(
                length >= 2 && offset + length <= madt.len(),
                "invalid MADT entry"
            );
            if madt[offset] == 1 {
                assert!(
                    length == 12 && address.is_none(),
                    "requires single PC IOAPIC"
                );
                assert_eq!(word(madt, offset + 8), 0, "requires GSI base zero");
                address = Some(u64::from(word(madt, offset + 4)));
                id = madt[offset + 2];
            } else if madt[offset] == 2 {
                assert_eq!(length, 10, "invalid MADT IRQ override");
                let source = madt[offset + 3];
                assert!(
                    madt[offset + 2] == 0 && source < 16,
                    "unsupported MADT IRQ override"
                );
                if word(madt, offset + 4) != u32::from(source) {
                    UNROUTABLE |= 1 << source;
                }
            }
            offset += length;
        }
        let address = address.expect("missing IOAPIC");
        assert_eq!(address & 4095, 0, "unaligned IOAPIC");
        IOAPIC = crate::memory::map_device(address).cast();
        assert_eq!(read(0) >> 24, u32::from(id), "IOAPIC identity mismatch");
        let version = read(1);
        assert!(
            matches!(version & 255, 0x11 | 0x20),
            "unsupported IOAPIC version"
        );
        PINS = ((version >> 16) & 255) + 1;
        assert!((16..=120).contains(&PINS), "unsupported IOAPIC pin count");
        for pin in 0..PINS {
            write(0x10 + pin * 2, 1 << 16);
        }
        assert_eq!(crate::io::inb(0x21), 255, "master PIC must stay masked");
        assert_eq!(crate::io::inb(0xa1), 255, "slave PIC must stay masked");
        crate::log!(
            "irq: ACPI IOAPIC {:#x}, {} pins, BSP LAPIC {}\n",
            address,
            PINS,
            crate::smp::bsp_id()
        );
        #[cfg(feature = "irq-test")]
        {
            assert_eq!(register(2, 0, 0, 0), Err(INVALID));
            assert_eq!(register(NETWORK, 0, 0, 0), Err(INVALID));
            assert_eq!(register(NETWORK, 0x100, 31, 7), Err(INVALID));
            let before = SPURIOUS.load(Relaxed);
            core::arch::asm!("int 0x3f");
            assert_eq!(SPURIOUS.load(Relaxed), before + 1);
            assert_eq!(HANDLED[NETWORK].load(Relaxed), 0);
            assert_eq!(HANDLED[DISK].load(Relaxed), 0);
            crate::log!("irq-test: invalid/unregistered route and software spurious vector OK; no hardware IRQ counted\n");
        }
    }
}

unsafe fn pci(slot: u8, function: u8, register: u8) -> u32 {
    crate::io::outl(
        0xcf8,
        0x80000000
            | (u32::from(slot) << 11)
            | (u32::from(function) << 8)
            | u32::from(register & 0xfc),
    );
    crate::io::inl(0xcfc)
}

/// Bootstrap only: firmware bus-zero PIIX routing, not guessed IRQ numbers.
pub unsafe fn register(device: usize, port: u16, slot: u8, function: u8) -> Result<(), i64> {
    if device >= 2 || port == 0 || slot >= 32 || function >= 8 || PORTS[device].load(Relaxed) != 0 {
        return Err(INVALID);
    }
    if pci(0, 0, 0) != 0x12378086 {
        return Err(INVALID);
    }
    let interrupt = pci(slot, function, 0x3c);
    let line = interrupt as u8;
    let pin = (interrupt >> 8) as u8;
    if !(1..=4).contains(&pin) || !(3..=15).contains(&line) || line == 8 || line == 13 {
        return Err(INVALID);
    }
    let mut router = None;
    for bridge in 0..32 {
        if pci(bridge, 0, 0) == 0x70008086 {
            if router.is_some() {
                return Err(INVALID);
            }
            router = Some(bridge);
        }
    }
    // PIIX's PCI ISA function is function zero at its slot.
    let bridge = router.ok_or(INVALID)?;
    let pirq = (slot.wrapping_add(pin).wrapping_sub(2)) & 3;
    let routed = (pci(bridge, 0, 0x60) >> (8 * pirq)) as u8;
    if routed != line
        || IOAPIC.is_null()
        || u32::from(line) >= PINS
        || UNROUTABLE & (1 << line) != 0
    {
        return Err(INVALID);
    }
    LINES[device].store(u16::from(line), Relaxed);
    PORTS[device].store(port, Release);
    crate::log!(
        "irq: {} INTx pin={} line={} vector={}\n",
        if device == NETWORK {
            "rtl8139"
        } else {
            "virtio-blk"
        },
        pin,
        line,
        FIRST + u64::from(line)
    );
    Ok(())
}

pub fn enable() {
    unsafe {
        for device in 0..2 {
            let port = PORTS[device].load(Acquire);
            if port == 0 {
                continue;
            }
            let line = u32::from(LINES[device].load(Relaxed));
            write(0x11 + 2 * line, crate::smp::bsp_id() << 24);
            write(
                0x10 + 2 * line,
                (FIRST as u32 + line) | (1 << 13) | (1 << 15) | (1 << 16),
            );
            if device == NETWORK {
                crate::io::outw(port + 0x3c, NIC_MASK);
            }
        }
        for line in 3..16 {
            if (0..2).any(|device| {
                PORTS[device].load(Acquire) != 0 && u32::from(LINES[device].load(Relaxed)) == line
            }) {
                write(
                    0x10 + 2 * line,
                    (FIRST as u32 + line) | (1 << 13) | (1 << 15),
                );
            }
        }
        ENABLED.store(true, Release);
    }
}

fn capture(device: usize) -> u16 {
    let port = PORTS[device].load(Acquire);
    if port == 0 {
        return 0;
    }
    let status = unsafe {
        if device == NETWORK {
            let status = crate::io::inw(port + 0x3e) & NIC_MASK;
            if status != 0 {
                crate::io::outw(port + 0x3e, status);
            }
            status
        } else {
            u16::from(crate::io::inb(port + 19)) & 3
        }
    };
    if status != 0 {
        EVIDENCE[device].fetch_or(status, Relaxed);
        STATUS[device].fetch_or(status, Release);
    }
    status
}

#[no_mangle]
extern "C" fn device_irq(frame: &crate::arch::Frame) -> *const crate::arch::Frame {
    handle(frame.vector, frame.cs & 3 == 0);
    frame
}

pub fn handle(vector: u64, kernel: bool) {
    let line = (vector - FIRST) as u16;
    let mut handled = false;
    // Shared level interrupts require checking both registered devices.
    for device in 0..2 {
        if LINES[device].load(Relaxed) == line && capture(device) != 0 {
            GENERATIONS[device].fetch_add(1, Release);
            HANDLED[device].fetch_add(1, Relaxed);
            handled = true;
        }
    }
    if !handled {
        SPURIOUS.fetch_add(1, Relaxed);
    } else if kernel {
        HALT_WAKE.fetch_add(1, Relaxed);
    }
    crate::smp::device_eoi();
}

pub fn generation(device: usize) -> u64 {
    GENERATIONS[device].load(Acquire)
}

pub fn take(device: usize) -> u16 {
    STATUS[device].swap(0, AcqRel)
}

#[cfg(feature = "irq-read-test")]
pub fn pending_disk_config() -> bool {
    STATUS[DISK].load(Acquire) & 2 != 0
}

pub fn enabled() -> bool {
    ENABLED.load(Acquire)
}

pub fn boot_ack(device: usize) {
    // Bootstrap is synchronous with IF=0. Runtime must not steal read-to-clear
    // status or deassert INTx before the top half can publish its notification.
    if !enabled() {
        capture(device);
    }
}

pub fn rx_errors(status: u16) -> bool {
    status & RX_ERRORS != 0
}

pub fn early() {
    EARLY.fetch_add(1, Relaxed);
}

pub fn info() -> minik_abi::DeviceIrqInfo {
    minik_abi::DeviceIrqInfo {
        network_line: u64::from(LINES[NETWORK].load(Relaxed)),
        disk_line: u64::from(LINES[DISK].load(Relaxed)),
        network_irqs: HANDLED[NETWORK].load(Relaxed),
        disk_irqs: HANDLED[DISK].load(Relaxed),
        spurious: SPURIOUS.load(Relaxed),
        halt_wakes: HALT_WAKE.load(Relaxed),
        early_polls: EARLY.load(Relaxed),
        network_status: u64::from(EVIDENCE[NETWORK].load(Relaxed)),
        disk_status: u64::from(EVIDENCE[DISK].load(Relaxed)),
    }
}
