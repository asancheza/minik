//! Physical console adapter for the existing shell; no user display lease.
#[path = "../../apps/src/ui.rs"]
#[allow(dead_code)]
mod font;
#[path = "../../apps/src/console.rs"]
#[allow(dead_code)]
mod terminal;
use core::sync::atomic::{AtomicBool, Ordering};

static WRITER: AtomicBool = AtomicBool::new(false);
struct WriteGuard(u64);
impl WriteGuard {
    fn acquire() -> Self {
        let flags;
        unsafe {
            core::arch::asm!("pushfq", "pop {}", "cli", out(reg) flags);
        }
        while WRITER
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            core::hint::spin_loop();
        }
        Self(flags)
    }
}
impl Drop for WriteGuard {
    fn drop(&mut self) {
        WRITER.store(false, Ordering::Release);
        if self.0 & (1 << 9) != 0 {
            unsafe { core::arch::asm!("sti", options(nomem, nostack)) };
        }
    }
}

static mut GRID: Option<terminal::Grid> = None;
static mut KEYS: Option<terminal::Keyboard> = None;
static mut QUEUED: [u8; 8] = [0; 8];
static mut READ: usize = 0;
static mut LENGTH: usize = 0;
static mut DRAWN: bool = false;

pub fn init() {
    {
        let _guard = WriteGuard::acquire();
        unsafe {
            GRID = Some(terminal::Grid::default());
        }
    }
    reset_keys();
    let _ = crate::display::console_key();
    write(b"Minik command console\n");
}

pub fn size() -> Result<minik_abi::WinSize, i64> {
    let (width, height) = crate::display::console_dimensions().ok_or(minik_abi::UNAVAILABLE)?;
    let scale = if width >= 2560 && height >= 1600 { 2 } else { 1 };
    Ok(minik_abi::WinSize {
        cols: terminal::COLS as u16,
        rows: terminal::ROWS as u16,
        xpixel: (terminal::COLS * 10 * scale) as u16,
        ypixel: (terminal::ROWS * 20 * scale) as u16,
    })
}

pub fn reset_keys() {
    let _guard = WriteGuard::acquire();
    unsafe {
        KEYS = Some(terminal::Keyboard::default());
        READ = 0;
        LENGTH = 0;
        DRAWN = false;
    }
}

pub fn read() -> Option<u8> {
    if crate::display::console_dimensions().is_none() {
        return None;
    }
    unsafe {
        if READ < LENGTH {
            let byte = QUEUED[READ];
            READ += 1;
            return Some(byte);
        }
        let keys = KEYS.as_mut()?;
        for _ in 0..64 {
            let event = crate::display::console_key()?;
            if let crate::ps2_packet::Event::Key(code) = event {
                LENGTH = keys.key(code, &mut QUEUED);
                READ = 0;
                if LENGTH != 0 {
                    READ = 1;
                    return Some(QUEUED[0]);
                }
            } else if event == crate::ps2_packet::Event::Loss {
                *keys = terminal::Keyboard::default();
            }
        }
    }
    None
}

pub fn write(bytes: &[u8]) {
    let _guard = WriteGuard::acquire();
    let Some((width, height)) = crate::display::console_dimensions() else {
        return;
    };
    unsafe {
        let Some(grid) = GRID.as_mut() else { return };
        let before = grid.cells;
        for &byte in bytes {
            // Serial output uses LF; the native terminal needs a CR as well.
            if byte == b'\n' {
                grid.feed(b'\r', |_| {});
            }
            grid.feed(byte, |_| {});
        }
        let scale = if width >= 2560 && height >= 1600 {
            2
        } else {
            1
        };
        if !DRAWN {
            for y in 0..height {
                for x in 0..width {
                    crate::display::console_pixel(x, y, terminal::COLORS[0]);
                }
            }
        }
        for (index, cell) in grid.cells.iter().enumerate() {
            if DRAWN && *cell == before[index] {
                continue;
            }
            let fg = terminal::COLORS[cell.fg as usize];
            let bg = terminal::COLORS[cell.bg as usize];
            for y in 0..20 {
                for x in 0..10 {
                    let alpha = u32::from(font::coverage(cell.byte, 16, x, y));
                    let mut rgb = 0;
                    for shift in [0, 8, 16] {
                        let a = fg >> shift & 255;
                        let b = bg >> shift & 255;
                        rgb |= ((a * alpha + b * (255 - alpha) + 127) / 255) << shift;
                    }
                    for dy in 0..scale {
                        for dx in 0..scale {
                            crate::display::console_pixel(
                                ((16 + index % terminal::COLS * 10 + x) * scale + dx) as u64,
                                ((16 + index / terminal::COLS * 20 + y) * scale + dy) as u64,
                                rgb,
                            );
                        }
                    }
                }
            }
        }
        DRAWN = true;
    }
}
