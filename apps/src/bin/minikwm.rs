#![no_std]
#![no_main]
use core::fmt::Write;
use minik_apps::console::{Grid, Keyboard, COLORS, COLS, ROWS};
use minik_apps::ui;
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
        self.ui_text(x, y, text, color);
    }
    fn ui_text(&mut self, x: i32, y: i32, text: &str, color: u32) {
        if self.y < y || self.y >= y + 20 {
            return;
        }
        let mut cx = x;
        for byte in text.bytes() {
            for col in 0..20 {
                self.alpha(
                    cx + col,
                    color,
                    ui::ui_coverage(byte, col as usize, (self.y - y) as usize),
                );
            }
            cx += ui::ui_advance(byte);
            if cx >= self.x + self.pixels.len() as i32 {
                break;
            }
        }
    }
    /// ASCII grayscale glyphs. Measurement uses ui::text_advance/text_height at the same size.
    fn sized_text(&mut self, x: i32, y: i32, text: &str, color: u32, size: u16) {
        let height = ui::text_height(size);
        let width = ui::text_advance(size);
        if self.y < y || self.y >= y + height {
            return;
        }
        for (i, byte) in text.bytes().enumerate() {
            let cx = x + i as i32 * width;
            if cx >= self.x + self.pixels.len() as i32 {
                break;
            }
            if cx + width <= self.x {
                continue;
            }
            for col in 0..width {
                self.alpha(
                    cx + col,
                    color,
                    ui::coverage(byte, size, col as usize, (self.y - y) as usize),
                );
            }
        }
    }
    fn alpha(&mut self, x: i32, color: u32, alpha: u8) {
        if x >= self.x && x < self.x + self.pixels.len() as i32 {
            let pixel = &mut self.pixels[(x - self.x) as usize];
            *pixel = ui::blend(*pixel, color, alpha);
        }
    }
    fn rounded(&mut self, r: Rect, radius: i32, color: u32, alpha: u8) {
        if self.y < r.y || self.y >= r.y + r.h {
            return;
        }
        let radius = radius.min(r.w / 2).min(r.h / 2).max(1);
        let yy = (self.y - r.y).min(r.y + r.h - 1 - self.y);
        let dy = (radius - yy - 1).max(0);
        let mut inset = 0;
        while (radius - inset) * (radius - inset) + dy * dy > radius * radius {
            inset += 1;
        }
        for x in
            (r.x + inset).max(self.x)..(r.x + r.w - inset).min(self.x + self.pixels.len() as i32)
        {
            self.alpha(x, color, alpha);
        }
    }
    fn circle(&mut self, x: i32, y: i32, radius: i32, color: u32) {
        let dy = self.y - y;
        if dy.abs() > radius {
            return;
        }
        for xx in -radius..=radius {
            if xx * xx + dy * dy <= radius * radius {
                self.alpha(x + xx, color, 255);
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
    wallpaper: &'static [u8],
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
            let (pw, ph) = ui::wallpaper_size(content.wallpaper).expect("validated wallpaper");
            for (i, pixel) in row.pixels.iter_mut().enumerate() {
                *pixel = ui::wallpaper_pixel(
                    content.wallpaper,
                    pw,
                    (x as usize + i) * pw / width as usize,
                    y as usize * ph / height as usize,
                );
            }
            if desktop.fullscreen.is_none() {
                row.rect(
                    Rect {
                        x: 0,
                        y: 0,
                        w: width,
                        h: 40,
                    },
                    0x202127,
                );
                row.text(20, 9, "Minik", 0xf2f2f5);
                row.sized_text(100, 11, "Native desktop", 0xb5b7c5, 12);
                row.sized_text(width - 250, 11, "PS/2  |  Software RGB", 0xb5b7c5, 12);
                row.rect(
                    Rect {
                        x: 0,
                        y: height - 28,
                        w: width,
                        h: 28,
                    },
                    0x202127,
                );
                row.sized_text(
                    16,
                    height - 22,
                    if content.terminal.is_some() {
                        content.terminal_status.text()
                    } else if content.browser.is_some() {
                        "F6: FOCUS  F10: CLOSE  /  NATIVE HTTP[S] BROWSER"
                    } else {
                        "Drag title / Tab focus / F11 fullscreen / Esc exit"
                    },
                    0xb5b7c5,
                    12,
                );
            }
            for id in desktop.order {
                if desktop.hidden[id] || desktop.fullscreen.is_some_and(|current| current != id) {
                    continue;
                }
                let r = desktop.windows[id];
                let active = desktop.order[2] == id;
                for spread in [12, 8, 4] {
                    row.rounded(
                        Rect {
                            x: r.x - spread,
                            y: r.y - spread + 7,
                            w: r.w + spread * 2,
                            h: r.h + spread * 2,
                        },
                        16 + spread,
                        0,
                        if active { 24 } else { 16 },
                    );
                }
                row.rounded(r, 12, if active { 0x656775 } else { 0x3d3f49 }, 255);
                row.rounded(
                    Rect {
                        x: r.x + 1,
                        y: r.y + 1,
                        w: r.w - 2,
                        h: r.h - 2,
                    },
                    11,
                    if id == 2 && content.terminal.is_some() {
                        COLORS[0]
                    } else if id == 2 && content.browser.is_some() {
                        0xe7eef1
                    } else {
                        0x202127
                    },
                    255,
                );
                // Clip the title's lower edge; the outer window retains its round top corners.
                if y < r.y + ui::TITLE {
                    row.rounded(
                        Rect {
                            x: r.x + 1,
                            y: r.y + 1,
                            w: r.w - 2,
                            h: r.h - 2,
                        },
                        11,
                        if active { 0x363740 } else { 0x292a32 },
                        255,
                    );
                }
                row.rect(
                    Rect {
                        x: r.x + 1,
                        y: r.y + 39,
                        w: r.w - 2,
                        h: 1,
                    },
                    0x434550,
                );
                for (index, color) in [0xff665d, 0xeeb94b, 0x52c783].into_iter().enumerate() {
                    row.circle(r.x + 20 + index as i32 * 22, r.y + 20, 6, color);
                }
                row.sized_text(r.x + 16, r.y + 12, "x", 0x612825, 8);
                row.sized_text(r.x + 38, r.y + 12, "-", 0x6c5120, 8);
                row.sized_text(r.x + 60, r.y + 12, "+", 0x235936, 8);
                row.text(
                    r.x + 96,
                    r.y + 9,
                    if id == 2 && content.terminal.is_some() {
                        "Terminal"
                    } else if id == 2 && content.browser.is_some() {
                        "Browser"
                    } else {
                        ["System snapshot", "Files /data", "Welcome"][id]
                    },
                    if active { 0xf1f1f5 } else { 0xb2b3bd },
                );
                if id == 2 {
                    if let Some(browser) = &content.browser {
                        browser.draw(&mut row, r, active);
                        continue;
                    }
                    if let Some(grid) = &content.terminal {
                        let cy = y - r.y - 48;
                        if (0..ROWS as i32 * 20).contains(&cy) {
                            let line = cy as usize / 20;
                            for col in 0..COLS {
                                let cell = grid.cells[line * COLS + col];
                                let cx = r.x + 16 + col as i32 * 10;
                                row.rect(
                                    Rect {
                                        x: cx,
                                        y,
                                        w: 10,
                                        h: 1,
                                    },
                                    COLORS[cell.bg as usize],
                                );
                                for bit in 0..10 {
                                    row.alpha(
                                        cx + bit,
                                        COLORS[cell.fg as usize],
                                        ui::coverage(cell.byte, 16, bit as usize, cy as usize % 20),
                                    );
                                }
                                if active
                                    && grid.visible
                                    && grid.x == col
                                    && grid.y == line
                                    && cy % 20 >= 18
                                {
                                    row.rect(
                                        Rect {
                                            x: cx,
                                            y,
                                            w: 10,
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
                        "Limine framebuffer",
                        content.mode.text(),
                        content.memory.text(),
                        "Software RGB renderer",
                        "Display protocol v1",
                        "Native x86_64",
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
                        "Your native Minik desktop",
                        "Drag a title to move",
                        "Click or Tab to focus",
                        "Dock restores windows",
                        "Red closes / yellow hides",
                        "Green expands / restores",
                        "",
                    ],
                };
                for (i, line) in lines.iter().enumerate() {
                    // Bound text to the client width; this is a label, not a terminal.
                    let max = ((r.w - 32) / 10) as usize;
                    let truncated = line.chars().count() > max;
                    let shown = if truncated { max - 3 } else { max };
                    let end = line
                        .char_indices()
                        .nth(shown)
                        .map_or(line.len(), |(n, _)| n);
                    let ty = r.y + 56 + i as i32 * 24;
                    if ty + 20 > r.y + r.h - 12 {
                        break;
                    }
                    row.text(r.x + 16, ty, &line[..end], 0xd4d5de);
                    if truncated {
                        row.text(r.x + 16 + shown as i32 * 10, ty, "...", 0xd4d5de);
                    }
                }
            }
            if desktop.fullscreen.is_none() {
                let dock = Rect {
                    x: width / 2 - 118,
                    y: height - 100,
                    w: 236,
                    h: 64,
                };
                row.rounded(
                    Rect {
                        x: dock.x - 1,
                        y: dock.y - 1,
                        w: dock.w + 2,
                        h: dock.h + 2,
                    },
                    17,
                    0x8a8b9a,
                    180,
                );
                row.rounded(dock, 16, 0x242630, 235);
                for id in 0..3 {
                    let icon = Rect {
                        x: dock.x + 16 + id as i32 * 72,
                        y: dock.y + 8,
                        w: 48,
                        h: 44,
                    };
                    row.rounded(icon, 10, [0x6c659c, 0x477e95, 0x3d414e][id], 255);
                    match id {
                        0 => {
                            for n in 0..3 {
                                row.rect(
                                    Rect {
                                        x: icon.x + 12 + n * 9,
                                        y: icon.y + 28 - n * 6,
                                        w: 5,
                                        h: 6 + n * 6,
                                    },
                                    0xf0edf8,
                                );
                            }
                        }
                        1 => {
                            row.rounded(
                                Rect {
                                    x: icon.x + 9,
                                    y: icon.y + 16,
                                    w: 30,
                                    h: 20,
                                },
                                3,
                                0xc1e5ef,
                                255,
                            );
                            row.rect(
                                Rect {
                                    x: icon.x + 10,
                                    y: icon.y + 11,
                                    w: 13,
                                    h: 6,
                                },
                                0xc1e5ef,
                            );
                        }
                        _ => row.text(icon.x + 9, icon.y + 10, ">_", 0xe5e6ef),
                    }
                    if !desktop.hidden[id] {
                        row.circle(
                            icon.x + 24,
                            dock.y + 58,
                            2,
                            if desktop.order[2] == id {
                                0xc8baff
                            } else {
                                0x9a9da9
                            },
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
        wallpaper: ui::WALLPAPER,
    };
    let mem = os::memory_info()?;
    write!(
        c.mode,
        "{} x {} / pitch {}",
        display.info.width, display.info.height, display.info.pitch
    )
    .map_err(|_| os::TOO_LARGE)?;
    write!(
        c.memory,
        "{} / {} free pages",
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
    write!(
        c.terminal_status,
        "F6 focus / F10 close / F11 fullscreen / 80x24 ASCII"
    )
    .map_err(|_| os::TOO_LARGE)?;
    d.windows[2] = Rect {
        x: 144,
        y: 124,
        w: 832,
        h: 548,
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

fn report_memory(stage: &str) -> os::Result<()> {
    let memory = os::runtime::memory_info()?;
    os::println!(
        "minikwm: memory stage={} aggregate-owned={} (syscall195)",
        stage,
        memory.process_owned_frames
    );
    for index in 0..16 {
        if let Some(process) = os::runtime::process_info(index)? {
            let end = process
                .name
                .iter()
                .position(|b| *b == 0)
                .unwrap_or(process.name.len());
            let name = core::str::from_utf8(&process.name[..end]).map_err(|_| os::INVALID)?;
            os::println!(
                "minikwm: process pid={} owned={} name={} (syscall193)",
                process.pid,
                process.owned_frames,
                name
            );
        }
    }
    Ok(())
}

fn run() -> os::Result<()> {
    let display = Display::acquire()?;
    if display.info.width < 1024
        || display.info.height < 768
        || display.info.width > 16384
        || display.info.height > 16384
    {
        os::eprintln!(
            "minikwm: actual mode {}x{} unsupported (need 1024x768..16384x16384)",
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
    if let Some(path) = args
        .split_whitespace()
        .skip_while(|arg| *arg != "--wallpaper")
        .nth(1)
    {
        // Bound the resident photo below the existing 512-page process budget, including TLS BSS.
        let capacity: usize = 8 + 320 * 200 * 2;
        let pointer = os::allocate_pages(capacity.div_ceil(os::PAGE_SIZE))?;
        // Exclusive process-owned pages are retired by the existing process cleanup.
        let data = unsafe { core::slice::from_raw_parts_mut(pointer, capacity) };
        let mut read = || -> os::Result<usize> {
            if path == "-" {
                return Err(os::INVALID);
            }
            let input = os::text::Input::open(Some(path))?;
            let mut count = 0;
            while count < capacity {
                let end = (count + 4096).min(capacity);
                let n = input.read(&mut data[count..end])?;
                if n == 0 {
                    break;
                }
                count += n;
            }
            if count == capacity && input.read(&mut [0; 1])? != 0 {
                return Err(os::TOO_LARGE);
            }
            Ok(count)
        };
        let count = read().map_err(|error| {
            os::eprintln!("minikwm: wallpaper {}: {}", path, os::error_message(error));
            error
        })?;
        let data = &data[..count];
        if !ui::wallpaper_size(data).is_some_and(|(w, h)| w <= 320 && h <= 200) {
            os::eprintln!("minikwm: wallpaper: need exact MWP1 RGB565, 1..320 x 1..200");
            return Err(os::INVALID);
        }
        c.wallpaper = data;
    } else if args.split_whitespace().any(|arg| arg == "--wallpaper") {
        os::eprintln!("minikwm: --wallpaper requires a native MWP1 file path");
        return Err(os::INVALID);
    }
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
            x: 100,
            y: 96,
            w: (display.info.width as i32 - 200).min(1080),
            h: (display.info.height as i32 - 200).min(600),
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
    if trace {
        report_memory("ready")?;
    }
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
            .filter(|arg| !arg.starts_with("--"))
        {
            c.browser.as_mut().expect("browser").loading();
            render(&display, &d, &c, d.windows[2])?;
            c.browser.as_mut().expect("browser").initial(url);
            render(&display, &d, &c, d.windows[2])?;
        }
    }
    loop {
        let previous_fullscreen = d.fullscreen;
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
                if event.key == 87 {
                    d.toggle_fullscreen();
                    dirty = Some(Rect {
                        x: 0,
                        y: 0,
                        w: display.info.width as i32,
                        h: display.info.height as i32,
                    });
                } else if (term || browser_mode) && event.key == 64 {
                    let next = d.order[0];
                    d.focus(next);
                } else if browser_mode && d.order[2] == 2 {
                    let bytes = &bytes[..count];
                    let loading = event.key & 128 == 0
                        && c.browser.as_ref().expect("browser").will_load(bytes);
                    if loading {
                        c.browser.as_mut().expect("browser").loading();
                        render(&display, &d, &c, d.windows[2])?;
                    }
                    if c.browser.as_mut().expect("browser").key(event.key, bytes) {
                        dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
                    }
                    if trace && loading {
                        report_memory("after-fetch")?;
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
                if buttons & 1 == 0 && d.buttons & 1 != 0 {
                    let mut chrome = false;
                    let dock_x = display.info.width as i32 / 2 - 118;
                    let dock_y = display.info.height as i32 - 100;
                    for id in 0..3 {
                        if d.fullscreen.is_some() {
                            break;
                        }
                        if (Rect {
                            x: dock_x + 16 + id as i32 * 72,
                            y: dock_y + 8,
                            w: 48,
                            h: 44,
                        })
                        .contains(d.x, d.y)
                        {
                            d.focus(id);
                            chrome = true;
                        }
                    }
                    let id = d.order[2];
                    let r = d.windows[id];
                    if !d.hidden[id] && d.y >= r.y + 10 && d.y < r.y + 30 {
                        let control = (d.x - r.x - 10) / 22;
                        if d.x >= r.x + 10 && d.x < r.x + 76 {
                            chrome = true;
                            match control {
                                0 if id == 2 => return Ok(()),
                                0 | 1 => d.minimize(id),
                                2 => d.zoom(id),
                                _ => {}
                            }
                        }
                    }
                    if browser_mode && d.order[2] == 2 && !d.hidden[2] && !chrome {
                        c.browser
                            .as_mut()
                            .expect("browser")
                            .click(d.x, d.y, d.windows[2]);
                    }
                    dirty = Some(Rect {
                        x: 0,
                        y: 0,
                        w: display.info.width as i32,
                        h: display.info.height as i32,
                    });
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
            if browser_mode && (old[2].w != d.windows[2].w || old[2].h != d.windows[2].h) {
                c.browser.as_mut().expect("browser").viewport(d.windows[2]);
                dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
            }
            let mut changed = cursor.union(d.cursor());
            for id in 0..3 {
                if old[id] != d.windows[id] || focus != d.order[2] {
                    let shadow = |r: Rect| Rect {
                        x: r.x - 12,
                        y: r.y - 12,
                        w: r.w + 24,
                        h: r.h + 31,
                    };
                    changed = changed.union(shadow(old[id])).union(shadow(d.windows[id]));
                }
            }
            dirty = Some(dirty.map_or(changed, |r| r.union(changed)));
            if focus != d.order[2] {
                let dock = Rect {
                    x: display.info.width as i32 / 2 - 120,
                    y: display.info.height as i32 - 102,
                    w: 240,
                    h: 68,
                };
                dirty = Some(dirty.expect("changed").union(dock));
            }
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
            // Coalesce bounded output bursts and answer each DSR before a synchronous repaint.
            for _ in 0..16 {
                let mut bytes = [0; 1024];
                let count = console.output(&mut bytes)?;
                if count == 0 {
                    break;
                }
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
        if previous_fullscreen != d.fullscreen {
            os::println!(
                "minikwm: fullscreen={} frame complete",
                d.fullscreen.is_some()
            );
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
