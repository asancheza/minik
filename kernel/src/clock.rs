use crate::io::{inb, outb};
use core::arch::asm;
use core::sync::atomic::{AtomicU64, Ordering::Relaxed};
use minik_abi::TIMED_OUT;

static mut TICKS_PER_MS: u64 = 0;
static mut START: u64 = 0;
static LAST_US: AtomicU64 = AtomicU64::new(0);

fn timestamp() -> u64 {
    let low: u32;
    let high: u32;
    unsafe {
        asm!("lfence; rdtsc", out("eax") low, out("edx") high, options(nomem, nostack));
    }
    (u64::from(high) << 32) | u64::from(low)
}

pub fn init() -> Result<(), i64> {
    unsafe {
        // PIT channel 2 provides a 10 ms reference without enabling interrupts.
        let control = inb(0x61);
        outb(0x61, control & !3);
        outb(0x43, 0xb0);
        let count = 11_932u16;
        outb(0x42, count as u8);
        outb(0x42, (count >> 8) as u8);
        let start = timestamp();
        outb(0x61, (control & !2) | 1);
        let mut complete = false;
        for _ in 0..10_000_000 {
            if inb(0x61) & 0x20 != 0 {
                complete = true;
                break;
            }
            core::hint::spin_loop();
        }
        let elapsed = timestamp().wrapping_sub(start);
        outb(0x61, control);
        if !complete || elapsed < 10 {
            return Err(TIMED_OUT);
        }
        TICKS_PER_MS = elapsed / 10;
        START = timestamp();
    }
    Ok(())
}

pub fn millis() -> u64 {
    micros() / 1000
}

pub fn micros() -> u64 {
    unsafe {
        let ticks = timestamp().saturating_sub(START);
        let now = ticks / TICKS_PER_MS * 1000 + ticks % TICKS_PER_MS * 1000 / TICKS_PER_MS;
        LAST_US.fetch_max(now, Relaxed).max(now)
    }
}
