//! Gate-serialized native display lease and polled i8042 input.
use crate::{
    boot, display_format,
    io::{inb, outb},
    ps2_packet::{Event, Parser},
};
use minik_abi::*;

static mut INFO: DisplayInfo = DisplayInfo {
    width: 0,
    height: 0,
    pitch: 0,
    bits_per_pixel: 0,
    red_shift: 0,
    green_shift: 0,
    blue_shift: 0,
    max_span: 1024,
};
static mut BUFFER: *mut u8 = core::ptr::null_mut();
static mut OWNER: u64 = 0;
static mut ORIGINAL_CONFIG: u8 = 0;
static mut INPUT: Option<Parser> = None;

static mut CONSOLE_READY: bool = false;

pub fn console_dimensions() -> Option<(u64, u64)> {
    unsafe { (!BUFFER.is_null() && OWNER == 0).then_some((INFO.width, INFO.height)) }
}

pub fn console_pixel(x: u64, y: u64, rgb: u32) {
    unsafe {
        if OWNER == 0 && !BUFFER.is_null() && x < INFO.width && y < INFO.height {
            let native = ((rgb >> 16 & 255) << INFO.red_shift)
                | ((rgb >> 8 & 255) << INFO.green_shift)
                | ((rgb & 255) << INFO.blue_shift);
            BUFFER
                .add((y * INFO.pitch + x * 4) as usize)
                .cast::<u32>()
                .write_volatile(native);
        }
    }
}

pub fn console_key() -> Option<Event> {
    if console_dimensions().is_none() {
        return None;
    }
    unsafe {
        if !CONSOLE_READY {
            let result = (|| {
                drain()?;
                command(0x20)?;
                let original = receive(false)?;
                config((original | 0x40) & !0x11)?;
                device(false, 0xf4)?;
                drain()
            })();
            CONSOLE_READY = true;
            if let Err(error) = result {
                crate::log!("console: PS/2 unavailable ({})\n", error);
                return None;
            }
            INPUT = Some(Parser::default());
        }
        let parser = INPUT.as_mut()?;
        for _ in 0..64 {
            let status = inb(0x64);
            if status & 1 == 0 {
                break;
            }
            let value = inb(0x60);
            let event = if status & 0xc0 != 0 {
                Some(parser.loss())
            } else {
                parser.byte(status & 32 != 0, value)
            };
            if event.is_some() {
                return event;
            }
        }
    }
    None
}

pub fn init(map: &boot::MemoryMap, direct: u64) {
    let Some(fb) = boot::framebuffer() else {
        crate::log!("display: no Limine framebuffer; serial only\n");
        return;
    };
    let result = (|| {
        let length = display_format::validate(
            fb.width,
            fb.height,
            fb.pitch,
            fb.bpp,
            fb.model,
            [
                (fb.red_size, fb.red_shift),
                (fb.green_size, fb.green_shift),
                (fb.blue_size, fb.blue_shift),
            ],
        )?;
        let physical = fb.address.checked_sub(direct)?;
        let end = physical.checked_add(length)?.checked_add(4095)? & !4095;
        if physical & 4095 != 0 || end > 1 << 52 {
            return None;
        }
        let reserved = (0..map.count as usize).any(|index| unsafe {
            let entry = &**map.entries.add(index);
            entry.kind == 7
                && physical >= entry.base
                && entry
                    .base
                    .checked_add(entry.length)
                    .is_some_and(|limit| end <= limit)
        });
        if !reserved {
            return None;
        }
        Some((physical, length))
    })();
    let Some((physical, length)) = result else {
        crate::log!("display: unsupported/invalid Limine framebuffer; serial only\n");
        return;
    };
    let Some(buffer) = crate::memory::map_framebuffer(physical, length) else {
        crate::log!("display: framebuffer mapping rejected; serial only\n");
        return;
    };
    unsafe {
        BUFFER = buffer;
        INFO = DisplayInfo {
            width: fb.width,
            height: fb.height,
            pitch: fb.pitch,
            bits_per_pixel: u64::from(fb.bpp),
            red_shift: u64::from(fb.red_shift),
            green_shift: u64::from(fb.green_shift),
            blue_shift: u64::from(fb.blue_shift),
            max_span: 1024,
        };
    }
    crate::log!(
        "display: Limine {}x{} pitch={} bpp={} RGB={}/{}/{}; kernel-only MMIO\n",
        fb.width,
        fb.height,
        fb.pitch,
        fb.bpp,
        fb.red_shift,
        fb.green_shift,
        fb.blue_shift
    );
}

