//! Gate-serialized, polled ICH AC97. DMA addresses never enter the user ABI.
use crate::{
    clock,
    io::{inb, inl, inw, outb, outl, outw},
    memory,
};
use core::sync::atomic::{Ordering, fence};
use minik_abi::*;

const SLOTS: usize = 32;
const HALTED: u16 = 1;
const LAST: u16 = 4;
const FIFO: u16 = 16;

struct Device {
    mixer: u16,
    port: u16,
    pages: [u64; 33],
    owner: u64,
    head: usize,
    tail: usize,
    queued: usize,
    lengths: [u16; SLOTS],
    played: u64,
    underruns: u64,
    running: bool,
    draining: bool,
    starved: bool,
    error: i64,
    stream_volume: u16,
    stream_muted: bool,
    master_volume: u16,
    master_muted: bool,
}
static mut DEVICE: Option<Device> = None;

unsafe fn pci(slot: u8, function: u8, register: u8) -> u32 {
    outl(
        0xcf8,
        0x80000000 | u32::from(slot) << 11 | u32::from(function) << 8 | u32::from(register & 0xfc),
    );
    inl(0xcfc)
}

pub fn init() -> Result<(), i64> {
    unsafe {
        let mut location = None;
        for slot in 0..32 {
            for function in 0..8 {
                if pci(slot, function, 0) == 0x24158086 {
                    if location.is_some() {
                        return Err(UNAVAILABLE);
                    }
                    location = Some((slot, function));
                }
            }
        }
        let (slot, function) = location.ok_or(UNAVAILABLE)?;
        let mixer = pci(slot, function, 0x10);
        let port = pci(slot, function, 0x14);
        if mixer & 1 == 0
            || port & 1 == 0
            || mixer & !3 == 0
            || port & !3 == 0
            || mixer & !3 > u16::MAX as u32 - 0x7e
            || port & !3 > u16::MAX as u32 - 0x3f
        {
            return Err(INVALID);
        }
        let command = pci(slot, function, 4) as u16;
        // Disable this function's INTx; shared NIC/disk routes are untouched.
        outw(0xcfc, command | 5 | 1 << 10);
        if pci(slot, function, 4) as u16 & (5 | 1 << 10) != (5 | 1 << 10) {
            return Err(UNAVAILABLE);
        }
        let (mixer, port) = ((mixer & !3) as u16, (port & !3) as u16);
        outb(port + 0x1b, 0);
        outl(port + 0x2c, 2);
        let start = clock::millis();
        while inl(port + 0x30) & 0x100 == 0 {
            if clock::millis() - start >= 100 {
                return Err(TIMED_OUT);
            }
        }
        outw(mixer, 0);
        outw(mixer + 2, 0x8000);
        outw(mixer + 0x18, 0);
        let mut pages = [0; 33];
        for index in 0..pages.len() {
            match memory::allocate_dma_pages(1) {
                Ok(page) if page <= u32::MAX as u64 - 4095 => pages[index] = page,
                result => {
                    if let Ok(page) = result {
                        memory::release_dma_pages(page, 1);
                    }
                    for page in &pages[..index] {
                        memory::release_dma_pages(*page, 1);
                    }
                    return Err(result.err().unwrap_or(NO_MEMORY));
                }
            }
        }
        DEVICE = Some(Device {
            mixer,
            port,
            pages,
            owner: 0,
            head: 0,
            tail: 0,
            queued: 0,
            lengths: [0; SLOTS],
            played: 0,
            underruns: 0,
            running: false,
            draining: false,
            starved: false,
            error: 0,
            stream_volume: 1000,
            stream_muted: false,
            master_volume: 1000,
            master_muted: false,
        });
        crate::log!(
            "audio: ICH AC97 48000Hz stereo S16, 33 kernel DMA pages, polled INTx disabled\n"
        );
        Ok(())
    }
}

impl Device {
    unsafe fn apply_volume(&self) {
        let level = u32::from(self.stream_volume) * u32::from(self.master_volume) / 1000;
        let mute = if self.owner == 0 || self.stream_muted || self.master_muted || level == 0 {
            0x8000
        } else {
            0
        };
        let attenuation = ((1000 - level) * 31 / 1000) as u16;
        outw(self.mixer + 2, mute | attenuation << 8 | attenuation);
    }

