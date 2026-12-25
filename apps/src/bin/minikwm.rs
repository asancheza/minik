#![no_std]
#![no_main]
use core::fmt::Write;
use minik_apps::wm::{glyph, Desktop, Rect};
use minik_user::{self as os, buffer::Buffer, display::Display};
minik_user::entry!(main);

struct Row<'a> {
    x: i32,
    y: i32,
    pixels: &'a mut [u32],
}
impl Row<'_> {
    fn rect(&mut self, r: Rect, color: u32) {
        if self.y < r.y || self.y >= r.y + r.h {
            return;
        }
        let start = r.x.max(self.x);
        let end = (r.x + r.w).min(self.x + self.pixels.len() as i32);
        if start < end {
            self.pixels[(start - self.x) as usize..(end - self.x) as usize].fill(color);
        }
    }
    fn text(&mut self, x: i32, y: i32, text: &str, color: u32) {
        if self.y < y || self.y >= y + 14 {
            return;
        }
        let row = ((self.y - y) / 2) as usize;
        for (i, c) in text.bytes().enumerate() {
            let bits = glyph(c)[row];
            for col in 0..5 {
                if bits & (16 >> col) != 0 {
                    self.rect(
                        Rect {
                            x: x + i as i32 * 12 + col * 2,
                            y,
                            w: 2,
                            h: 14,
                        },
                        color,
                    );
                }
            }
        }
    }
}

struct Content {
    mode: Buffer<64>,
    memory: Buffer<64>,
    files: [Buffer<64>; 7],
    file_count: usize,
}

fn render(display: &Display, desktop: &Desktop, content: &Content, dirty: Rect) -> os::Result<()> {
    let mut pixels = [0u32; 1024];
    let width = display.info.width as i32;
    let height = display.info.height as i32;
    let left = dirty.x.max(0);
    let right = (dirty.x + dirty.w).min(width);
    for y in dirty.y.max(0)..(dirty.y + dirty.h).min(height) {
        let mut x = left;
        while x < right {
            let count = (right - x).min(1024) as usize;
            let mut row = Row {
                x,
                y,
                pixels: &mut pixels[..count],
            };
            row.pixels.fill(0x102d3c);
            row.rect(
                Rect {
                    x: 0,
                    y: 0,
                    w: width,
                    h: 36,
                },
                0x091b29,
            );
            row.text(18, 11, "MINIKWM / NATIVE DESKTOP", 0x8fe6dc);
            row.rect(
                Rect {
                    x: 0,
                    y: height - 28,
                    w: width,
                    h: 28,
                },
                0x091b29,
            );
            row.text(
                16,
                height - 21,
                "PS/2 MOUSE + KEYBOARD    ESC: EXIT",
                0xb8cdda,
            );
            for id in desktop.order {
                let r = desktop.windows[id];
                row.rect(
                    Rect {
                        x: r.x + 5,
                        y: r.y + 5,
                        ..r
                    },
                    0x081b25,
                );
                row.rect(r, 0x96aebb);
                row.rect(
                    Rect {
                        x: r.x + 2,
                        y: r.y + 28,
                        w: r.w - 4,
                        h: r.h - 30,
                    },
                    0xe7eef1,
                );
                let active = desktop.order[2] == id;
                row.rect(
                    Rect { h: 28, ..r },
                    if active { 0x167b80 } else { 0x435d70 },
                );
                row.text(
                    r.x + 12,
                    r.y + 8,
                    ["SYSTEM SNAPSHOT", "FILES /DATA SNAPSHOT", "WELCOME"][id],
                    0xffffff,
                );
                let lines: [&str; 7] = match id {
                    0 => [
                        "LIMINE FRAMEBUFFER",
                        content.mode.text(),
                        content.memory.text(),
                        "CPU SOFTWARE DRAWING",
                        "PROTOCOL V1 / RGB SPANS",
                        "ROOT DISPLAY LEASE",
                        "",
                    ],
                    1 => core::array::from_fn(|i| {
                        if i < content.file_count {
                            content.files[i].text()
                        } else {
                            ""
                        }
                    }),
                    _ => [
                        "DRAG TITLE BARS TO MOVE",
                        "CLICK A WINDOW TO FOCUS",
                        "TAB: CYCLE WINDOWS",
                        "ARROWS: MOVE FOCUS",
                        "ESC: RETURN TO SERIAL",
                        "NO TERMINAL / PTY IN V1",
                        "",
                    ],
                };
                for (i, line) in lines.iter().enumerate() {
                    // Bound text to the client width; this is a label, not a terminal.
                    let max = ((r.w - 24) / 12) as usize;
                    let truncated = line.chars().count() > max;
                    let shown = if truncated { max - 3 } else { max };
                    let end = line
                        .char_indices()
                        .nth(shown)
                        .map_or(line.len(), |(n, _)| n);
                    row.text(r.x + 12, r.y + 42 + i as i32 * 24, &line[..end], 0x153448);
                    if truncated {
                        row.text(
                            r.x + 12 + shown as i32 * 12,
                            r.y + 42 + i as i32 * 24,
                            "...",
                            0x153448,
                        );
                    }
                }
            }
            let c = desktop.cursor();
            for dy in 0..18 {
                row.rect(
                    Rect {
                        x: c.x,
                        y: c.y + dy,
                        w: (dy / 2 + 1).min(11),
                        h: 1,
                    },
                    0x04121b,
                );
                if dy > 1 {
                    row.rect(
                        Rect {
                            x: c.x + 1,
                            y: c.y + dy,
                            w: (dy / 2 - 1).clamp(0, 8),
                            h: 1,
                        },
                        0xffffff,
                    );
                }
            }
            display.span(x as u64, y as u64, row.pixels)?;
            x += count as i32;
        }
    }
    Ok(())
}