fn wait_write() -> Result<(), i64> {
    for _ in 0..10_000 {
        if unsafe { inb(0x64) } & 2 == 0 {
            return Ok(());
        }
        core::hint::spin_loop();
    }
    Err(UNAVAILABLE)
}

fn command(value: u8) -> Result<(), i64> {
    wait_write()?;
    unsafe { outb(0x64, value) };
    Ok(())
}

fn data(value: u8) -> Result<(), i64> {
    wait_write()?;
    unsafe { outb(0x60, value) };
    Ok(())
}

fn receive(aux: bool) -> Result<u8, i64> {
    for _ in 0..100_000 {
        let status = unsafe { inb(0x64) };
        if status & 1 != 0 {
            let value = unsafe { inb(0x60) };
            if status & 0xc0 != 0 {
                return Err(UNAVAILABLE);
            }
            if (status & 32 != 0) == aux {
                return Ok(value);
            }
        }
        core::hint::spin_loop();
    }
    Err(UNAVAILABLE)
}

fn drain() -> Result<(), i64> {
    for _ in 0..64 {
        if unsafe { inb(0x64) } & 1 == 0 {
            return Ok(());
        }
        unsafe {
            inb(0x60);
        }
    }
    Err(BUSY)
}

fn device(aux: bool, value: u8) -> Result<(), i64> {
    if aux {
        command(0xd4)?;
    }
    data(value)?;
    if receive(aux)? == 0xfa {
        Ok(())
    } else {
        Err(UNAVAILABLE)
    }
}

fn config(value: u8) -> Result<(), i64> {
    command(0x60)?;
    data(value)
}

fn restore() -> Result<(), i64> {
    // Always attempt both controller restoration and disabling mouse reports.
    let pending = drain();
    let mouse = device(true, 0xf5);
    let restored = config(unsafe { ORIGINAL_CONFIG });
    let drained = drain();
    pending.and(mouse).and(restored).and(drained)
}

pub fn acquire(pid: u64) -> Result<DisplayInfo, i64> {
    unsafe {
        if BUFFER.is_null() {
            return Err(UNAVAILABLE);
        }
        if OWNER != 0 {
            return Err(BUSY);
        }
        drain()?;
        command(0x20)?;
        ORIGINAL_CONFIG = receive(false)?;
        let result = (|| {
            // Poll-only: IOAPIC/PIC routes remain masked. Enable set-1 translation.
            config((ORIGINAL_CONFIG | 0x40) & !0x33)?;
            device(true, 0xf6)?;
            device(true, 0xf4)?;
            device(false, 0xf4)?;
            drain()
        })();
        if let Err(error) = result {
            if let Err(cleanup) = restore() {
                crate::log!("display: failed acquisition cleanup ({})\n", cleanup);
            }
            return Err(error);
        }
        INPUT = Some(Parser::default());
        crate::native_console::reset_keys();
        OWNER = pid;
        crate::log!("display: acquired pid={} polled PS/2\n", pid);
        Ok(INFO)
    }
}

pub fn check(pid: u64) -> Result<(), i64> {
    if unsafe { OWNER } == pid && pid != 0 {
        Ok(())
    } else {
        Err(PERMISSION)
    }
}

pub fn dimensions(pid: u64) -> Result<(u64, u64), i64> {
    check(pid)?;
    unsafe { Ok((INFO.width, INFO.height)) }
}

