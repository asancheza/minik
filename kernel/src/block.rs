//! One ordered legacy virtio-blk request, IRQ-notified and checked under the gate.
use crate::{
    clock,
    io::{inb, inl, inw, outb, outl, outw},
    memory,
};
use core::{
    ptr,
    sync::atomic::{fence, Ordering},
};
use minik_abi::{DISK_IO, DISK_MISSING, INVALID, READ_ONLY, TIMED_OUT};

const FLUSH: u32 = 1 << 9;
const RO: u32 = 1 << 5;
const HEADER: u64 = 12288;
const BUFFER: u64 = HEADER + 512;
const STATUS: u64 = BUFFER + 4096;

struct Device {
    port: u16,
    dma: u64,
    queue_size: usize,
    used_offset: u64,
    available: u16,
    used: u16,
    sectors: u64,
    readonly: bool,
    failed: bool,
}

static mut DEVICE: Option<Device> = None;

unsafe fn pci(slot: u8, function: u8, register: u8) -> u32 {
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
        let mut found = None;
        for slot in 0..32 {
            for function in 0..8 {
                if pci(slot, function, 0) == 0x10011af4 {
                    if found.is_some() {
                        return Err(INVALID);
                    }
                    found = Some((slot, function));
                }
            }
        }
        let (slot, function) = found.ok_or(DISK_MISSING)?;
        let bar = pci(slot, function, 0x10);
        if bar & 1 == 0 || bar & !3 == 0 || bar & !3 > u16::MAX as u32 - 0x24 {
            return Err(INVALID);
        }
        let port = (bar & !3) as u16;
        let command = pci(slot, function, 4) as u16;
        outw(0xcfc, (command & !(1 << 10)) | 5);
        outb(port + 18, 0);
        if inb(port + 18) != 0 {
            return Err(DISK_IO);
        }
        outb(port + 18, 1);
        outb(port + 18, 3);
        let features = inl(port);
        // Without FLUSH there is no persistence acknowledgement we can promise.
        if features & FLUSH == 0 {
            outb(port + 18, 0x83);
            return Err(DISK_IO);
        }
        outl(port + 4, features & (FLUSH | RO));
        outw(port + 14, 0);
        let queue_size = inw(port + 12) as usize;
        if !(3..=256).contains(&queue_size) || !queue_size.is_power_of_two() || inl(port + 8) != 0 {
            outb(port + 18, 0x83);
            return Err(INVALID);
        }
        // The used ring is page-aligned after descriptors and the available ring.
        let used_offset = (queue_size * 16 + 6 + queue_size * 2).next_multiple_of(4096) as u64;
        let dma = memory::allocate_dma_pages(5)?;
        outl(port + 8, (dma / 4096) as u32);
        let sectors = u64::from(inl(port + 20)) | (u64::from(inl(port + 24)) << 32);
        outb(port + 18, 7);
        crate::irq::register(crate::irq::DISK, port, slot, function)?;
        DEVICE = Some(Device {
            port,
            dma,
            queue_size,
            used_offset,
            available: 0,
            used: 0,
            sectors,
            readonly: features & RO != 0,
            failed: false,
        });
        crate::log!(
            "disk: virtio-blk {} sectors, {}\n",
            sectors,
            if features & RO != 0 {
                "read-only"
            } else {
                "read/write, flush"
            }
        );
        Ok(())
    }
}

pub fn info() -> Result<(u64, bool), i64> {
    unsafe {
        let device = DEVICE.as_mut().ok_or(DISK_MISSING)?;
        if crate::irq::take(crate::irq::DISK) & 2 != 0 {
            device.failed = true;
            outb(device.port + 18, 0x87);
        }
        if device.failed {
            return Err(DISK_IO);
        }
        Ok((device.sectors, device.readonly))
    }
}

unsafe fn descriptor(
    device: &Device,
    index: usize,
    address: u64,
    length: u32,
    flags: u16,
    next: u16,
) {
    let p = memory::direct(device.dma).add(index * 16);
    (p as *mut u64).write_volatile(address);
    (p.add(8) as *mut u32).write_volatile(length);
    (p.add(12) as *mut u16).write_volatile(flags);
    (p.add(14) as *mut u16).write_volatile(next);
}

