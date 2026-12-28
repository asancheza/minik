use crate::io::{inb, outb};
use core::arch::{asm, x86_64::__cpuid};
use minik_abi::UNAVAILABLE;

static mut BOOT_ID: Option<[u8; 16]> = None;

pub fn init_boot_id() {
    let mut id = [0; 16];
    match random(&mut id) {
        Ok(()) => unsafe { BOOT_ID = Some(id) },
        Err(error) => crate::log!("boot identity: unavailable (error {})\n", error),
    }
}

pub fn boot_id() -> Result<[u8; 16], i64> {
    unsafe { BOOT_ID.ok_or(UNAVAILABLE) }
}

pub fn random(output: &mut [u8]) -> Result<(), i64> {
    if unsafe { __cpuid(1) }.ecx & (1 << 30) == 0 {
        return Err(UNAVAILABLE);
    }
    for chunk in output.chunks_mut(8) {
        let mut sample = None;
        for _ in 0..10 {
            let value: u64;
            let ready: u8;
            unsafe {
                asm!("rdrand {}; setc {}", out(reg) value, out(reg_byte) ready,
                    options(nomem, nostack));
            }
            if ready != 0 {
                sample = Some(value.to_le_bytes());
                break;
            }
            core::hint::spin_loop();
        }
        chunk.copy_from_slice(&sample.ok_or(UNAVAILABLE)?[..chunk.len()]);
    }
    Ok(())
}

unsafe fn cmos(register: u8) -> u8 {
    // Keep NMI enabled for the SMP fatal-stop path; the gate serializes CMOS I/O.
    outb(0x70, register);
    inb(0x71)
}

fn snapshot() -> Option<[u8; 9]> {
    unsafe {
        for _ in 0..100_000 {
            if cmos(0x0a) & 0x80 == 0 {
                let result = [
                    cmos(0),
                    cmos(2),
                    cmos(4),
                    cmos(7),
                    cmos(8),
                    cmos(9),
                    cmos(0x0b),
                    cmos(0x0d),
                    cmos(0x32),
                ];
                if cmos(0x0a) & 0x80 == 0 {
                    return Some(result);
                }
            }
        }
    }
    None
}

pub fn unix_time() -> Result<i64, i64> {
    let first = snapshot().ok_or(UNAVAILABLE)?;
    let raw = snapshot()
        .filter(|value| *value == first)
        .ok_or(UNAVAILABLE)?;
    if raw[7] & 0x80 == 0 {
        return Err(UNAVAILABLE);
    }
    let binary = raw[6] & 4 != 0;
    let decode = |value: u8| -> Result<u32, i64> {
        if binary {
            Ok(u32::from(value))
        } else if value & 15 <= 9 && value >> 4 <= 9 {
            Ok(u32::from(value & 15) + 10 * u32::from(value >> 4))
        } else {
            Err(UNAVAILABLE)
        }
    };
    let second = decode(raw[0])?;
    let minute = decode(raw[1])?;
    let mut hour = decode(raw[2] & 0x7f)?;
    if raw[6] & 2 == 0 {
        if !(1..=12).contains(&hour) {
            return Err(UNAVAILABLE);
        }
        hour = hour % 12 + if raw[2] & 0x80 != 0 { 12 } else { 0 };
    }
    let day = decode(raw[3])?;
    let month = decode(raw[4])?;
    // QEMU PC supplies the ACPI century register at CMOS 0x32.
    if decode(raw[8])? != 20 {
        return Err(UNAVAILABLE);
    }
    let year = 2000 + decode(raw[5])?;
    if year > 2099 || second > 59 || minute > 59 || hour > 23 || !(1..=12).contains(&month) {
        return Err(UNAVAILABLE);
    }
    let leap = |y: u32| y % 4 == 0 && (y % 100 != 0 || y % 400 == 0);
    let mut months = [31, 28, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    if leap(year) {
        months[1] = 29;
    }
    if day == 0 || day > months[(month - 1) as usize] {
        return Err(UNAVAILABLE);
    }
    let mut days = 10_957u64; // 1970-01-01 to 2000-01-01.
    for y in 2000..year {
        days += if leap(y) { 366 } else { 365 };
    }
    days += months[..(month - 1) as usize]
        .iter()
        .map(|d| u64::from(*d))
        .sum::<u64>();
    days += u64::from(day - 1);
    Ok((days * 86400 + u64::from(hour * 3600 + minute * 60 + second)) as i64)
}
