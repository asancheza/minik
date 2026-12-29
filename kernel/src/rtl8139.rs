use crate::{
    clock,
    io::{inb, inl, outb, outl, outw},
    memory,
};
use core::{
    cell::UnsafeCell,
    marker::PhantomData,
    ops::{Deref, DerefMut},
    sync::atomic::{fence, AtomicBool, Ordering},
};
use minik_abi::{INVALID, NETWORK_DOWN, TIMED_OUT, WOULD_BLOCK};

pub const FRAME_CAPACITY: usize = 1536;
const RX_RING: usize = 8192;
const TX_START: u64 = 3 * 4096;
const TX_SIZE: u64 = 2048;
const RX_QUEUE_CAPACITY: usize = 4;

struct Hardware {
    port: u16,
    dma: u64,
    mac: [u8; 6],
    rx_offset: usize,
    tx_slot: usize,
    received: u64,
    transmitted: u64,
}

struct RxRecord {
    bytes: [u8; FRAME_CAPACITY],
    result: Result<usize, i64>,
}

impl RxRecord {
    const EMPTY: Self = Self {
        bytes: [0; FRAME_CAPACITY],
        result: Err(INVALID),
    };
}

struct RxQueue {
    records: [RxRecord; RX_QUEUE_CAPACITY],
    head: usize,
    len: usize,
}

enum Capture {
    Full,
    Empty,
    Packet,
    Error,
}

impl RxQueue {
    const NEW: Self = Self {
        records: [const { RxRecord::EMPTY }; RX_QUEUE_CAPACITY],
        head: 0,
        len: 0,
    };

    fn capture(
        &mut self,
        read: impl FnOnce(&mut [u8; FRAME_CAPACITY]) -> Result<Option<usize>, i64>,
    ) -> Capture {
        if self.len == RX_QUEUE_CAPACITY {
            return Capture::Full;
        }
        let record = &mut self.records[(self.head + self.len) % RX_QUEUE_CAPACITY];
        let (result, captured) = match read(&mut record.bytes) {
            Ok(Some(length)) => (Ok(length), Capture::Packet),
            Ok(None) => return Capture::Empty,
            Err(error) => (Err(error), Capture::Error),
        };
        record.result = result;
        self.len += 1;
        captured
    }

    fn pop(&mut self, frame: &mut [u8; FRAME_CAPACITY]) -> Result<Option<usize>, i64> {
        if self.len == 0 {
            return Ok(None);
        }
        let record = &self.records[self.head];
        let result = record.result;
        if let Ok(length) = result {
            frame[..length].copy_from_slice(&record.bytes[..length]);
        }
        self.head = (self.head + 1) % RX_QUEUE_CAPACITY;
        self.len -= 1;
        result.map(Some)
    }
}

#[derive(Clone, Copy)]
struct Harvest {
    calls: u64,
    frames: u64,
    errors: u64,
    full: u64,
    elapsed_us: u64,
    max_us: u64,
}

impl Harvest {
    const ZERO: Self = Self {
        calls: 0,
        frames: 0,
        errors: 0,
        full: 0,
        elapsed_us: 0,
        max_us: 0,
    };
}

struct Device {
    hardware: Hardware,
    rx: RxQueue,
    harvest: [Harvest; crate::smp::MAX_CPUS],
}

impl Device {
    fn harvest(&mut self) {
        let start = clock::micros();
        let stats = &mut self.harvest[crate::smp::cpu()];
        stats.calls += 1;
        for _ in 0..RX_QUEUE_CAPACITY {
            match self.rx.capture(|frame| self.hardware.receive(frame)) {
                Capture::Packet => stats.frames += 1,
                Capture::Error => {
                    stats.errors += 1;
                    break;
                }
                Capture::Full => {
                    stats.full += 1;
                    break;
                }
                Capture::Empty => break,
            }
        }
        let elapsed = clock::micros().saturating_sub(start);
        stats.elapsed_us = stats.elapsed_us.saturating_add(elapsed);
        stats.max_us = stats.max_us.max(elapsed);
    }
}

struct Capsule {
    busy: AtomicBool,
    device: UnsafeCell<Option<Device>>,
}

// Only the exclusive guard can access the device, including its owned RX records.
unsafe impl Sync for Capsule {}