pub fn validate_span(pid: u64, span: DisplaySpan) -> Result<(), i64> {
    check(pid)?;
    if unsafe { display_format::span(INFO.width, INFO.height, span.x, span.y, span.count) } {
        Ok(())
    } else {
        Err(INVALID)
    }
}

pub fn write(span: DisplaySpan, pixels: &[u8]) {
    unsafe {
        for (index, bytes) in pixels.chunks_exact(4).enumerate() {
            let rgb = u32::from_ne_bytes(bytes.try_into().unwrap());
            let native = ((rgb >> 16 & 255) << INFO.red_shift)
                | ((rgb >> 8 & 255) << INFO.green_shift)
                | ((rgb & 255) << INFO.blue_shift);
            let offset = span.y * INFO.pitch + (span.x + index as u64) * 4;
            BUFFER
                .add(offset as usize)
                .cast::<u32>()
                .write_volatile(native);
        }
    }
}

pub fn validate_block(pid: u64, block: DisplayBlock) -> Result<(), i64> {
    check(pid)?;
    pixel_block_len(block.width, block.height, block.stride).ok_or(INVALID)?;
    let info = unsafe { INFO };
    if block.x.checked_add(block.width).is_none_or(|end| end > info.width)
        || block.y.checked_add(block.height).is_none_or(|end| end > info.height)
    {
        return Err(INVALID);
    }
    Ok(())
}

pub fn write_block(pid: u64, block: DisplayBlock, pixels: &[u32]) -> Result<(), i64> {
    validate_block(pid, block)?;
    if Some(pixels.len()) != pixel_block_len(block.width, block.height, block.stride) {
        return Err(INVALID);
    }
    for row in 0..block.height {
        let start = (row * block.stride) as usize;
        let source = &pixels[start..start + block.width as usize];
        let bytes = unsafe {
            core::slice::from_raw_parts(source.as_ptr().cast::<u8>(), source.len() * 4)
        };
        write(DisplaySpan { x: block.x, y: block.y + row, count: block.width, pixels: 0 }, bytes);
    }
    Ok(())
}

/// The controller remains polled. Readiness never consumes a byte or packet.
pub fn input_ready(pid: u64) -> Result<bool, i64> {
    check(pid)?;
    Ok(unsafe { inb(0x64) } & 1 != 0)
}

pub fn input(pid: u64) -> Result<Option<DisplayInput>, i64> {
    check(pid)?;
    let parser = unsafe { INPUT.as_mut().ok_or(UNAVAILABLE)? };
    for _ in 0..64 {
        let status = unsafe { inb(0x64) };
        if status & 1 == 0 {
            return Ok(None);
        }
        let value = unsafe { inb(0x60) };
        let event = if status & 0xc0 != 0 {
            Some(parser.loss())
        } else {
            parser.byte(status & 32 != 0, value)
        };
        if let Some(event) = event {
            let mut result = DisplayInput {
                errors: parser.errors,
                ..DisplayInput::default()
            };
            match event {
                Event::Key(code) => {
                    result.kind = 1;
                    result.key = code;
                }
                Event::Mouse(dx, dy, buttons) => {
                    result.kind = 2;
                    result.dx = dx;
                    result.dy = dy;
                    result.buttons = buttons;
                }
                Event::Loss => result.kind = 3,
            }
            return Ok(Some(result));
        }
    }
    Ok(None)
}

pub fn release(pid: u64) -> Result<(), i64> {
    check(pid)?;
    crate::audio::capture_retire(pid);
    crate::gpu::retire(pid);
    unsafe {
        OWNER = 0;
        INPUT = None;
        CONSOLE_READY = false;
        crate::native_console::reset_keys();
    }
    let result = restore();
    if result.is_ok() {
        let _ = console_key();
    }
    crate::log!(
        "display: released pid={} input-cleanup={}\n",
        pid,
        result.err().unwrap_or(0)
    );
    result
}

pub fn retire(pid: u64) {
    if check(pid).is_ok() {
        if let Err(error) = release(pid) {
            crate::log!("display: retiring PS/2 controller error {}\n", error);
        }
    }
}
