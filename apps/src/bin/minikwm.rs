#![no_std]
#![no_main]
use core::fmt::Write;
use minik_apps::console::{Grid, Keyboard, COLORS, COLS, ROWS};
use minik_apps::wm::{glyph, Desktop, Rect};
use minik_user::{self as os, buffer::Buffer, display::Display};
minik_user::entry!(main);
#[path = "minikwm/browser.rs"]
mod browser;

struct Row<'a> {
    x: i32,
    y: i32,
    pixels: &'a mut [u32],
}
impl Row<'_> {
    fn small_text(&mut self, x: i32, y: i32, text: &str, color: u32) {
        if self.y < y || self.y >= y + 7 {
            return;
        }
        for (i, byte) in text.bytes().enumerate() {
            let bits = glyph(byte)[(self.y - y) as usize];
            for bit in 0..5 {
                if bits & (16 >> bit) != 0 {
                    self.rect(
                        Rect {
                            x: x + i as i32 * 6 + bit,
                            y: self.y,
                            w: 1,
                            h: 1,
                        },
                        color,
                    );
                }
            }
        }
    }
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
    terminal: Option<Grid>,
    terminal_status: Buffer<64>,
    browser: Option<browser::Browser>,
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
                if content.terminal.is_some() {
                    content.terminal_status.text()
                } else if content.browser.is_some() {
                    "F6: FOCUS  F10: CLOSE  /  NATIVE HTTP[S] BROWSER"
                } else {
                    "PS/2 MOUSE + KEYBOARD    ESC: EXIT"
                },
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
                    if id == 2 && content.terminal.is_some() {
                        COLORS[0]
                    } else {
                        0xe7eef1
                    },
                );
                let active = desktop.order[2] == id;
                row.rect(
                    Rect { h: 28, ..r },
                    if active { 0x167b80 } else { 0x435d70 },
                );
                row.text(
                    r.x + 12,
                    r.y + 8,
                    if id == 2 && content.terminal.is_some() {
                        "TERMINAL / NATIVE SH"
                    } else if id == 2 && content.browser.is_some() {
                        "BROWSER / NATIVE HTTP[S]"
                    } else {
                        ["SYSTEM SNAPSHOT", "FILES /DATA SNAPSHOT", "WELCOME"][id]
                    },
                    0xffffff,
                );
                if id == 2 {
                    if let Some(browser) = &content.browser {
                        browser.draw(&mut row, r, active);
                        continue;
                    }
                    if let Some(grid) = &content.terminal {
                        let cy = y - r.y - 34;
                        if (0..ROWS as i32 * 9).contains(&cy) {
                            let line = cy as usize / 9;
                            for col in 0..COLS {
                                let cell = grid.cells[line * COLS + col];
                                let cx = r.x + 10 + col as i32 * 6;
                                row.rect(
                                    Rect {
                                        x: cx,
                                        y,
                                        w: 6,
                                        h: 1,
                                    },
                                    COLORS[cell.bg as usize],
                                );
                                let bits = if cy % 9 < 7 {
                                    glyph(cell.byte)[cy as usize % 9]
                                } else {
                                    0
                                };
                                for bit in 0..5 {
                                    if bits & (16 >> bit) != 0 {
                                        row.rect(
                                            Rect {
                                                x: cx + bit,
                                                y,
                                                w: 1,
                                                h: 1,
                                            },
                                            COLORS[cell.fg as usize],
                                        );
                                    }
                                }
                                if active
                                    && grid.visible
                                    && grid.x == col
                                    && grid.y == line
                                    && cy % 9 == 8
                                {
                                    row.rect(
                                        Rect {
                                            x: cx,
                                            y,
                                            w: 5,
                                            h: 1,
                                        },
                                        COLORS[7],
                                    );
                                }
                            }
                        }
                        continue;
                    }
                }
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