struct Guard<'a> {
    capsule: &'a Capsule,
    _not_send: PhantomData<*mut ()>,
}

impl Capsule {
    const NEW: Self = Self {
        busy: AtomicBool::new(false),
        device: UnsafeCell::new(None),
    };

    fn try_lock(&self) -> Option<Guard<'_>> {
        self.busy
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .ok()
            .map(|_| Guard {
                capsule: self,
                _not_send: PhantomData,
            })
    }
}

impl Deref for Guard<'_> {
    type Target = Option<Device>;
    fn deref(&self) -> &Self::Target {
        unsafe { &*self.capsule.device.get() }
    }
}

impl DerefMut for Guard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        unsafe { &mut *self.capsule.device.get() }
    }
}

impl Drop for Guard<'_> {
    fn drop(&mut self) {
        self.capsule.busy.store(false, Ordering::Release);
    }
}

static DEVICE: Capsule = Capsule::NEW;
const _: () = assert!(core::mem::size_of::<Capsule>() <= 8192);

fn locked() -> Result<Guard<'static>, i64> {
    crate::smp::assert_gate();
    DEVICE.try_lock().ok_or(WOULD_BLOCK)
}

unsafe fn pci_read(slot: u8, function: u8, register: u8) -> u32 {
    outl(
        0xcf8,
        0x80000000
            | (u32::from(slot) << 11)
            | (u32::from(function) << 8)
            | u32::from(register & 0xfc),
    );
    inl(0xcfc)
}

pub fn init() -> Result<(), i64> {
    let mut capsule = locked()?;
    if capsule.is_some() {
        return Err(INVALID);
    }
    unsafe {
        // QEMU's PC machine attaches the configured NIC to PCI bus zero.
        let mut location = None;
        for slot in 0..32 {
            for function in 0..8 {
                if pci_read(slot, function, 0) == 0x813910ec {
                    location = Some((slot, function));
                }
            }
        }
        let (slot, function) = location.ok_or(NETWORK_DOWN)?;
        let bar = pci_read(slot, function, 0x10);
        if bar & 1 == 0 || bar & !3 > u16::MAX as u32 - 0x52 || bar & !3 == 0 {
            return Err(INVALID);
        }
        let port = (bar & !3) as u16;
        let command = pci_read(slot, function, 4) as u16;
        outw(0xcfc, (command & !(1 << 10)) | 5);
        outb(port + 0x52, 0);
        outb(port + 0x37, 0x10);
        let start = clock::millis();
        while inb(port + 0x37) & 0x10 != 0 {
            if clock::millis() - start > 100 {
                return Err(TIMED_OUT);
            }
        }
        let dma = memory::allocate_dma_pages(5)?;
        let mut mac = [0; 6];
        for (index, byte) in mac.iter_mut().enumerate() {
            *byte = inb(port + index as u16);
        }
        outw(port + 0x3c, 0);
        outw(port + 0x3e, 0xffff);
        crate::irq::register(crate::irq::NETWORK, port, slot, function)?;
        outl(port + 0x30, dma as u32);
        outw(port + 0x38, 0xfff0);
        for index in 0..4 {
            outl(
                port + 0x20 + index * 4,
                (dma + TX_START + u64::from(index) * TX_SIZE) as u32,
            );
        }
        outl(port + 0x40, 0x03000700);
        // Accept our MAC and broadcasts; WRAP permits a packet to cross the ring end.
        outl(
            port + 0x44,
            (7 << 13) | (7 << 8) | (1 << 7) | (1 << 3) | (1 << 1),
        );
        outb(port + 0x37, 0x0c);
        *capsule = Some(Device {
            hardware: Hardware {
                port,
                dma,
                mac,
                rx_offset: 0,
                tx_slot: 0,
                received: 0,
                transmitted: 0,
            },
            rx: RxQueue::NEW,
            harvest: [Harvest::ZERO; crate::smp::MAX_CPUS],
        });
    }
    Ok(())
}

pub fn mac() -> Result<[u8; 6], i64> {
    locked()?
        .as_ref()
        .map(|device| device.hardware.mac)
        .ok_or(NETWORK_DOWN)
}