    unsafe fn stop(&mut self) -> Result<(), i64> {
        outb(self.port + 0x1b, 0);
        let start = clock::millis();
        while inw(self.port + 0x16) & HALTED == 0 {
            if clock::millis() - start >= 100 {
                self.error = TIMED_OUT;
                return Err(TIMED_OUT);
            }
        }
        self.running = false;
        Ok(())
    }
    unsafe fn reset(&mut self) -> Result<(), i64> {
        self.stop()?;
        outb(self.port + 0x1b, 2);
        let start = clock::millis();
        while inb(self.port + 0x1b) & 2 != 0 {
            if clock::millis() - start >= 100 {
                self.error = TIMED_OUT;
                return Err(TIMED_OUT);
            }
        }
        for page in self.pages {
            core::ptr::write_bytes(memory::direct(page), 0, 4096);
        }
        outl(self.port + 0x10, self.pages[0] as u32);
        outw(self.port + 0x16, 0x1c);
        self.head = 0;
        self.tail = 0;
        self.queued = 0;
        self.lengths.fill(0);
        self.played = 0;
        self.draining = false;
        self.starved = false;
        Ok(())
    }
    fn complete(&mut self) {
        self.played += u64::from(self.lengths[self.head]) / 2;
        self.lengths[self.head] = 0;
        self.head = (self.head + 1) % SLOTS;
        self.queued -= 1;
    }
    unsafe fn poll(&mut self) -> Result<(u64, u64), i64> {
        if self.error != 0 {
            return Err(self.error);
        }
        let status = inw(self.port + 0x16);
        if status & FIFO != 0 {
            self.error = UNAVAILABLE;
            outb(self.port + 0x1b, 0);
            return Err(self.error);
        }
        let mut current = usize::from(inb(self.port + 0x14) & 31);
        let mut remaining = inw(self.port + 0x18);
        for _ in 0..8 {
            let next = usize::from(inb(self.port + 0x14) & 31);
            if next == current {
                break;
            }
            current = next;
            remaining = inw(self.port + 0x18);
        }
        let distance = (current + SLOTS - self.head) % SLOTS;
        // After LVI completes, CIV still names that old slot until DMA advances.
        if distance < self.queued {
            for _ in 0..distance {
                self.complete();
            }
        }
        if self.queued != 0 && self.head == current && status & LAST != 0 {
            self.complete();
        }
        outw(self.port + 0x16, status & 0x1c);
        if self.queued == 0 && self.running && !self.draining && !self.starved {
            self.underruns += 1;
            self.starved = true;
        }
        let mut partial = 0;
        if self.queued != 0 && self.head == current {
            if remaining > self.lengths[self.head] {
                self.error = UNAVAILABLE;
                outb(self.port + 0x1b, 0);
                return Err(self.error);
            }
            if status & HALTED == 0 || remaining != 0 {
                partial = u64::from(self.lengths[self.head] - remaining) / 2;
            }
        }
        let queued = self.lengths.iter().map(|n| u64::from(*n) / 2).sum::<u64>();
        Ok((self.played + partial, queued.saturating_sub(partial)))
    }
}

fn device(pid: u64) -> Result<&'static mut Device, i64> {
    unsafe {
        let device = DEVICE.as_mut().ok_or(UNAVAILABLE)?;
        if pid == 0 || device.owner != pid {
            return Err(PERMISSION);
        }
        Ok(device)
    }
}

