//! ICH AC97 PCM-in, independent from PCM-out. Polled, finite DMA ring.
use crate::{
    clock,
    io::{inb, inw, outb, outl, outw},
    memory,
};
use minik_abi::*;

const SLOTS: usize = 32;
const SAMPLES: u16 = CAPTURE_SAMPLES as u16;
static mut QUARANTINED: i64 = 0;
pub struct Input {
    mixer: u16,
    port: u16,
    pages: [u64; SLOTS + 1],
    head: usize,
    observed: u16,
    frames: u64,
    epoch: u64,
    progress_seen: bool,
    saved: [u16; 4],
}
unsafe fn wait(port: u16, mask: u16) -> Result<(), i64> {
    let start = clock::millis();
    while inw(port) & mask == 0 {
        if clock::millis().saturating_sub(start) >= 100 {
            return Err(TIMED_OUT);
        }
    }
    Ok(())
}
impl Input {
    pub unsafe fn open(mixer: u16, port: u16) -> Result<Self, i64> {
        if QUARANTINED != 0 {
            return Err(QUARANTINED);
        }
        // Never take over an already running input engine.
        if inb(port + 0x0b) & 1 != 0 {
            return Err(BUSY);
        }
        outb(port + 0x0b, 0);
        wait(port + 6, 1)?;
        let saved = [
            inw(mixer + 0x0e),
            inw(mixer + 0x1a),
            inw(mixer + 0x1c),
            inw(mixer + 0x26),
        ];
        outw(mixer + 0x26, saved[3] & !0x100);
        if let Err(e) = wait(mixer + 0x26, 1) {
            outw(mixer + 0x26, saved[3]);
            return Err(e);
        }
        let mut pages = [0; SLOTS + 1];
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
                    outw(mixer + 0x26, saved[3]);
                    return Err(result.err().unwrap_or(NO_MEMORY));
                }
            }
        }
        let mut input = Self {
            mixer,
            port,
            pages,
            head: 0,
            observed: 0,
            frames: 0,
            epoch: 0,
            progress_seen: false,
            saved,
        };
        // MIC selected on both ADC channels, unity record gain. The microphone
        // monitor/mixer register is untouched: capture must not enable sidetone.
        outw(mixer + 0x1a, 0);
        outw(mixer + 0x1c, 0);
        if inw(mixer + 0x1a) & 0x0707 != 0 {
            input.close()?;
            return Err(UNAVAILABLE);
        }
        if let Err(error) = input.start() {
            if let Err(cleanup) = input.close() {
                crate::log!(
                    "audio input: open cleanup failed {} (DMA quarantined)\n",
                    cleanup
                );
            }
            return Err(error);
        }
        Ok(input)
    }
    unsafe fn start(&mut self) -> Result<(), i64> {
        outb(self.port + 0x0b, 2);
        let start = clock::millis();
        while inb(self.port + 0x0b) & 2 != 0 {
            if clock::millis().saturating_sub(start) >= 100 {
                return Err(TIMED_OUT);
            }
        }
        for slot in 0..SLOTS {
            let descriptor = memory::direct(self.pages[0]).cast::<u32>().add(slot * 2);
            descriptor.write_volatile(self.pages[slot + 1] as u32);
            descriptor.add(1).write_volatile(SAMPLES as u32);
        }
        core::sync::atomic::fence(core::sync::atomic::Ordering::SeqCst);
        outl(self.port, self.pages[0] as u32);
        outw(self.port + 6, 0x1c);
        outb(self.port + 5, 31);
        self.head = 0;
        self.observed = 0;
        self.frames = 0;
        self.epoch = clock::millis();
        self.progress_seen = false;
        outb(self.port + 0x0b, 1);
        Ok(())
    }
    unsafe fn consume(&mut self, samples: u16, ring: &mut CaptureRing) -> Result<(), i64> {
        let samples = samples & !1;
        if samples < self.observed || samples > SAMPLES {
            return Err(UNAVAILABLE);
        }
        if samples != self.observed {
            core::sync::atomic::fence(core::sync::atomic::Ordering::Acquire);
            let bytes = core::slice::from_raw_parts(
                memory::direct(self.pages[self.head + 1]).add(self.observed as usize * 2),
                (samples - self.observed) as usize * 2,
            );
            ring.push(
                CAPTURE_MICROPHONE,
                self.epoch + (self.frames + u64::from(self.observed) / 2) * 1000 / 48000,
                bytes,
            );
            self.observed = samples;
        }
        Ok(())
    }
    pub unsafe fn poll(&mut self, ring: &mut CaptureRing) -> Result<(), i64> {
        let mut snapshot = None;
        for _ in 0..8 {
            let current = usize::from(inb(self.port + 4) & 31);
            let remaining = inw(self.port + 8);
            let status = inw(self.port + 6);
            if usize::from(inb(self.port + 4) & 31) == current {
                snapshot = Some((current, remaining, status));
                break;
            }
        }
        let (current, remaining, status) = snapshot.ok_or(UNAVAILABLE)?;
        if status & 16 != 0 || remaining > SAMPLES {
            return Err(UNAVAILABLE);
        }
        // PICB can still be zero before the first descriptor is loaded. It is
        // not proof that the submitted buffer has already reached the ADC.
        self.progress_seen |= current != 0 || remaining != 0 || status & 4 != 0;
        if !self.progress_seen {
            return Ok(());
        }
        let completed = (current + SLOTS - self.head) % SLOTS;
        for _ in 0..completed {
            self.consume(SAMPLES, ring)?;
            self.frames += u64::from(SAMPLES) / 2;
            self.observed = 0;
            self.head = (self.head + 1) % SLOTS;
        }
        if status & 5 == 5 {
            self.consume(SAMPLES, ring)?;
            ring.overruns += 1;
            // LVI halt bounds DMA: no overwritten samples are guessed. Restart
            // with a fresh clock epoch so the missing interval stays a gap.
            self.start()?;
        } else {
            if status & 1 == 0 || remaining != 0 {
                self.consume(SAMPLES - remaining, ring)?;
            }
            if completed != 0 {
                outb(self.port + 5, ((self.head + SLOTS - 1) % SLOTS) as u8);
            }
            outw(self.port + 6, status & 0x1c);
        }
        Ok(())
    }
    pub unsafe fn close(&mut self) -> Result<(), i64> {
        outb(self.port + 0x0b, 0);
        // Never free a page that a non-halting engine might still access.
        if let Err(error) = wait(self.port + 6, 1) {
            QUARANTINED = error;
            return Err(error);
        }
        for page in &mut self.pages {
            if *page != 0 {
                core::ptr::write_bytes(memory::direct(*page), 0, 4096);
                memory::release_dma_pages(*page, 1);
                *page = 0;
            }
        }
        for (offset, value) in [0x1a, 0x1c, 0x26]
            .into_iter()
            .zip(self.saved[1..].iter().copied())
        {
            outw(self.mixer + offset, value);
        }
        Ok(())
    }
}