// Keep large grid initialization temporaries off the live HTTP/TLS call stack.
#[inline(never)]
fn content(display: &Display) -> os::Result<Content> {
    let mut c = Content {
        mode: Buffer::default(),
        memory: Buffer::default(),
        files: core::array::from_fn(|_| Buffer::default()),
        file_count: 0,
        terminal: None,
        terminal_status: Buffer::default(),
        browser: None,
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

#[inline(never)]
fn prepare_terminal(c: &mut Content, d: &mut Desktop) -> os::Result<()> {
    c.terminal = Some(Grid::default());
    write!(c.terminal_status, "F6: FOCUS  F10: CLOSE  /  80X24 ASCII")
        .map_err(|_| os::TOO_LARGE)?;
    d.windows[2] = Rect {
        x: 64,
        y: 180,
        w: 504,
        h: 258,
    };
    Ok(())
}

fn flush_input(
    console: &os::graphical_console::Console,
    pending: &mut [u8; 4096],
    pending_len: &mut usize,
) -> os::Result<()> {
    if *pending_len != 0 {
        match console.input(&pending[..*pending_len]) {
            Ok(count) => {
                pending.copy_within(count..*pending_len, 0);
                *pending_len -= count;
            }
            Err(os::WOULD_BLOCK) => {}
            Err(error) => return Err(error),
        }
    }
    Ok(())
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
    let mut args = [0; os::MAX_ARGS];
    let args = os::args(&mut args)?;
    let term = args.split_whitespace().any(|arg| arg == "term");
    let browser_mode = args.split_whitespace().any(|arg| arg == "browser");
    if term && browser_mode {
        os::eprintln!("minikwm: choose term OR browser");
        return Err(os::INVALID);
    }
    let trace = args.split_whitespace().any(|arg| arg == "--trace");
    let mut c = content(&display)?;
    let mut d = Desktop::new(display.info.width as i32, display.info.height as i32);
    let console = if term {
        prepare_terminal(&mut c, &mut d)?;
        Some(os::graphical_console::Console::open()?)
    } else {
        None
    };
    if browser_mode {
        c.browser = Some(browser::Browser::new().map_err(|error| {
            os::eprintln!("browser: initialization: {}", error);
            os::UNAVAILABLE
        })?);
        d.windows[2] = Rect {
            x: 64,
            y: 128,
            w: 504,
            h: 300,
        };
        c.browser.as_mut().expect("browser").viewport(d.windows[2]);
    }
    let mut keyboard = Keyboard::default();
    let mut pending = [0u8; 4096];
    let mut pending_len = 0;
    let mut shell_exited = false;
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
        "minikwm: ready {}x{} focus={} pointer={},{} ({})",
        display.info.width,
        display.info.height,
        d.order[2],
        d.x,
        d.y,
        if term || browser_mode {
            "F10 exits"
        } else {
            "ESC exits"
        }
    );
    if let Some(console) = &console {
        os::println!(
            "terminal: ready pid={} grid=80x24 F6 focus / F10 exit",
            console.pid
        );
    }
    if browser_mode {
        os::println!("browser: ready Ctrl-L URL / F6 focus / F10 exit");
        if let Some(url) = args
            .split_whitespace()
            .skip_while(|arg| *arg != "browser")
            .nth(1)
            .filter(|arg| *arg != "--trace")
        {
            c.browser.as_mut().expect("browser").loading();
            render(&display, &d, &c, d.windows[2])?;
            c.browser.as_mut().expect("browser").initial(url);
            render(&display, &d, &c, d.windows[2])?;
        }
    }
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
                let mut bytes = [0; 8];
                let count = keyboard.key(event.key, &mut bytes);
                if (term || browser_mode) && event.key == 68 {
                    return Ok(());
                }
                if (term || browser_mode) && event.key == 64 {
                    let next = d.order[0];
                    d.focus(next);
                } else if browser_mode && d.order[2] == 2 {
                    let bytes = &bytes[..count];
                    if event.key & 128 == 0 && c.browser.as_ref().expect("browser").will_load(bytes)
                    {
                        c.browser.as_mut().expect("browser").loading();
                        render(&display, &d, &c, d.windows[2])?;
                    }
                    if c.browser.as_mut().expect("browser").key(event.key, bytes) {
                        dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
                    }
                } else if term && d.order[2] == 2 {
                    if !shell_exited && count != 0 {
                        if pending_len + count > pending.len() {
                            return Err(os::TOO_LARGE);
                        }
                        pending[pending_len..pending_len + count].copy_from_slice(&bytes[..count]);
                        pending_len += count;
                    }
                } else {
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
                }
            } else if event.kind == 2 {
                d.pointer(event.dx, event.dy, event.buttons);
                if browser_mode
                    && d.order[2] == 2
                    && buttons & 1 == 0
                    && event.buttons & 1 != 0
                    && c.browser
                        .as_mut()
                        .expect("browser")
                        .click(d.x, d.y, d.windows[2])
                {
                    dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
                }
            } else if event.kind == 3 {
                d.drag = None;
                d.buttons = 0;
                keyboard = Keyboard::default();
                if let Some(browser) = &mut c.browser {
                    browser.input_loss();
                    dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
                }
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
        if let Some(console) = &console {
            flush_input(console, &mut pending, &mut pending_len)?;
            let mut bytes = [0; 1024];
            let count = console.output(&mut bytes)?;
            if count != 0 {
                if trace {
                    os::write_all(2, &bytes[..count])?;
                }
                let grid = c.terminal.as_mut().expect("terminal grid");
                let unsupported = grid.unsupported;
                let mut overflow = false;
                for &byte in &bytes[..count] {
                    grid.feed(byte, |reply| {
                        if pending_len + reply.len() <= pending.len() {
                            pending[pending_len..pending_len + reply.len()].copy_from_slice(reply);
                            pending_len += reply.len();
                        } else {
                            overflow = true;
                        }
                    });
                }
                if overflow {
                    return Err(os::TOO_LARGE);
                }
                // DSR readers must receive replies before a synchronous framebuffer repaint.
                flush_input(console, &mut pending, &mut pending_len)?;
                if grid.unsupported != unsupported {
                    c.terminal_status = Buffer::default();
                    write!(
                        c.terminal_status,
                        "UNSUPPORTED ANSI: {} / F10: CLOSE",
                        grid.unsupported
                    )
                    .map_err(|_| os::TOO_LARGE)?;
                    os::eprintln!("terminal: unsupported ANSI count={}", grid.unsupported);
                    let footer = Rect {
                        x: 0,
                        y: display.info.height as i32 - 28,
                        w: display.info.width as i32,
                        h: 28,
                    };
                    dirty = Some(dirty.map_or(footer, |r| r.union(footer)));
                }
                dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
            }
            if !shell_exited {
                if let Some(status) = os::runtime::wait_poll(console.pid)? {
                    shell_exited = true;
                    c.terminal_status = Buffer::default();
                    write!(c.terminal_status, "SHELL EXIT {} / F10: CLOSE", status)
                        .map_err(|_| os::TOO_LARGE)?;
                    dirty = Some(dirty.map_or(
                        Rect {
                            x: 0,
                            y: display.info.height as i32 - 28,
                            w: display.info.width as i32,
                            h: 28,
                        },
                        |r| {
                            r.union(Rect {
                                x: 0,
                                y: display.info.height as i32 - 28,
                                w: display.info.width as i32,
                                h: 28,
                            })
                        },
                    ));
                    os::println!(
                        "terminal: shell exited status={} unsupported={}",
                        status,
                        c.terminal.as_ref().expect("grid").unsupported
                    );
                }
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
