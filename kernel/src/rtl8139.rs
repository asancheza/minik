use crate::{
    clock,
    io::{inb, inl, outb, outl, outw},
    memory,
};
use core::sync::atomic::{fence, Ordering};
use minik_abi::{INVALID, NETWORK_DOWN, TIMED_OUT, WOULD_BLOCK};

pub const FRAME_CAPACITY: usize = 1536;
const RX_RING: usize = 8192;
const TX_START: u64 = 3 * 4096;
const TX_SIZE: u64 = 2048;

struct Device {
    port: u16,
    dma: u64,
    mac: [u8; 6],
    rx_offset: usize,
    tx_slot: usize,
    received: u64,
    transmitted: u64,
}

static mut DEVICE: Option<Device> = None;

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
        DEVICE = Some(Device {
            port,
            dma,
            mac,
            rx_offset: 0,
            tx_slot: 0,
            received: 0,
            transmitted: 0,
        });
    }
    Ok(())
}

pub fn mac() -> Result<[u8; 6], i64> {
    unsafe { DEVICE.as_ref().map(|device| device.mac).ok_or(NETWORK_DOWN) }
}

pub fn stats() -> Result<(u64, u64), i64> {
    unsafe {
        DEVICE
            .as_ref()
            .map(|device| (device.received, device.transmitted))
            .ok_or(NETWORK_DOWN)
    }
}

pub fn send(frame: &[u8]) -> Result<(), i64> {
    if frame.len() < 14 || frame.len() > 1514 {
        return Err(INVALID);
    }
    unsafe {
        let device = DEVICE.as_mut().ok_or(NETWORK_DOWN)?;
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

pub fn receive(frame: &mut [u8; FRAME_CAPACITY]) -> Result<Option<usize>, i64> {
    unsafe {
        let device = DEVICE.as_mut().ok_or(NETWORK_DOWN)?;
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