async fn request(kind: u32, sector: u64, bytes: &mut [u8]) -> Result<(), i64> {
    crate::jobs::bounded_step().await;
    let (used_address, expected, started) = unsafe {
        let device = DEVICE.as_mut().ok_or(DISK_MISSING)?;
        if crate::irq::take(crate::irq::DISK) & 2 != 0 {
            device.failed = true;
            outb(device.port + 18, 0x87);
        }
        if device.failed {
            return Err(DISK_IO);
        }
        if kind != 4
            && (bytes.is_empty()
                || bytes.len() > 4096
                || bytes.len() % 512 != 0
                || sector
                    .checked_add((bytes.len() / 512) as u64)
                    .ok_or(INVALID)?
                    > device.sectors)
        {
            return Err(INVALID);
        }
        if kind == 1 && device.readonly {
            return Err(READ_ONLY);
        }
        let header = memory::direct(device.dma + HEADER);
        (header as *mut u32).write_volatile(kind);
        (header.add(4) as *mut u32).write_volatile(0);
        (header.add(8) as *mut u64).write_volatile(sector);
        let status = memory::direct(device.dma + STATUS);
        status.write_volatile(0xff);
        if kind == 1 {
            ptr::copy_nonoverlapping(
                bytes.as_ptr(),
                memory::direct(device.dma + BUFFER),
                bytes.len(),
            );
        }
        descriptor(
            device,
            0,
            device.dma + HEADER,
            16,
            1,
            if kind == 4 { 2 } else { 1 },
        );
        descriptor(
            device,
            1,
            device.dma + BUFFER,
            bytes.len() as u32,
            1 | if kind == 0 { 2 } else { 0 },
            2,
        );
        descriptor(device, 2, device.dma + STATUS, 1, 2, 0);
        let available = memory::direct(device.dma).add(device.queue_size * 16);
        (available as *mut u16).write_volatile(u16::from(!crate::irq::enabled()));
        (available.add(4 + 2 * (device.available as usize % device.queue_size)) as *mut u16)
            .write_volatile(0);
        fence(Ordering::SeqCst);
        device.available = device.available.wrapping_add(1);
        (available.add(2) as *mut u16).write_volatile(device.available);
        fence(Ordering::SeqCst);
        outw(device.port + 16, 0);
        (
            device.dma + device.used_offset,
            device.used,
            clock::millis(),
        )
    };
    loop {
        if crate::irq::take(crate::irq::DISK) & 2 != 0 {
            unsafe {
                let device = DEVICE.as_mut().expect("submitted disk request");
                device.failed = true;
                outb(device.port + 18, 0x87);
            }
            return Err(DISK_IO);
        }
        let pending = unsafe {
            (memory::direct(used_address).add(2) as *const u16).read_volatile() == expected
        };
        if !pending {
            break;
        }
        if clock::millis() - started > 2000 {
            unsafe {
                let device = DEVICE.as_mut().expect("submitted disk request");
                // Never reuse DMA after an ambiguous completion.
                device.failed = true;
                outb(device.port + 18, 0x87);
            }
            return Err(TIMED_OUT);
        }
        crate::jobs::device_wait(crate::irq::DISK, 10).await;
    }
    unsafe {
        let device = DEVICE.as_mut().expect("submitted disk request");
        let used = memory::direct(used_address);
        let status = memory::direct(device.dma + STATUS);
        fence(Ordering::SeqCst);
        let id = (used.add(4 + 8 * (device.used as usize % device.queue_size)) as *const u32)
            .read_volatile();
        device.used = device.used.wrapping_add(1);
        crate::irq::boot_ack(crate::irq::DISK);
        if crate::irq::take(crate::irq::DISK) & 2 != 0 {
            device.failed = true;
            outb(device.port + 18, 0x87);
            return Err(DISK_IO);
        }
        if id != 0
            || (used.add(2) as *const u16).read_volatile() != device.used
            || status.read_volatile() != 0
        {
            device.failed = true;
            return Err(DISK_IO);
        }
        if kind == 0 {
            ptr::copy_nonoverlapping(
                memory::direct(device.dma + BUFFER),
                bytes.as_mut_ptr(),
                bytes.len(),
            );
        }
        Ok(())
    }
}

pub async fn read(sector: u64, bytes: &mut [u8]) -> Result<(), i64> {
    request(0, sector, bytes).await
}
pub async fn write(sector: u64, bytes: &mut [u8]) -> Result<(), i64> {
    request(1, sector, bytes).await
}
pub async fn flush() -> Result<(), i64> {
    request(4, 0, &mut []).await
}
