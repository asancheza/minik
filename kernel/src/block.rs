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

const CACHE_ENTRIES: usize = 16;
#[derive(Clone, Copy)]
struct Entry {
    sector: u64,
    length: usize,
    bytes: [u8; 4096],
}
struct ReadCache {
    entries: [Entry; CACHE_ENTRIES],
    next: usize,
    counters: minik_abi::BlockCacheInfo,
}
static mut CACHE: ReadCache = ReadCache {
    entries: [Entry {
        sector: 0,
        length: 0,
        bytes: [0; 4096],
    }; CACHE_ENTRIES],
    next: 0,
    counters: minik_abi::BlockCacheInfo {
        enabled: 0,
        capacity_bytes: 0,
        resident_bytes: 0,
        entries: 0,
        hits: 0,
        misses: 0,
        evictions: 0,
        invalidations: 0,
        device_reads: 0,
        device_writes: 0,
        device_flushes: 0,
    },
};

pub fn invalidate() {
    unsafe {
        for entry in &mut CACHE.entries {
            if entry.length != 0 {
                CACHE.counters.invalidations += 1;
                entry.length = 0;
            }
        }
    }
}

pub fn cache_info() -> minik_abi::BlockCacheInfo {
    unsafe {
        let mut info = CACHE.counters;
        info.enabled = u64::from(!cfg!(feature = "uncached"));
        info.capacity_bytes = (CACHE_ENTRIES * 4096) as u64;
        info.resident_bytes = core::mem::size_of::<ReadCache>() as u64;
        info.entries = CACHE.entries.iter().filter(|e| e.length != 0).count() as u64;
        info
    }
}

fn validate(sector: u64, length: usize, write: bool) -> Result<(), i64> {
    let (sectors, readonly) = info()?;
    if length == 0
        || length > 4096
        || length % 512 != 0
        || sector.checked_add((length / 512) as u64).ok_or(INVALID)? > sectors
    {
        return Err(INVALID);
    }
    if write && readonly {
        return Err(READ_ONLY);
    }
    Ok(())
}

#[cfg(feature = "irq-read-test")]
fn diagnostic_first_read(kind: u32, used_address: u64, expected: u16) {
    static mut OBSERVED: bool = false;
    unsafe {
        if kind != 0
            || OBSERVED
            || !crate::process::irq_read_test_active()
            || !crate::irq::pending_disk_config()
        {
            return;
        }
        let used = (memory::direct(used_address).add(2) as *const u16).read_volatile();
        assert_eq!(
            used,
            expected.wrapping_add(1),
            "read-test requires completed, unconsumed real DMA"
        );
        assert_eq!(
            info(),
            Err(DISK_IO),
            "diagnostic must consume real config failure"
        );
        OBSERVED = true;
        crate::log!("irq-read-test: diagnostic info=-81; config consumed; real DMA completed but read continuation unconsumed\n");
    }
}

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
    invalidate();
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
            invalidate();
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
    if kind != 4 {
        validate(sector, bytes.len(), kind == 1)?;
    }
    let (used_address, expected, started) = unsafe {
        let device = DEVICE.as_mut().ok_or(DISK_MISSING)?;
        if crate::irq::take(crate::irq::DISK) & 2 != 0 {
            device.failed = true;
            outb(device.port + 18, 0x87);
        }
        if device.failed {
            return Err(DISK_IO);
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
        match kind {
            0 => CACHE.counters.device_reads += 1,
            1 => CACHE.counters.device_writes += 1,
            _ => CACHE.counters.device_flushes += 1,
        }
        (
            device.dma + device.used_offset,
            device.used,
            clock::millis(),
        )
    };
    loop {
        #[cfg(feature = "irq-read-test")]
        if kind == 0
            && crate::process::irq_read_test_active()
            && !crate::irq::pending_disk_config()
            && clock::millis() - started <= 2000
        {
            crate::jobs::device_wait(crate::irq::DISK, 10).await;
            continue;
        }
        #[cfg(feature = "irq-read-test")]
        diagnostic_first_read(kind, used_address, expected);
        info()?;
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
    crate::jobs::bounded_step().await;
    if let Err(error) = validate(sector, bytes.len(), false) {
        invalidate();
        return Err(error);
    }
    if !cfg!(feature = "uncached") {
        unsafe {
            for entry in &CACHE.entries {
                if entry.length != 0 && sector >= entry.sector {
                    let offset = (sector - entry.sector).saturating_mul(512);
                    if offset <= entry.length as u64
                        && bytes.len() as u64 <= entry.length as u64 - offset
                    {
                        bytes.copy_from_slice(
                            &entry.bytes[offset as usize..offset as usize + bytes.len()],
                        );
                        CACHE.counters.hits += 1;
                        return Ok(());
                    }
                }
            }
        }
    }
    unsafe {
        CACHE.counters.misses += 1;
    }
    if let Err(error) = request(0, sector, bytes).await {
        invalidate();
        return Err(error);
    }
    if !cfg!(feature = "uncached") {
        unsafe {
            let entry = &mut CACHE.entries[CACHE.next];
            if entry.length != 0 {
                CACHE.counters.evictions += 1;
            }
            entry.sector = sector;
            entry.length = bytes.len();
            entry.bytes[..bytes.len()].copy_from_slice(bytes);
            CACHE.next = (CACHE.next + 1) % CACHE_ENTRIES;
        }
    }
    Ok(())
}
pub async fn write(sector: u64, bytes: &mut [u8]) -> Result<(), i64> {
    crate::jobs::bounded_step().await;
    unsafe {
        let end = sector.saturating_add((bytes.len().saturating_add(511) / 512) as u64);
        for entry in &mut CACHE.entries {
            if entry.length != 0
                && sector < entry.sector + (entry.length / 512) as u64
                && entry.sector < end
            {
                entry.length = 0;
                CACHE.counters.invalidations += 1;
            }
        }
    }
    if let Err(error) = validate(sector, bytes.len(), true) {
        invalidate();
        return Err(error);
    }
    let result = request(1, sector, bytes).await;
    if result.is_err() {
        invalidate();
    }
    result
}
pub async fn flush() -> Result<(), i64> {
    crate::jobs::bounded_step().await;
    let result = request(4, 0, &mut []).await;
    if result.is_err() {
        invalidate();
    }
    result
}