pub fn stats() -> Result<(u64, u64), i64> {
    locked()?
        .as_ref()
        .map(|device| (device.hardware.received, device.hardware.transmitted))
        .ok_or(NETWORK_DOWN)
}

pub fn send(frame: &[u8]) -> Result<(), i64> {
    crate::smp::assert_gate();
    if frame.len() < 14 || frame.len() > 1514 {
        return Err(INVALID);
    }
    locked()?.as_mut().ok_or(NETWORK_DOWN)?.hardware.send(frame)
}

pub fn receive(frame: &mut [u8; FRAME_CAPACITY]) -> Result<Option<usize>, i64> {
    let mut capsule = locked()?;
    let device = capsule.as_mut().ok_or(NETWORK_DOWN)?;
    if device.rx.len == 0 {
        device.harvest();
    }
    device.rx.pop(frame)
}

pub fn report_harvest() {
    let snapshot = locked()
        .expect("NIC capsule busy while holding kernel gate")
        .as_ref()
        .map(|device| device.harvest);
    if let Some(snapshot) = snapshot {
        for (cpu, stats) in snapshot.iter().enumerate().take(crate::smp::count()) {
            let gate = crate::smp::scheduling_info(cpu);
            crate::log!(
                "rtl8139: RX cpu={} calls={} frames={} errors={} full={} us={} max_us={} gate_acquisitions={} gate_wait_us={} gate_wait_max_us={} gate_hold_us={} gate_hold_max_us={}\n",
                cpu, stats.calls, stats.frames, stats.errors, stats.full,
                stats.elapsed_us, stats.max_us, gate.gate_acquisitions,
                gate.gate_wait_us, gate.gate_wait_max_us, gate.gate_hold_us,
                gate.gate_hold_max_us
            );
        }
    }
}

impl Hardware {
    fn send(&mut self, frame: &[u8]) -> Result<(), i64> {
        unsafe {
            let device = self;
            let status_port = device.port + 0x10 + device.tx_slot as u16 * 4;
            if inl(status_port) & (1 << 13) == 0 {
                return Err(WOULD_BLOCK);
            }
            let buffer = memory::direct(device.dma + TX_START + device.tx_slot as u64 * TX_SIZE);
            let length = frame.len().max(60);
            for index in 0..length {
                buffer
                    .add(index)
                    .write_volatile(frame.get(index).copied().unwrap_or(0));
            }
            fence(Ordering::SeqCst);
            outl(status_port, length as u32);
            device.tx_slot = (device.tx_slot + 1) % 4;
            device.transmitted += 1;
        }
        Ok(())
    }

    fn receive(&mut self, frame: &mut [u8; FRAME_CAPACITY]) -> Result<Option<usize>, i64> {
        unsafe {
            let device = self;
            let pending = crate::irq::take(crate::irq::NETWORK);
            if crate::irq::rx_errors(pending) {
                outb(device.port + 0x37, 4);
                outl(device.port + 0x30, device.dma as u32);
                device.rx_offset = 0;
                outw(device.port + 0x38, 0xfff0);
                outb(device.port + 0x37, 0x0c);
                return Err(INVALID);
            }
            if inb(device.port + 0x37) & 1 != 0 {
                return Ok(None);
            }
            fence(Ordering::SeqCst);
            let packet = memory::direct(device.dma).add(device.rx_offset);
            let status = (packet as *const u16).read_volatile();
            let length = (packet.add(2) as *const u16).read_volatile() as usize;
            if !(18..=1518).contains(&length) {
                outb(device.port + 0x37, 4);
                outl(device.port + 0x30, device.dma as u32);
                device.rx_offset = 0;
                outw(device.port + 0x38, 0xfff0);
                outb(device.port + 0x37, 0x0c);
                return Err(INVALID);
            }
            if status & 1 != 0 {
                for (index, byte) in frame[..length - 4].iter_mut().enumerate() {
                    *byte = packet.add(index + 4).read_volatile();
                }
            }
            device.rx_offset = (device.rx_offset + length + 4).next_multiple_of(4) % RX_RING;
            outw(
                device.port + 0x38,
                (device.rx_offset as u16).wrapping_sub(16),
            );
            if status & 1 == 0 {
                return Err(INVALID);
            }
            device.received += 1;
            Ok(Some(length - 4))
        }
    }
}