pub fn open(pid: u64, rate: u64, channels: u64, bits: u64) -> Result<(), i64> {
    if (rate, channels, bits) != (48000, 2, 16) || pid == 0 {
        return Err(INVALID);
    }
    unsafe {
        let device = DEVICE.as_mut().ok_or(UNAVAILABLE)?;
        if device.error != 0 {
            return Err(device.error);
        }
        if device.owner != 0 {
            return Err(BUSY);
        }
        device.reset()?;
        device.underruns = 0;
        outw(device.mixer + 0x18, 0);
        device.stream_volume = 1000;
        device.stream_muted = false;
        device.owner = pid;
        device.apply_volume();
    }
    Ok(())
}
pub fn check(pid: u64) -> Result<(), i64> {
    device(pid).map(|_| ())
}
pub fn write(pid: u64, bytes: &[u8]) -> Result<usize, i64> {
    if bytes.is_empty() || bytes.len() > AUDIO_MAX_SAMPLES * 2 || bytes.len() % 4 != 0 {
        return Err(INVALID);
    }
    let device = device(pid)?;
    unsafe {
        device.poll()?;
        if device.draining {
            return Err(INVALID);
        }
        if device.queued >= SLOTS - 1 {
            return Err(WOULD_BLOCK);
        }
        let slot = device.tail;
        core::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            memory::direct(device.pages[slot + 1]),
            bytes.len(),
        );
        let descriptor = memory::direct(device.pages[0]).cast::<u32>().add(slot * 2);
        descriptor.write_volatile(device.pages[slot + 1] as u32);
        descriptor.add(1).write_volatile((bytes.len() / 2) as u32);
        fence(Ordering::SeqCst);
        device.lengths[slot] = (bytes.len() / 2) as u16;
        device.tail = (slot + 1) % SLOTS;
        device.queued += 1;
        device.starved = false;
        outb(device.port + 0x15, slot as u8);
    }
    Ok(bytes.len() / 2)
}
pub fn status(pid: u64) -> Result<AudioStatus, i64> {
    let device = device(pid)?;
    let (played, queued) = unsafe { device.poll()? };
    Ok(AudioStatus {
        rate: 48000,
        played_frames: played,
        queued_frames: queued,
        underruns: device.underruns,
        flags: if device.running {
            AUDIO_RUNNING
        } else {
            AUDIO_PAUSED
        } | if device.draining && queued == 0 {
            AUDIO_DRAINED
        } else {
            0
        },
        error: 0,
    })
}
pub fn control(pid: u64, operation: u64, value: u64) -> Result<(), i64> {
    let device = device(pid)?;
    unsafe {
        device.poll()?;
        match operation {
            AUDIO_PLAY if value == 0 => {
                if device.queued == 0 {
                    return Err(WOULD_BLOCK);
                }
                outb(device.port + 0x1b, 1);
                device.running = true;
            }
            AUDIO_PAUSE if value == 0 => {
                device.stop()?;
            }
            AUDIO_FLUSH if value == 0 => {
                device.reset()?;
            }
            AUDIO_DRAIN if value == 0 => {
                device.draining = true;
            }
            AUDIO_VOLUME if value & !0x1ffff == 0 && value & 0xffff <= 1000 => {
                device.stream_volume = (value & 0xffff) as u16;
                device.stream_muted = value & 0x10000 != 0;
                device.apply_volume();
            }
            _ => return Err(INVALID),
        }
    }
    Ok(())
}
pub fn master(pid: u64, operation: u64, value: u64) -> Result<i64, i64> {
    crate::display::check(pid)?;
    if !matches!(operation, AUDIO_MASTER_SET | AUDIO_MASTER_GET)
        || (operation == AUDIO_MASTER_GET && value != 0)
        || (operation == AUDIO_MASTER_SET
            && (value & !0x1ffff != 0 || value & 0xffff > 1000))
    {
        return Err(INVALID);
    }
    unsafe {
        let device = DEVICE.as_mut().ok_or(UNAVAILABLE)?;
        if device.error != 0 {
            return Err(device.error);
        }
        if operation == AUDIO_MASTER_SET {
            device.master_volume = (value & 0xffff) as u16;
            device.master_muted = value & 0x10000 != 0;
            device.apply_volume();
            return Ok(0);
        }
        Ok(i64::from(device.master_volume) | (i64::from(device.master_muted) << 16))
    }
}

pub fn close(pid: u64) -> Result<(), i64> {
    let device = device(pid)?;
    let result = unsafe { device.reset() };
    unsafe {
        outw(device.mixer + 2, 0x8000);
    }
    device.owner = 0;
    result
}
pub fn retire(pid: u64) {
    if unsafe {
        DEVICE
            .as_ref()
            .is_some_and(|device| device.owner == pid && pid != 0)
    } {
        if let Err(error) = close(pid) {
            crate::log!(
                "audio: retire pid={} failed ({}) DMA quarantined\n",
                pid,
                error
            );
        }
    }
}