fn content(display: &Display) -> os::Result<Content> {
    let mut c = Content {
        mode: Buffer::default(),
        memory: Buffer::default(),
        files: core::array::from_fn(|_| Buffer::default()),
        file_count: 0,
    };
    let mem = os::memory_info()?;
    write!(
        c.mode,
        "{}X{} PITCH {}",
        display.info.width, display.info.height, display.info.pitch
    )
    .map_err(|_| os::TOO_LARGE)?;
    write!(
        c.memory,
        "FREE {} / {} PAGES",
        mem.free_pages, mem.total_pages
    )
    .map_err(|_| os::TOO_LARGE)?;
    for i in 0..7 {
        let Some(entry) = os::read_dir("/data", i)? else {
            break;
        };
        let len = entry
            .name
            .iter()
            .position(|b| *b == 0)
            .unwrap_or(entry.name.len());
        let name = core::str::from_utf8(&entry.name[..len]).map_err(|_| os::INVALID)?;
        if i == 6 {
            write!(c.files[i], "(MORE ENTRIES)").map_err(|_| os::TOO_LARGE)?;
        } else {
            if entry.kind == 1 {
                c.files[i].write_char('/').map_err(|_| os::TOO_LARGE)?;
            }
            for ch in name.chars() {
                c.files[i]
                    .write_char(if ch.is_ascii_graphic() || ch == ' ' {
                        ch
                    } else {
                        '?'
                    })
                    .map_err(|_| os::TOO_LARGE)?;
            }
        }
        c.file_count += 1;
    }
    if c.file_count == 0 {
        write!(c.files[0], "(EMPTY DIRECTORY)").map_err(|_| os::TOO_LARGE)?;
        c.file_count = 1;
    }
    Ok(c)
}

fn run() -> os::Result<()> {
    let display = Display::acquire()?;
    if display.info.width < 640
        || display.info.height < 480
        || display.info.width > 16384
        || display.info.height > 16384
    {
        os::eprintln!(
            "minikwm: actual mode {}x{} unsupported (need 640x480..16384x16384)",
            display.info.width,
            display.info.height
        );
        return Err(os::UNAVAILABLE);
    }
    let c = content(&display)?;
    let mut d = Desktop::new(display.info.width as i32, display.info.height as i32);
    render(
        &display,
        &d,
        &c,
        Rect {
            x: 0,
            y: 0,
            w: display.info.width as i32,
            h: display.info.height as i32,
        },
    )?;
    os::println!(
        "minikwm: ready {}x{} focus={} pointer={},{} (ESC exits)",
        display.info.width,
        display.info.height,
        d.order[2],
        d.x,
        d.y
    );
    loop {
        let mut dirty: Option<Rect> = None;
        for _ in 0..32 {
            let Some(event) = display.input()? else {
                break;
            };
            let old = d.windows;
            let cursor = d.cursor();
            let focus = d.order[2];
            let buttons = d.buttons;
            if event.kind == 1 {
                match event.key {
                    1 => return Ok(()),
                    15 => {
                        let next = d.order[0];
                        d.focus(next);
                    }
                    0x14b => d.move_window(d.order[2], -12, 0),
                    0x14d => d.move_window(d.order[2], 12, 0),
                    0x148 => d.move_window(d.order[2], 0, -12),
                    0x150 => d.move_window(d.order[2], 0, 12),
                    _ => {}
                }
            } else if event.kind == 2 {
                d.pointer(event.dx, event.dy, event.buttons);
            } else if event.kind == 3 {
                d.drag = None;
                d.buttons = 0;
                os::eprintln!(
                    "minikwm: input loss count={} (drag cancelled)",
                    event.errors
                );
            }
            let mut changed = cursor.union(d.cursor());
            for id in 0..3 {
                if old[id] != d.windows[id] || focus != d.order[2] {
                    let shadow = |r: Rect| Rect {
                        w: r.w + 5,
                        h: r.h + 5,
                        ..r
                    };
                    changed = changed.union(shadow(old[id])).union(shadow(d.windows[id]));
                }
            }
            dirty = Some(dirty.map_or(changed, |r| r.union(changed)));
            if focus != d.order[2]
                || (buttons & 1 != 0 && d.buttons & 1 == 0)
                || (event.kind == 1 && old != d.windows)
            {
                let id = d.order[2];
                os::println!(
                    "minikwm: focus={} window={},{} pointer={},{} buttons={} errors={}",
                    id,
                    d.windows[id].x,
                    d.windows[id].y,
                    d.x,
                    d.y,
                    d.buttons,
                    event.errors
                );
            }
        }
        if let Some(dirty) = dirty {
            render(&display, &d, &c, dirty)?;
        }
        os::thread::sleep_ms(4)?;
    }
}

fn main() -> i32 {
    match run() {
        Ok(()) => {
            os::println!("minikwm: stopped");
            0
        }
        Err(code) => {
            os::eprintln!("minikwm: {} ({})", os::error_message(code), code);
            1
        }
    }
}
