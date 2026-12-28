#![no_std]
#![no_main]
use core::fmt::Write;
use minik_apps::console::{Grid, Keyboard, COLORS, COLS, ROWS};
use minik_apps::graphical_games::{GameKey, MinesWidget, Painter, TetrisWidget};
use minik_apps::ui;
use minik_apps::wm::{glyph, App, Desktop, Rect};
use minik_user::{self as os, buffer::Buffer, display::Display};
minik_user::entry!(main);
#[path = "minikwm/browser.rs"]
mod browser;
#[path = "minikwm/desktop_apps.rs"]
mod desktop_apps;
#[path = "minikwm/launcher.rs"]
mod launcher;
#[path = "minikwm/mail.rs"]
mod mail;
#[path = "minikwm/menu.rs"]
mod menu;
#[path = "minikwm/trash.rs"]
mod trash;
#[path = "minikwm/video.rs"]
mod video;
#[path = "minikwm/widgets.rs"]
mod widgets;

struct Output<'a> {
    lease: &'a Display,
    info: os::DisplayInfo,
    gpu: Option<(os::graphics::Compositor<'a>, os::GpuTexture)>,
}
impl<'a> Output<'a> {
    fn open(lease: &'a Display, args: &str, scale: i32) -> os::Result<Self> {
        let mut output = Self {
            lease,
            info: lease.info,
            gpu: None,
        };
        if !args.split_whitespace().any(|arg| arg == "--gpu") {
            return Ok(output);
        }
        let size = args
            .split_whitespace()
            .skip_while(|arg| *arg != "--gpu-mode")
            .nth(1);
        let (width, height) = match size {
            Some(value) => {
                let (w, h) = value.split_once('x').ok_or(os::INVALID)?;
                (
                    w.parse::<u64>().map_err(|_| os::INVALID)?,
                    h.parse::<u64>().map_err(|_| os::INVALID)?,
                )
            }
            None if args.split_whitespace().any(|arg| arg == "--gpu-mode") => {
                return Err(os::INVALID)
            }
            None if scale == 2 => (2560, 1600),
            None => (lease.info.width, lease.info.height),
        };
        if width == 0 || height == 0 || width > 2560 || height > 2560 {
            return Err(os::INVALID);
        }
        let opened = (|| {
            let gpu = os::graphics::Compositor::open_at(lease, width, height)?;
            let texture = gpu.create(width, height)?;
            Ok((gpu, texture))
        })();
        match opened {
            Ok(pair) => {
                output.info.width = width;
                output.info.height = height;
                output.gpu = Some(pair);
                os::println!(
                    "minikwm: VirGL native scanout {}x{}; CPU-rasterized UI in one GPU quad",
                    width,
                    height
                );
            }
            Err(error) => {
                os::eprintln!(
                    "minikwm: GPU {} ({}); CPU fallback uses actual {}x{} Limine",
                    os::error_message(error),
                    error,
                    lease.info.width,
                    lease.info.height
                );
            }
        }
        Ok(output)
    }
    fn input(&self) -> os::Result<Option<os::DisplayInput>> {
        self.lease.input()
    }
    fn span(&self, x: u64, y: u64, pixels: &mut [u32]) -> os::Result<()> {
        if let Some((gpu, texture)) = &self.gpu {
            for pixel in pixels.iter_mut() {
                *pixel |= 0xff000000;
            }
            gpu.upload(texture.handle, x, y, pixels)
        } else {
            self.lease.span(x, y, pixels)
        }
    }
    fn present(&self) -> os::Result<()> {
        if let Some((gpu, texture)) = &self.gpu {
            gpu.present(
                0,
                &[os::GpuLayer {
                    handle: texture.handle,
                    source_width: texture.width,
                    source_height: texture.height,
                    width: texture.width,
                    height: texture.height,
                    ..os::GpuLayer::default()
                }],
            )?;
        }
        Ok(())
    }
    fn verify(&self, desktop: &Desktop, scale: i32) -> os::Result<()> {
        let Some((gpu, _)) = &self.gpu else {
            return Ok(());
        };
        let r = desktop.windows[desktop.order[2]];
        for (x, y, expected) in [
            Some((8, 8, 0x202127)),
            (!desktop.hidden[desktop.order[2]]).then_some((
                (r.x + 100) * scale,
                (r.y + 4) * scale,
                0x363740,
            )),
            Some((desktop.x * scale, desktop.y * scale, 0x04121b)),
        ]
        .into_iter()
        .flatten()
        {
            let mut pixel = [0];
            gpu.readback(x as u64, y as u64, &mut pixel)?;
            if pixel[0] & 0xffffff != expected {
                os::eprintln!(
                    "minikwm: GPU pixel {},{} actual={:06x} expected={:06x}",
                    x,
                    y,
                    pixel[0] & 0xffffff,
                    expected
                );
                return Err(os::INVALID);
            }
        }
        if desktop.hidden[desktop.order[2]] {
            os::println!("minikwm: native GPU menu/cursor pixels verified (no client visible)");
        } else {
            os::println!("minikwm: native GPU menu/window/cursor pixels verified");
        }
        Ok(())
    }
}

impl Painter for Row<'_> {
    fn fill(&mut self, rect: Rect, color: u32) {
        self.rect(rect, color);
    }
    fn text(&mut self, x: i32, y: i32, text: &str, color: u32, size: u16) {
        self.sized_text(x, y, text, color, size);
    }
}
fn game_rect(r: Rect) -> Rect {
    Rect {
        x: r.x + 12,
        y: r.y + 48,
        w: r.w - 24,
        h: r.h - 60,
    }
}
fn game_key(code: u64, bytes: &[u8]) -> Option<GameKey> {
    if code & 128 != 0 && code < 256 {
        return None;
    }
    match code {
        0x14b => Some(GameKey::Left),
        0x14d => Some(GameKey::Right),
        0x148 => Some(GameKey::Up),
        0x150 => Some(GameKey::Down),
        _ => match bytes {
            b"r" => Some(GameKey::Restart),
            b"p" => Some(GameKey::Pause),
            b"f" => Some(GameKey::Flag),
            b" " => Some(GameKey::Drop),
            b"\r" => Some(GameKey::Reveal),
            _ => None,
        },
    }
}

struct Row<'a> {
    x: i32,
    y: i32,
    physical_y: i32,
    scale: i32,
    large_font: &'static [u8],
    inter2: &'static [u8],
    pixels: &'a mut [u32],
}
impl Row<'_> {
    fn client(&mut self, r: Rect, paint: impl FnOnce(&mut Row<'_>)) {
        if self.y < r.y + 40 || self.y >= r.y + r.h - 1 {
            return;
        }
        let left = ((r.x + 1) * self.scale).max(self.x);
        let right = ((r.x + r.w - 1) * self.scale).min(self.x + self.pixels.len() as i32);
        if left >= right {
            return;
        }
        let begin = (left - self.x) as usize;
        let end = (right - self.x) as usize;
        let mut row = Row {
            x: left,
            y: self.y,
            physical_y: self.physical_y,
            scale: self.scale,
            large_font: self.large_font,
            inter2: self.inter2,
            pixels: &mut self.pixels[begin..end],
        };
        paint(&mut row);
    }
    fn small_text(&mut self, x: i32, y: i32, text: &str, color: u32) {
        if self.scale == 2 {
            self.sized_text(x, y, text, color, 8);
            return;
        }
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
        let start = (r.x * self.scale).max(self.x);
        let end = ((r.x + r.w) * self.scale).min(self.x + self.pixels.len() as i32);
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
            for col in 0..20 * self.scale {
                self.physical_alpha(
                    cx * self.scale + col,
                    color,
                    ui::ui_scaled_coverage(
                        byte,
                        self.scale,
                        self.inter2,
                        col as usize,
                        (self.physical_y - y * self.scale) as usize,
                    ),
                );
            }
            cx += ui::ui_advance(byte);
            if cx * self.scale >= self.x + self.pixels.len() as i32 {
                break;
            }
        }
    }
    /// Grayscale glyphs. Measurement and iteration use Unicode scalar boundaries.
    fn sized_text(&mut self, x: i32, y: i32, text: &str, color: u32, size: u16) {
        self.bitmap_text(x, y, text, color, size, false);
    }
    fn web_text(&mut self, x: i32, y: i32, text: &str, color: u32, size: u16) {
        self.bitmap_text(x, y, text, color, size, true);
    }
    fn bitmap_text(&mut self, x: i32, y: i32, text: &str, color: u32, size: u16, web: bool) {
        let height = if web {
            ui::web_text_height(size)
        } else {
            ui::text_height(size)
        };
        let width = if web {
            ui::web_text_advance(size)
        } else {
            ui::text_advance(size)
        };
        if self.y < y || self.y >= y + height {
            return;
        }
        for (i, character) in text.chars().enumerate() {
            let cx = x + i as i32 * width;
            if cx * self.scale >= self.x + self.pixels.len() as i32 {
                break;
            }
            if (cx + width) * self.scale <= self.x {
                continue;
            }
            for col in 0..width * self.scale {
                self.physical_alpha(
                    cx * self.scale + col,
                    color,
                    (if web {
                        ui::web_character_coverage
                    } else {
                        ui::character_coverage
                    })(
                        character,
                        size,
                        self.scale,
                        self.large_font,
                        col as usize,
                        (self.physical_y - y * self.scale) as usize,
                    ),
                );
            }
        }
    }
    fn alpha(&mut self, x: i32, color: u32, alpha: u8) {
        for offset in 0..self.scale {
            self.physical_alpha(x * self.scale + offset, color, alpha);
        }
    }
    fn physical_alpha(&mut self, x: i32, color: u32, alpha: u8) {
        if x >= self.x && x < self.x + self.pixels.len() as i32 {
            let pixel = &mut self.pixels[(x - self.x) as usize];
            if alpha == 255 {
                *pixel = color;
            } else if alpha != 0 {
                *pixel = ui::blend(*pixel, color, alpha);
            }
        }
    }
    fn rounded(&mut self, r: Rect, radius: i32, color: u32, alpha: u8) {
        let Some((left, right)) = self.rounded_span(r, radius) else {
            return;
        };
        for x in left.max(self.x / self.scale)
            ..right.min((self.x + self.pixels.len() as i32 + self.scale - 1) / self.scale)
        {
            self.alpha(x, color, alpha);
        }
    }
    fn rounded_span(&self, r: Rect, radius: i32) -> Option<(i32, i32)> {
        if r.w <= 0 || r.h <= 0 || self.y < r.y || self.y >= r.y + r.h {
            return None;
        }
        let radius = radius.min(r.w / 2).min(r.h / 2).max(0);
        let yy = (self.y - r.y).min(r.y + r.h - 1 - self.y);
        let dy = (radius - yy - 1).max(0);
        let mut inset = 0;
        while (radius - inset) * (radius - inset) + dy * dy > radius * radius {
            inset += 1;
        }
        Some((r.x + inset, r.x + r.w - inset))
    }
    fn rounded_border(&mut self, r: Rect, radius: i32, stroke: i32, color: u32, alpha: u8) {
        let Some((left, right)) = self.rounded_span(r, radius) else {
            return;
        };
        let inner = self.rounded_span(
            Rect {
                x: r.x + stroke,
                y: r.y + stroke,
                w: r.w - stroke * 2,
                h: r.h - stroke * 2,
            },
            (radius - stroke).max(0),
        );
        for x in left.max(self.x / self.scale)
            ..right.min((self.x + self.pixels.len() as i32 + self.scale - 1) / self.scale)
        {
            if inner.is_none_or(|(left, right)| x < left || x >= right) {
                self.alpha(x, color, alpha);
            }
        }
    }
    fn circle(&mut self, x: i32, y: i32, radius: i32, color: u32) {
        let dy = self.physical_y - y * self.scale;
        let radius = radius * self.scale;
        if dy.abs() > radius {
            return;
        }
        for xx in -radius..=radius {
            if xx * xx + dy * dy <= radius * radius {
                self.physical_alpha(x * self.scale + xx, color, 255);
            }
        }
    }
}

struct Content {
    terminal: Option<Grid>,
    terminal_status: Buffer<64>,
    terminal_exited: bool,
    browser: Option<browser::Browser>,
    wallpaper: &'static [u8],
    scale: i32,
    files_app: desktop_apps::Files,
    settings: desktop_apps::Settings,
    wallpaper_dimensions: (usize, usize),
    mines: Option<MinesWidget>,
    tetris: Option<TetrisWidget>,
    large_font: &'static [u8],
    inter2: &'static [u8],
    mail: Option<&'static mut mail::Mail>,
    video: Option<video::Video>,
    launcher: launcher::Launcher,
    menu: menu::Menu,
    widgets: widgets::Widgets,
    app_rects: [Rect; 8],
}
impl Drop for Content {
    fn drop(&mut self) {
        if let Some(mail) = &mut self.mail {
            unsafe {
                core::ptr::drop_in_place(&mut **mail);
            }
        }
    }
}
struct ContentArena(&'static mut Content);
impl core::ops::Deref for ContentArena {
    type Target = Content;
    fn deref(&self) -> &Content {
        self.0
    }
}
impl core::ops::DerefMut for ContentArena {
    fn deref_mut(&mut self) -> &mut Content {
        self.0
    }
}
impl Drop for ContentArena {
    fn drop(&mut self) {
        unsafe {
            core::ptr::drop_in_place(self.0);
        }
    }
}

fn opaque_window_span(r: Rect, y: i32, scale: i32) -> Option<(i32, i32)> {
    if y < r.y || y >= r.y + r.h {
        return None;
    }
    let inset = if y - r.y < 12 || r.y + r.h - 1 - y < 12 {
        12
    } else {
        0
    };
    Some(((r.x + inset) * scale, (r.x + r.w - inset) * scale))
}
fn render(
    display: &Output<'_>,
    desktop: &Desktop,
    content: &Content,
    dirty: Rect,
) -> os::Result<()> {
    let mut pixels = [0u32; 960];
    let scale = content.scale;
    let width = display.info.width as i32 / scale;
    let height = display.info.height as i32 / scale;
    let left = dirty.x.max(0) * scale;
    let right = (dirty.x + dirty.w).min(width) * scale;
    let (pw, ph) = content.wallpaper_dimensions;
    let mut wallpaper_row = [0u16; 2560];
    for physical_y in dirty.y.max(0) * scale..(dirty.y + dirty.h).min(height) * scale {
        let y = physical_y / scale;
        if !content.wallpaper.is_empty() {
            ui::wallpaper_row(
                content.wallpaper,
                pw,
                physical_y as usize * ph / display.info.height as usize,
                &mut wallpaper_row,
            );
        }
        let background = ui::blend(
            0x36476d,
            0x19142f,
            (physical_y as u64 * 255 / display.info.height) as u8,
        );
        let mut x = left;
        while x < right {
            let mut end = (x + 960).min(right);
            // Opaque coverage boundaries avoid rasterizing obscured clients while dragging.
            for id in desktop.order.into_iter().rev() {
                if desktop.hidden[id] || desktop.fullscreen.is_some_and(|current| current != id) {
                    continue;
                }
                if let Some((a, b)) = opaque_window_span(desktop.windows[id], y, scale) {
                    if x >= a && x < b {
                        end = end.min(b);
                        break;
                    }
                    if x < a {
                        end = end.min(a);
                    }
                }
            }
            let count = (end - x) as usize;
            let mut row = Row {
                x,
                y,
                physical_y,
                scale,
                large_font: content.large_font,
                inter2: content.inter2,
                pixels: &mut pixels[..count],
            };
            for (i, pixel) in row.pixels.iter_mut().enumerate() {
                *pixel = if content.wallpaper.is_empty() {
                    background
                } else {
                    ui::rgb565(wallpaper_row[(x as usize + i) * pw / display.info.width as usize])
                };
            }
            if desktop.fullscreen.is_none() {
                if !desktop.order.iter().any(|id| {
                    !desktop.hidden[*id]
                        && opaque_window_span(desktop.windows[*id], y, scale)
                            .is_some_and(|(a, b)| x >= a && end <= b)
                }) {
                    content
                        .widgets
                        .draw(&mut row, width, content.settings.prefs.accent_color());
                }
                row.rect(
                    Rect {
                        x: 0,
                        y: 0,
                        w: width,
                        h: 40,
                    },
                    0x202127,
                );
                if !content.widgets.draw_header(&mut row, width) {
                    row.sized_text(
                        width - 250,
                        11,
                        if display.gpu.is_some() {
                            "PS/2  |  VirGL scanout"
                        } else {
                            "PS/2  |  Software RGB"
                        },
                        0xb5b7c5,
                        12,
                    );
                }
                if content.settings.prefs.footer {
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
                        if desktop.apps[2] == App::Terminal {
                            content.terminal_status.text()
                        } else if desktop.apps[2] == App::Browser {
                            "F6: FOCUS  F10: CLOSE  /  NATIVE HTTP[S] BROWSER"
                        } else {
                            "F1 Applications / F6 focus / F11 fullscreen / F10 quit"
                        },
                        0xb5b7c5,
                        12,
                    );
                }
            }
            for (position, id) in desktop.order.into_iter().enumerate() {
                if desktop.hidden[id] || desktop.fullscreen.is_some_and(|current| current != id) {
                    continue;
                }
                if desktop.order[position + 1..].iter().any(|next| {
                    !desktop.hidden[*next]
                        && !desktop.fullscreen.is_some_and(|current| current != *next)
                        && opaque_window_span(desktop.windows[*next], y, scale)
                            .is_some_and(|(a, b)| x >= a && end <= b)
                }) {
                    continue;
                }
                let r = desktop.windows[id];
                let active = desktop.order[2] == id;
                // Opaque window pixels replace the entire shadow beneath them.
                if !opaque_window_span(r, y, scale).is_some_and(|(a, b)| x >= a && end <= b) {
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
                    if id == 2 && desktop.apps[id] == App::Terminal {
                        COLORS[0]
                    } else if id == 2 && desktop.apps[id] == App::Browser {
                        0xe7eef1
                    } else if content.settings.prefs.light {
                        0xf3f5f9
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
                    desktop.apps[id].title(),
                    if active { 0xf1f1f5 } else { 0xb2b3bd },
                );
                if id == 0 {
                    row.client(r, |row| content.settings.draw(row, r));
                    continue;
                }
                if id == 1 {
                    row.client(r, |row| {
                        content.files_app.draw(row, r, content.settings.prefs)
                    });
                    continue;
                }
                if id == 2 {
                    if let Some(video) = content
                        .video
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Video)
                    {
                        row.client(r, |row| video.draw(row, r));
                        continue;
                    }
                    if let Some(mail) = content
                        .mail
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Mail)
                    {
                        row.client(r, |row| mail.draw(row, r, content.settings.prefs));
                        continue;
                    }
                    if let Some(game) = content
                        .mines
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Mines)
                    {
                        row.client(r, |row| game.draw(row, game_rect(r)));
                        continue;
                    }
                    if let Some(game) = content
                        .tetris
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Tetris)
                    {
                        row.client(r, |row| game.draw(row, game_rect(r)));
                        continue;
                    }
                    if let Some(browser) = content
                        .browser
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Browser)
                    {
                        browser.draw(&mut row, r, active);
                        continue;
                    }
                    if let Some(grid) = content
                        .terminal
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Terminal)
                    {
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
                                if cell.byte != b' ' {
                                    for bit in 0..10 * scale {
                                        row.physical_alpha(
                                            cx * scale + bit,
                                            COLORS[cell.fg as usize],
                                            ui::coverage(
                                                cell.byte,
                                                16 * scale as u16,
                                                bit as usize,
                                                (physical_y - (r.y + 48) * scale) as usize
                                                    % (20 * scale) as usize,
                                            ),
                                        );
                                    }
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
                let lines: [&str; 7] = [
                    "Your native Minik desktop",
                    "Drag a title to move",
                    "Click or Tab to focus",
                    "Dock restores windows",
                    "Red closes / yellow hides",
                    "Green expands / restores",
                    "",
                ];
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
                let dock = launcher::dock(width, height);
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
                row.rounded(dock, 16, 0x242630, 178);
                for (index, app) in launcher::DOCK.iter().enumerate() {
                    let item = launcher::dock_item(width, height, index);
                    let icon = Rect {
                        x: item.x + (item.w - 44) / 2,
                        y: item.y,
                        w: 44,
                        h: 44,
                    };
                    row.rounded(icon, 10, 0x394150, 255);
                    let label = if let Some(app) = app {
                        launcher::icon_draw(&mut row, *app, icon);
                        if *app == App::Mines {
                            "Mines"
                        } else {
                            app.title()
                        }
                    } else {
                        launcher::grid_icon(&mut row, icon);
                        "Apps"
                    };
                    let label_size = if item.w < 64 { 8 } else { 12 };
                    let label_width = label.len() as i32 * ui::text_advance(label_size);
                    row.sized_text(
                        item.x + (item.w - label_width) / 2,
                        item.y + 46,
                        label,
                        0xe5e6ef,
                        label_size,
                    );
                    if let Some(id) =
                        app.and_then(|app| desktop.apps.iter().position(|current| *current == app))
                    {
                        if !desktop.hidden[id] {
                            row.circle(
                                item.x + item.w / 2,
                                item.y + 64,
                                2,
                                if desktop.order[2] == id {
                                    0xc8baff
                                } else {
                                    0x9a9da9
                                },
                            );
                        }
                    } else if app.is_none() && content.launcher.open {
                        row.circle(item.x + item.w / 2, item.y + 64, 2, 0xc8baff);
                    }
                }
            }
            content.launcher.draw(&mut row);
            if desktop.fullscreen.is_none() {
                let id = desktop.order[2];
                content
                    .menu
                    .draw(&mut row, desktop.apps[id], !desktop.hidden[id]);
            }
            draw_cursor(&mut row, desktop);
            display.span(x as u64, physical_y as u64, row.pixels)?;
            x += count as i32;
        }
    }
    display.present()
}
#[derive(Default)]
struct VideoPerformance {
    decode_ms: u64,
    scale_submit_ms: u64,
    compose_ms: u64,
    present_ms: u64,
    frames: u64,
    cursor_paints: u64,
    poll_playing_ms: u64,
    poll_paused_ms: u64,
    max_decode_ms: u64,
}
fn draw_cursor(row: &mut Row<'_>, desktop: &Desktop) {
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
}
fn render_video_frame(
    display: &Output<'_>,
    desktop: &Desktop,
    content: &Content,
) -> os::Result<(u64, u64)> {
    let started = os::monotonic_ms()?;
    let video = content.video.as_ref().expect("video");
    let window = desktop.windows[2];
    let image = video.picture(window);
    let scale = content.scale;
    let left = (image.x * scale).max(0);
    let right = ((image.x + image.w) * scale).min(display.info.width as i32);
    let mut pixels = [0u32; 960];
    for y in (image.y * scale).max(0)..((image.y + image.h) * scale).min(display.info.height as i32)
    {
        let mut x = left;
        while x < right {
            let count = (right - x).min(960) as usize;
            let mut row = Row {
                x,
                y: y / scale,
                physical_y: y,
                scale,
                large_font: content.large_font,
                inter2: content.inter2,
                pixels: &mut pixels[..count],
            };
            video.draw_frame(&mut row, window);
            draw_cursor(&mut row, desktop);
            display.span(x as u64, y as u64, row.pixels)?;
            x += count as i32;
        }
    }
    let submitted = os::monotonic_ms()?;
    display.present()?;
    Ok((
        submitted.saturating_sub(started),
        os::monotonic_ms()?.saturating_sub(submitted),
    ))
}

// Keep large grid initialization temporaries off the live HTTP/TLS call stack.
#[inline(never)]
fn content(display: &Output<'_>, scale: i32) -> os::Result<ContentArena> {
    let pages = core::mem::size_of::<Content>().div_ceil(os::PAGE_SIZE);
    let pointer = os::allocate_pages(pages)?.cast::<Content>();
    // Initialize in place: even None's Browser payload otherwise retains a large stack temporary.
    unsafe {
        core::ptr::addr_of_mut!((*pointer).terminal).write(None);
        core::ptr::addr_of_mut!((*pointer).terminal_status).write(Buffer::default());
        core::ptr::addr_of_mut!((*pointer).terminal_exited).write(false);
        core::ptr::addr_of_mut!((*pointer).browser).write(None);
        core::ptr::addr_of_mut!((*pointer).wallpaper).write(&[]);
        core::ptr::addr_of_mut!((*pointer).scale).write(scale);
        core::ptr::addr_of_mut!((*pointer).files_app).write(desktop_apps::Files::new());
        core::ptr::addr_of_mut!((*pointer).settings).write(desktop_apps::Settings::new(
            display.info.width,
            display.info.height,
            scale,
        ));
        core::ptr::addr_of_mut!((*pointer).wallpaper_dimensions).write((0, 0));
        core::ptr::addr_of_mut!((*pointer).mines).write(None);
        core::ptr::addr_of_mut!((*pointer).tetris).write(None);
        core::ptr::addr_of_mut!((*pointer).large_font).write(&[]);
        core::ptr::addr_of_mut!((*pointer).inter2).write(&[]);
        core::ptr::addr_of_mut!((*pointer).mail).write(None);
        core::ptr::addr_of_mut!((*pointer).video).write(None);
        core::ptr::addr_of_mut!((*pointer).launcher).write(launcher::Launcher::new(
            false,
            display.info.width as i32 / scale,
            display.info.height as i32 / scale,
        ));
        core::ptr::addr_of_mut!((*pointer).menu).write(menu::Menu::default());
        core::ptr::addr_of_mut!((*pointer).widgets).write(widgets::Widgets::default());
        core::ptr::addr_of_mut!((*pointer).app_rects).write(
            [Rect {
                x: 0,
                y: 0,
                w: 0,
                h: 0,
            }; 8],
        );
        Ok(ContentArena(&mut *pointer))
    }
}

#[inline(never)]
fn prepare_terminal(c: &mut Content, d: &mut Desktop) -> os::Result<()> {
    c.terminal = Some(Grid::default());
    c.terminal_status = Buffer::default();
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

#[inline(never)]
fn load_resource(path: &str, length: usize) -> os::Result<&'static [u8]> {
    let pointer = os::allocate_pages(length.div_ceil(os::PAGE_SIZE))?;
    let data = unsafe { core::slice::from_raw_parts_mut(pointer, length) };
    let input = os::text::Input::open(Some(path))?;
    let mut at = 0;
    while at < data.len() {
        let end = (at + 4096).min(data.len());
        let count = input.read(&mut data[at..end])?;
        if count == 0 {
            return Err(os::INVALID);
        }
        at += count;
    }
    if input.read(&mut [0; 1])? != 0 {
        return Err(os::TOO_LARGE);
    }
    Ok(data)
}
struct AppOptions<'a> {
    profile: bool,
    video_file: &'a str,
    credit: &'a str,
    repeat: bool,
    mail_client: &'a str,
}
#[inline(never)]
fn open_application(
    app: App,
    c: &mut Content,
    d: &mut Desktop,
    console: &mut Option<os::graphical_console::Console>,
    options: &AppOptions<'_>,
    display: &Output<'_>,
) -> os::Result<()> {
    let old_rect = d.windows[2];
    if app == App::Terminal && c.terminal_exited {
        *console = None;
        c.terminal = None;
        c.terminal_exited = false;
    }
    let existing = match app {
        App::Files | App::Settings => true,
        App::Browser => c.browser.is_some(),
        App::Video => c.video.is_some(),
        App::Mines => c.mines.is_some(),
        App::Tetris => c.tetris.is_some(),
        App::Mail => c.mail.is_some(),
        App::Terminal => console.is_some(),
        App::Welcome => return Err(os::INVALID),
    };
    if !existing {
        match app {
            App::Browser => {
                c.browser = Some(browser::Browser::new(options.profile, c.scale).map_err(
                    |error| {
                        os::eprintln!("applications: Browser initialization: {}", error);
                        if let os::http::Error::System(errno) = error {
                            errno
                        } else {
                            os::UNAVAILABLE
                        }
                    },
                )?)
            }
            App::Video => {
                if !options.profile {
                    return Err(os::NO_MEMORY);
                }
                c.video = Some(video::Video::new(
                    options.video_file,
                    options.credit,
                    options.repeat,
                )?);
            }
            App::Mines => c.mines = Some(MinesWidget::new(os::monotonic_ms()?)),
            App::Tetris => c.tetris = Some(TetrisWidget::new(os::monotonic_ms()?)),
            App::Mail => c.mail = Some(mail::Mail::new(options.mail_client)?),
            App::Terminal => {
                prepare_terminal(c, d)?;
                d.windows[2] = old_rect;
                *console = Some(os::graphical_console::Console::open()?);
                os::println!(
                    "terminal: ready pid={} grid=80x24 F6 focus / F10 exit",
                    console.as_ref().expect("terminal").pid
                );
            }
            _ => {}
        }
    }
    if let Some(fullscreen) = d.fullscreen {
        d.zoom(fullscreen);
    }
    if let Some(index) = launcher::APPS.iter().position(|app| *app == d.apps[2]) {
        c.app_rects[index] = d.windows[2];
    }
    if app == App::Settings {
        d.open_app(0, app);
    } else if app == App::Files {
        d.open_app(1, app);
    } else {
        let default = match app {
            App::Mines | App::Tetris => Rect {
                x: 100,
                y: 96,
                w: 600,
                h: 580,
            },
            App::Mail => Rect {
                x: 100,
                y: 96,
                w: 840,
                h: 600,
            },
            App::Terminal => Rect {
                x: 144,
                y: 124,
                w: 832,
                h: 548,
            },
            App::Browser => Rect {
                x: 100,
                y: 96,
                w: (display.info.width as i32 / c.scale - 200).min(1080),
                h: (display.info.height as i32 / c.scale - 200).min(600),
            },
            _ => Rect {
                x: 100,
                y: 96,
                w: 720,
                h: 560,
            },
        };
        let index = launcher::APPS
            .iter()
            .position(|value| *value == app)
            .expect("implemented app");
        d.windows[2] = if c.app_rects[index].w != 0 {
            c.app_rects[index]
        } else {
            default
        };
        d.open_app(2, app);
        if app == App::Browser {
            c.browser.as_mut().expect("browser").viewport(d.windows[2]);
        }
        if app == App::Video && !existing {
            render(display, d, c, d.windows[2])?;
            c.video.as_mut().expect("video").load();
        }
    }
    c.launcher.clear();
    os::println!("applications: opened {} existing={}", app.title(), existing);
    Ok(())
}

fn menu_action(
    action: menu::Action,
    c: &mut Content,
    d: &mut Desktop,
    console: &mut Option<os::graphical_console::Console>,
    options: &AppOptions<'_>,
    display: &Output<'_>,
) -> os::Result<bool> {
    use menu::Action;
    let id = d.order[2];
    let before = d.windows[2];
    match action {
        Action::Applications => {
            c.launcher.open = !c.launcher.open;
            os::println!(
                "applications: menu={} selected={}",
                c.launcher.open,
                c.launcher.selected
            );
        }
        Action::Settings => open_application(App::Settings, c, d, console, options, display)?,
        Action::Hide => {
            d.minimize(id);
            os::println!("menu: hidden={} app={}", d.hidden[id], d.apps[id].title());
        }
        Action::Zoom => {
            d.focus(id);
            d.zoom(id);
            os::println!(
                "menu: zoom={},{} {}x{}",
                d.windows[id].x,
                d.windows[id].y,
                d.windows[id].w,
                d.windows[id].h
            );
        }
        Action::Fullscreen => d.toggle_fullscreen(),
        Action::Next => d.focus(d.order[0]),
        Action::Desktop => {
            for id in 0..3 {
                d.minimize(id);
            }
        }
        Action::Widgets => c.widgets.visible = !c.widgets.visible,
        Action::Compose => {
            d.focus(id);
            c.mail.as_mut().ok_or(os::UNAVAILABLE)?.compose_message();
        }
        Action::Key(key, bytes) => {
            d.focus(id);
            if id == 0 {
                c.settings.key(key, bytes);
            } else if id == 1 {
                c.files_app.key(key, bytes);
            } else {
                match d.apps[id] {
                    App::Browser => {
                        let browser = c.browser.as_mut().ok_or(os::UNAVAILABLE)?;
                        if browser.will_load(bytes) {
                            browser.loading();
                            render(
                                display,
                                d,
                                c,
                                Rect {
                                    x: 0,
                                    y: 0,
                                    w: display.info.width as i32 / c.scale,
                                    h: display.info.height as i32 / c.scale,
                                },
                            )?;
                        }
                        c.browser
                            .as_mut()
                            .expect("browser")
                            .key(u64::from(key), bytes);
                    }
                    App::Video => {
                        c.video.as_mut().ok_or(os::UNAVAILABLE)?.key(
                            u64::from(key),
                            bytes,
                            os::monotonic_ms()?,
                        );
                    }
                    App::Mines | App::Tetris => {
                        let key = game_key(u64::from(key), bytes).ok_or(os::INVALID)?;
                        let now = os::monotonic_ms()?;
                        if d.apps[id] == App::Mines {
                            c.mines.as_mut().ok_or(os::UNAVAILABLE)?.key(key, now);
                        } else {
                            c.tetris.as_mut().ok_or(os::UNAVAILABLE)?.key(key, now);
                        }
                    }
                    _ => return Err(os::UNAVAILABLE),
                }
            }
        }
        Action::Quit => return Ok(true),
        Action::Cancel | Action::ConfirmQuit => (),
    }
    if d.apps[2] == App::Browser && (before.w != d.windows[2].w || before.h != d.windows[2].h) {
        c.browser
            .as_mut()
            .ok_or(os::UNAVAILABLE)?
            .viewport(d.windows[2]);
    }
    Ok(false)
}

fn run() -> os::Result<()> {
    let lease = Display::acquire()?;
    let display = &lease;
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
    let apps_mode = args
        .split_whitespace()
        .any(|arg| arg == "apps" || arg == "--applications");
    let scale = match args
        .split_whitespace()
        .skip_while(|arg| *arg != "--scale")
        .nth(1)
    {
        None if args.split_whitespace().any(|arg| arg == "--scale") => return Err(os::INVALID),
        None | Some("1") => 1,
        Some("2") => 2,
        _ => return Err(os::INVALID),
    };
    let display = Output::open(&lease, args, scale)?;
    if display.info.width / (scale as u64) < 1024 || display.info.height / (scale as u64) < 768 {
        os::eprintln!("minikwm: scale2 needs >=2048x1536 physical pixels; no viewer zoom");
        return Err(os::UNAVAILABLE);
    }
    let width = display.info.width as i32 / scale;
    let height = display.info.height as i32 / scale;
    let desktop_profile = args
        .split_whitespace()
        .any(|arg| arg == "--desktop-profile");
    if desktop_profile {
        os::memory::limit(2048)?;
        os::println!(
            "minikwm: opt-in desktop self-quota=2048 pages; kernel/global defaults unchanged"
        );
    }
    let mut c = content(&display, scale)?;
    c.launcher.open = apps_mode;
    c.widgets.visible = apps_mode;
    let options = AppOptions {
        profile: desktop_profile,
        video_file: args
            .split_whitespace()
            .skip_while(|arg| *arg != "--video-file")
            .nth(1)
            .unwrap_or("/data/earth.mpg"),
        credit: args
            .split_whitespace()
            .skip_while(|arg| *arg != "--media-credit")
            .nth(1)
            .unwrap_or(""),
        repeat: args.split_whitespace().any(|arg| arg == "--loop"),
        mail_client: args
            .split_whitespace()
            .skip_while(|arg| *arg != "--mail-client")
            .nth(1)
            .unwrap_or(""),
    };
    if scale == 2 {
        if !desktop_profile {
            os::eprintln!(
                "minikwm: scale2 requires explicit --desktop-profile and disk mono-large.bin"
            );
            return Err(os::INVALID);
        }
        let path = args
            .split_whitespace()
            .skip_while(|arg| *arg != "--font-large")
            .nth(1)
            .unwrap_or("/data/mono-large.bin");
        c.large_font = load_resource(path, ui::LARGE_FONT_BYTES)?;
        c.inter2 = load_resource("/data/inter-gray-32.bin", 76000)?;
    }
    if let Some(path) = args
        .split_whitespace()
        .skip_while(|arg| *arg != "--wallpaper")
        .nth(1)
    {
        // Bound the resident photo below the existing 512-page process budget, including TLS BSS.
        let capacity: usize = if desktop_profile {
            1024 * 1024
        } else {
            8 + 320 * 200 * 2
        };
        let stat = os::control::stat(path)?;
        let capacity = (stat.size as usize).min(capacity);
        if stat.size == 0 || stat.size as usize > capacity {
            return Err(os::TOO_LARGE);
        }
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
        let dimensions =
            ui::wallpaper_size(data).filter(|(w, h)| desktop_profile || (*w <= 320 && *h <= 200));
        let Some(dimensions) = dimensions else {
            os::eprintln!("minikwm: wallpaper: exact MWP1 or opt-in <=1MiB MWP2 required");
            return Err(os::INVALID);
        };
        c.wallpaper = data;
        c.wallpaper_dimensions = dimensions;
    } else if args.split_whitespace().any(|arg| arg == "--wallpaper") {
        os::eprintln!("minikwm: --wallpaper requires a native MWP1 file path");
        return Err(os::INVALID);
    }
    let mut d = Desktop::new(width, height);
    if apps_mode {
        d.hidden = [true; 3];
    }
    d.windows[0] = Rect {
        x: 30,
        y: 64,
        w: 720,
        h: 490,
    };
    d.windows[1] = Rect {
        x: width - 700,
        y: 110,
        w: 660,
        h: 548,
    };
    let settings_mode = args.split_whitespace().any(|arg| arg == "settings");
    let files_mode = args.split_whitespace().any(|arg| arg == "files");
    let mines_mode = args.split_whitespace().any(|arg| arg == "mines");
    let tetris_mode = args.split_whitespace().any(|arg| arg == "tetris");
    let mail_mode = args.split_whitespace().any(|arg| arg == "mail");
    let mut manager = apps_mode;
    let video_mode = args
        .split_whitespace()
        .any(|arg| arg == "video" || arg == "--media");
    if [
        term,
        browser_mode,
        mines_mode,
        tetris_mode,
        mail_mode,
        video_mode,
    ]
    .into_iter()
    .filter(|v| *v)
    .count()
        > 1
    {
        os::eprintln!("minikwm: choose one client mode");
        return Err(os::INVALID);
    }
    if mines_mode || tetris_mode {
        let now = os::monotonic_ms()?;
        if mines_mode {
            c.mines = Some(MinesWidget::new(now));
        }
        if tetris_mode {
            c.tetris = Some(TetrisWidget::new(now));
        }
        d.windows[2] = Rect {
            x: 100,
            y: 96,
            w: 600,
            h: 580,
        };
        d.open_app(2, if mines_mode { App::Mines } else { App::Tetris });
    }
    if mail_mode {
        let id = args
            .split_whitespace()
            .skip_while(|arg| *arg != "--mail-client")
            .nth(1)
            .unwrap_or("");
        c.mail = Some(mail::Mail::new(id)?);
        d.windows[2] = Rect {
            x: 100,
            y: 96,
            w: 840,
            h: 600,
        };
        d.open_app(2, App::Mail);
    }
    if video_mode {
        if !desktop_profile {
            os::eprintln!(
                "video: explicit --desktop-profile required for bounded decoder/frame arenas"
            );
            return Err(os::INVALID);
        }
        let source = args
            .split_whitespace()
            .skip_while(|arg| *arg != "video" && *arg != "--media")
            .nth(1)
            .filter(|path| !path.starts_with("--"))
            .ok_or(os::INVALID)?;
        let credit = args
            .split_whitespace()
            .skip_while(|arg| *arg != "--media-credit")
            .nth(1)
            .unwrap_or("");
        c.video = Some(video::Video::new(
            source,
            credit,
            args.split_whitespace().any(|arg| arg == "--loop"),
        )?);
        d.windows[2] = Rect {
            x: 100,
            y: 96,
            w: 720,
            h: 560,
        };
        d.open_app(2, App::Video);
    }
    if settings_mode {
        d.focus(0);
    }
    if files_mode {
        d.focus(1);
    }
    let mut console = if term {
        prepare_terminal(&mut c, &mut d)?;
        d.open_app(2, App::Terminal);
        Some(os::graphical_console::Console::open()?)
    } else {
        None
    };
    if browser_mode {
        d.open_app(2, App::Browser);
        c.browser = Some(
            browser::Browser::new(desktop_profile, c.scale).map_err(|error| {
                os::eprintln!("browser: initialization: {}", error);
                os::UNAVAILABLE
            })?,
        );
        d.windows[2] = Rect {
            x: 100,
            y: 96,
            w: (width - 200).min(1080),
            h: (height - 200).min(600),
        };
        c.browser.as_mut().expect("browser").viewport(d.windows[2]);
    }
    let mut keyboard = Keyboard::default();
    let mut pending = [0u8; 4096];
    let mut pending_len = 0;
    let mut pointer_remainder = (0i64, 0i64);
    c.widgets.sample(os::monotonic_ms()?, trace)?;
    render(
        &display,
        &d,
        &c,
        Rect {
            x: 0,
            y: 0,
            w: width,
            h: height,
        },
    )?;
    if trace {
        report_memory("ready")?;
    }
    display.verify(&d, scale)?;
    os::println!(
        "minikwm: scale={} logical={}x{} native-font={}px",
        scale,
        width,
        height,
        16 * scale
    );
    if mines_mode || tetris_mode {
        let r = game_rect(d.windows[2]);
        os::println!(
            "game: ready {} content={},{},{},{} scale={}",
            if mines_mode { "mines" } else { "tetris" },
            r.x,
            r.y,
            r.w,
            r.h,
            scale
        );
    }
    if mail_mode {
        os::println!("mail: ready; no account connected; native provider configuration required");
    }
    if video_mode {
        os::println!("video: loading in existing desktop window2");
        c.video.as_mut().expect("video").load();
        render(&display, &d, &c, d.windows[2])?;
        if trace {
            report_memory("video-loaded")?;
        }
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
    if apps_mode {
        os::println!("applications: ready F1/menu; 8 actual native frontends; state retained");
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
    let mut video_controls = 0u64;
    let mut performance = VideoPerformance::default();
    let mut last_poll = os::monotonic_ms()?;
    loop {
        let poll = os::monotonic_ms()?;
        let interval = poll.saturating_sub(last_poll);
        last_poll = poll;
        if c.video.as_ref().is_some_and(video::Video::playing) {
            performance.poll_playing_ms = performance.poll_playing_ms.max(interval);
        } else {
            performance.poll_paused_ms = performance.poll_paused_ms.max(interval);
        }
        let previous_fullscreen = d.fullscreen;
        let mut dirty: Option<Rect> = None;
        let cursor_start = d.cursor();
        let mut only_cursor = true;
        let mut pointer_event = false;
        for _ in 0..32 {
            let Some(event) = display.input()? else {
                break;
            };
            let old = d.windows;
            let cursor = d.cursor();
            let focus = d.order[2];
            let buttons = d.buttons;
            let preferences_before = c.settings.prefs;
            if event.kind == 1 {
                only_cursor = false;
                let mut bytes = [0; 8];
                let count = keyboard.key(event.key, &mut bytes);
                if event.key == 68 {
                    return Ok(());
                }
                if event.key == 59 {
                    c.menu.close();
                } else if event.key == 60 || c.menu.open.is_some() {
                    if event.key & 128 != 0 {
                        continue;
                    }
                    manager = true;
                    if d.fullscreen.is_some() {
                        d.toggle_fullscreen();
                        if d.apps[2] == App::Browser {
                            c.browser
                                .as_mut()
                                .ok_or(os::UNAVAILABLE)?
                                .viewport(d.windows[2]);
                        }
                    }
                    let app = d.apps[d.order[2]];
                    if let Some(action) = c.menu.key(event.key, app) {
                        match menu_action(action, &mut c, &mut d, &mut console, &options, &display)
                        {
                            Ok(true) => return Ok(()),
                            Ok(false) => (),
                            Err(error) => c.launcher.error(app, error),
                        }
                    }
                    if c.menu.open.is_some() {
                        c.launcher.open = false;
                    }
                    dirty = Some(Rect {
                        x: 0,
                        y: 0,
                        w: width,
                        h: height,
                    });
                    if trace {
                        os::println!(
                            "menu: open={:?} app={} confirm={}",
                            c.menu.open,
                            app.title(),
                            c.menu.confirming()
                        );
                    }
                    continue;
                }
                if event.key == 59 || c.launcher.open {
                    manager = true;
                    let before = (c.launcher.open, c.launcher.selected);
                    let app = c.launcher.key(event.key, &bytes[..count]);
                    if let Some(app) = app {
                        if let Err(error) =
                            open_application(app, &mut c, &mut d, &mut console, &options, &display)
                        {
                            c.launcher.error(app, error);
                        }
                    }
                    if before != (c.launcher.open, c.launcher.selected) || app.is_some() {
                        let area = if app.is_some() {
                            Rect {
                                x: 0,
                                y: 0,
                                w: width,
                                h: height,
                            }
                        } else if before.0 && c.launcher.open {
                            c.launcher
                                .item(before.1)
                                .union(c.launcher.item(c.launcher.selected))
                        } else {
                            let bounds = c.launcher.bounds();
                            Rect {
                                x: bounds.x,
                                y: bounds.y,
                                w: bounds.w + 4,
                                h: bounds.h + 6,
                            }
                            .union(launcher::dock(width, height))
                        };
                        dirty = Some(dirty.map_or(area, |previous| previous.union(area)));
                        if trace {
                            os::println!(
                                "applications: menu={} selected={}",
                                c.launcher.open,
                                c.launcher.selected
                            );
                        }
                    }
                    continue;
                }
                if event.key == 87 {
                    d.toggle_fullscreen();
                    dirty = Some(Rect {
                        x: 0,
                        y: 0,
                        w: width,
                        h: height,
                    });
                } else if event.key == 64
                    || (matches!(
                        d.apps[d.order[2]],
                        App::Welcome | App::Files | App::Settings
                    ) && event.key == 15)
                {
                    let next = d.order[0];
                    d.focus(next);
                } else if d.hidden[d.order[2]] {
                    continue;
                } else if d.order[2] == 0 {
                    if event.key == 1 && !manager {
                        return Ok(());
                    }
                    c.settings.key(event.key as u16, &bytes[..count]);
                    dirty = Some(Rect {
                        x: 0,
                        y: 0,
                        w: width,
                        h: height,
                    });
                } else if d.order[2] == 1 {
                    c.files_app.key(event.key as u16, &bytes[..count]);
                    dirty = Some(d.windows[1]);
                } else if d.apps[2] == App::Video && d.order[2] == 2 {
                    if c.video.as_mut().expect("video").key(
                        event.key,
                        &bytes[..count],
                        os::monotonic_ms()?,
                    ) {
                        dirty = Some(d.windows[2]);
                    }
                } else if d.apps[2] == App::Mail && d.order[2] == 2 {
                    if c.mail.as_ref().expect("mail").will_load(&bytes[..count]) {
                        c.mail.as_mut().expect("mail").loading();
                        render(&display, &d, &c, d.windows[2])?;
                    }
                    c.mail
                        .as_mut()
                        .expect("mail")
                        .key(event.key, &bytes[..count]);
                    dirty = Some(d.windows[2]);
                } else if matches!(d.apps[2], App::Mines | App::Tetris) && d.order[2] == 2 {
                    if let Some(key) = game_key(event.key, &bytes[..count]) {
                        let now = os::monotonic_ms()?;
                        if let Some(game) = c.mines.as_mut().filter(|_| d.apps[2] == App::Mines) {
                            game.key(key, now);
                        }
                        if let Some(game) = c.tetris.as_mut().filter(|_| d.apps[2] == App::Tetris) {
                            game.key(key, now);
                        }
                        dirty = Some(d.windows[2]);
                    }
                } else if d.apps[2] == App::Browser && d.order[2] == 2 {
                    let bytes = &bytes[..count];
                    let loading = event.key & 128 == 0
                        && c.browser.as_ref().expect("browser").will_load(bytes);
                    if loading {
                        c.browser.as_mut().expect("browser").loading();
                        render(&display, &d, &c, d.windows[2])?;
                    }
                    if c.browser.as_mut().expect("browser").key(event.key, bytes) {
                        let r = d.windows[2];
                        let edit = if c.browser.as_ref().expect("browser").address_edit(bytes) {
                            Rect {
                                x: r.x,
                                y: r.y + 40,
                                w: r.w,
                                h: 36,
                            }
                        } else {
                            r
                        };
                        dirty = Some(dirty.map_or(edit, |previous| previous.union(edit)));
                    }
                    if trace && loading {
                        report_memory("after-fetch")?;
                    }
                } else if d.apps[2] == App::Terminal && d.order[2] == 2 {
                    if !c.terminal_exited && count != 0 {
                        if pending_len + count > pending.len() {
                            return Err(os::TOO_LARGE);
                        }
                        pending[pending_len..pending_len + count].copy_from_slice(&bytes[..count]);
                        pending_len += count;
                    }
                } else {
                    match event.key {
                        1 if !manager => return Ok(()),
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
                pointer_event = true;
                let dx = event.dx + pointer_remainder.0;
                let dy = event.dy + pointer_remainder.1;
                pointer_remainder = (dx % i64::from(scale), dy % i64::from(scale));
                let menu_capture = d.fullscreen.is_none()
                    && (c.menu.open.is_some()
                        || menu::Menu::bar(
                            d.x + (dx / i64::from(scale)) as i32,
                            d.y + (dy / i64::from(scale)) as i32,
                        ));
                if menu_capture {
                    // Popups own the press; do not focus or drag the window beneath them.
                    d.pointer(dx / i64::from(scale), dy / i64::from(scale), 0);
                    d.buttons = event.buttons;
                } else {
                    d.pointer(dx / i64::from(scale), dy / i64::from(scale), event.buttons);
                }
                if buttons != d.buttons || old != d.windows || focus != d.order[2] {
                    only_cursor = false;
                }
                if d.buttons & !buttons != 0 {
                    if menu_capture {
                        manager = true;
                        let app = d.apps[d.order[2]];
                        if let Some(action) = c.menu.click(d.x, d.y, app) {
                            match menu_action(
                                action,
                                &mut c,
                                &mut d,
                                &mut console,
                                &options,
                                &display,
                            ) {
                                Ok(true) => return Ok(()),
                                Ok(false) => (),
                                Err(error) => c.launcher.error(app, error),
                            }
                        }
                        if c.menu.open.is_some() {
                            c.launcher.open = false;
                        }
                        dirty = Some(Rect {
                            x: 0,
                            y: 0,
                            w: width,
                            h: height,
                        });
                        only_cursor = false;
                        if trace {
                            os::println!(
                                "menu: open={:?} app={} confirm={}",
                                c.menu.open,
                                app.title(),
                                c.menu.confirming()
                            );
                        }
                        continue;
                    }
                    if c.launcher.open || launcher::Launcher::menu(d.x, d.y) {
                        manager = true;
                        d.drag = None;
                        if let Some(app) = c.launcher.click(d.x, d.y) {
                            if let Err(error) = open_application(
                                app,
                                &mut c,
                                &mut d,
                                &mut console,
                                &options,
                                &display,
                            ) {
                                c.launcher.error(app, error);
                            }
                        }
                        dirty = Some(Rect {
                            x: 0,
                            y: 0,
                            w: width,
                            h: height,
                        });
                        continue;
                    }
                    if c.widgets.visible
                        && widgets::Widgets::bounds(width).contains(d.x, d.y)
                        && !d
                            .order
                            .iter()
                            .any(|id| !d.hidden[*id] && d.windows[*id].contains(d.x, d.y))
                    {
                        manager = true;
                        if let Err(error) = open_application(
                            App::Settings,
                            &mut c,
                            &mut d,
                            &mut console,
                            &options,
                            &display,
                        ) {
                            c.launcher.error(App::Settings, error);
                        }
                        dirty = Some(Rect {
                            x: 0,
                            y: 0,
                            w: width,
                            h: height,
                        });
                        only_cursor = false;
                        continue;
                    }
                    let mut chrome = false;
                    for (index, app) in launcher::DOCK.iter().enumerate() {
                        if d.fullscreen.is_some() {
                            break;
                        }
                        if launcher::dock_item(width, height, index).contains(d.x, d.y) {
                            manager = true;
                            d.drag = None;
                            if let Some(app) = app {
                                if let Err(error) = open_application(
                                    *app,
                                    &mut c,
                                    &mut d,
                                    &mut console,
                                    &options,
                                    &display,
                                ) {
                                    c.launcher.error(*app, error);
                                }
                            } else {
                                c.launcher.open = true;
                                if trace {
                                    os::println!(
                                        "applications: menu=true selected={}",
                                        c.launcher.selected
                                    );
                                }
                            }
                            dirty = Some(Rect {
                                x: 0,
                                y: 0,
                                w: width,
                                h: height,
                            });
                            chrome = true;
                            break;
                        }
                    }
                    let id = d.order[2];
                    let r = d.windows[id];
                    if !d.hidden[id] && d.y >= r.y + 10 && d.y < r.y + 30 {
                        let control = (d.x - r.x - 10) / 22;
                        if d.x >= r.x + 10 && d.x < r.x + 76 {
                            chrome = true;
                            match control {
                                0 if id == 2 && !manager => return Ok(()),
                                0 if manager => {
                                    d.minimize(id);
                                    os::println!(
                                        "applications: closed {} (state retained)",
                                        d.apps[id].title()
                                    );
                                }
                                0 | 1 => d.minimize(id),
                                2 => d.zoom(id),
                                _ => {}
                            }
                        }
                    }
                    if d.apps[2] == App::Browser
                        && d.order[2] == 2
                        && !d.hidden[2]
                        && !chrome
                        && d.y >= r.y + 40
                    {
                        if c.browser.as_ref().expect("browser").click_will_load(
                            d.x,
                            d.y,
                            d.windows[2],
                        ) {
                            c.browser.as_mut().expect("browser").loading();
                            render(&display, &d, &c, d.windows[2])?;
                        }
                        c.browser
                            .as_mut()
                            .expect("browser")
                            .click(d.x, d.y, d.windows[2]);
                    }
                    let client_click =
                        !chrome && !d.hidden[id] && r.contains(d.x, d.y) && d.y >= r.y + 40;
                    if client_click {
                        if id == 0 {
                            c.settings.click(d.x, d.y, r);
                        }
                        if id == 1 {
                            c.files_app.click(d.x, d.y, r);
                        }
                        if id == 2 {
                            let now = os::monotonic_ms()?;
                            if let Some(video) =
                                c.video.as_mut().filter(|_| d.apps[2] == App::Video)
                            {
                                video.click(d.x, d.y, r, now);
                            }
                            if let Some(game) = c.mines.as_mut().filter(|_| d.apps[2] == App::Mines)
                            {
                                game.pointer(game_rect(r), d.x, d.y, d.buttons & !buttons, now);
                            }
                            if let Some(game) =
                                c.tetris.as_mut().filter(|_| d.apps[2] == App::Tetris)
                            {
                                game.pointer(game_rect(r), d.x, d.y, d.buttons & !buttons, now);
                            }
                            if d.apps[2] == App::Mail {
                                if c.mail.as_ref().expect("mail").will_load_click(d.x, d.y, r) {
                                    c.mail.as_mut().expect("mail").loading();
                                    render(&display, &d, &c, r)?;
                                }
                                c.mail.as_mut().expect("mail").click(d.x, d.y, r);
                            }
                        }
                    }
                    if chrome || preferences_before != c.settings.prefs {
                        dirty = Some(Rect {
                            x: 0,
                            y: 0,
                            w: width,
                            h: height,
                        });
                    } else if client_click {
                        dirty = Some(dirty.map_or(r, |previous| previous.union(r)));
                    }
                }
            } else if event.kind == 3 {
                only_cursor = false;
                d.drag = None;
                d.buttons = 0;
                pointer_remainder = (0, 0);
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
            if d.apps[2] == App::Browser
                && (old[2].w != d.windows[2].w || old[2].h != d.windows[2].h)
            {
                c.browser.as_mut().expect("browser").viewport(d.windows[2]);
                dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
            }
            if cursor != d.cursor() || old != d.windows || focus != d.order[2] {
                let mut changed = cursor.union(d.cursor());
                for id in 0..3 {
                    if old[id] != d.windows[id]
                        || (focus != d.order[2] && (id == focus || id == d.order[2]))
                    {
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
            }
            if trace && event.kind == 1 && d.order[2] == 1 {
                os::println!("files: {}", c.files_app.status.as_str());
            }
            if trace
                && d.apps[2] == App::Mail
                && d.order[2] == 2
                && (event.kind == 1 || buttons != d.buttons)
            {
                os::println!("mail: {}", c.mail.as_ref().expect("mail").trace_status());
            }
            if trace && event.kind == 2 && d.order[2] == 0 && buttons != d.buttons {
                os::println!("settings: {}", c.settings.status.as_str());
            }
            if focus != d.order[2] {
                let dock = launcher::dock(width, height);
                dirty = Some(dirty.expect("changed").union(dock).union(Rect {
                    x: 0,
                    y: 0,
                    w: width,
                    h: 40,
                }));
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
                let c = &mut *c;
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
                        y: height - 28,
                        w: width,
                        h: 28,
                    };
                    if d.apps[2] == App::Terminal && !d.hidden[2] {
                        dirty = Some(dirty.map_or(footer, |r| r.union(footer)));
                    }
                }
                if d.apps[2] == App::Terminal && !d.hidden[2] {
                    only_cursor = false;
                    dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
                }
            }
            if !c.terminal_exited {
                if let Some(status) = os::runtime::wait_poll(console.pid)? {
                    c.terminal_exited = true;
                    c.terminal_status = Buffer::default();
                    write!(c.terminal_status, "SHELL EXIT {} / F10: CLOSE", status)
                        .map_err(|_| os::TOO_LARGE)?;
                    if d.apps[2] == App::Terminal && !d.hidden[2] {
                        only_cursor = false;
                        dirty = Some(dirty.map_or(
                            Rect {
                                x: 0,
                                y: height - 28,
                                w: width,
                                h: 28,
                            },
                            |r| {
                                r.union(Rect {
                                    x: 0,
                                    y: height - 28,
                                    w: width,
                                    h: 28,
                                })
                            },
                        ));
                    }
                    os::println!(
                        "terminal: shell exited status={} unsupported={}",
                        status,
                        c.terminal.as_ref().expect("grid").unsupported
                    );
                }
            }
        }
        let now = os::monotonic_ms()?;
        let widget_changed = c.widgets.sample(now, trace)?;
        if let Some(browser) = &mut c.browser {
            if browser.tick(now) && d.apps[2] == App::Browser && !d.hidden[2] {
                only_cursor = false;
                dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
            }
        }
        if c.video.is_some() {
            let now = os::monotonic_ms()?;
            let active = d.apps[2] == App::Video
                && d.order[2] == 2
                && !d.hidden[2]
                && !c.launcher.open
                && c.menu.open.is_none();
            if active && options.repeat && c.video.as_ref().expect("video").ended() {
                os::println!("video: desktop-performance frames={} decode-ms={} scale-submit-ms={} compose-ms={} present-ms={} max-poll-playing-ms={} max-poll-paused-ms={} max-decode-ms={} cursor-only={}",
                    performance.frames,performance.decode_ms,performance.scale_submit_ms,performance.compose_ms,performance.present_ms,
                    performance.poll_playing_ms,performance.poll_paused_ms,performance.max_decode_ms,performance.cursor_paints);
                performance = VideoPerformance::default();
            }
            let changed = c.video.as_mut().expect("video").tick(now, active);
            let decoded = os::monotonic_ms()?.saturating_sub(now);
            performance.decode_ms += decoded;
            performance.max_decode_ms = performance.max_decode_ms.max(decoded);
            if changed
                && active
                && (dirty.is_none() || only_cursor)
                && c.video.as_ref().expect("video").playing()
            {
                let (scale_submit, present) = render_video_frame(&display, &d, &c)?;
                performance.scale_submit_ms += scale_submit;
                performance.present_ms += present;
                performance.frames += 1;
                if now.saturating_sub(video_controls) >= 250 {
                    let compose = os::monotonic_ms()?;
                    render(&display, &d, &c, video::Video::controls(d.windows[2]))?;
                    performance.compose_ms += os::monotonic_ms()?.saturating_sub(compose);
                    video_controls = now;
                }
                let cursor_dirty = dirty.take().is_some();
                if cursor_dirty {
                    render(&display, &d, &c, cursor_start)?;
                    render(&display, &d, &c, d.cursor())?;
                    performance.cursor_paints += 1;
                }
                if trace && cursor_dirty {
                    os::println!("minikwm: cursor={},{}", d.x, d.y);
                    c.video.as_ref().expect("video").trace(d.windows[2]);
                    os::println!("minikwm: repaint complete");
                }
            } else if changed && d.apps[2] == App::Video && !d.hidden[2] {
                only_cursor = false;
                dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
            }
            if trace && d.apps[2] == App::Video && dirty.is_some() {
                c.video.as_ref().expect("video").trace(d.windows[2]);
            }
        }
        if c.mines.is_some() || c.tetris.is_some() {
            let now = os::monotonic_ms()?;
            let active =
                d.order[2] == 2 && !d.hidden[2] && !c.launcher.open && c.menu.open.is_none();
            let mut changed = false;
            if let Some(game) = &mut c.mines {
                if !(active && d.apps[2] == App::Mines) && !game.paused {
                    game.key(GameKey::Pause, now);
                    changed = true;
                }
                changed |= game.tick(now);
                if trace && d.apps[2] == App::Mines && dirty.is_some() {
                    os::println!(
                        "game=mines safe={} flags={} elapsed={} paused={}",
                        game.game.revealed.iter().filter(|v| **v).count(),
                        game.game.flags.iter().filter(|v| **v).count(),
                        game.elapsed_ms,
                        game.paused
                    );
                }
            }
            if let Some(game) = &mut c.tetris {
                if !(active && d.apps[2] == App::Tetris) && !game.paused {
                    game.key(GameKey::Pause, now);
                    changed = true;
                }
                changed |= game.tick(now);
                if trace && d.apps[2] == App::Tetris && dirty.is_some() {
                    os::println!(
                        "game=tetris x={} y={} rotation={} score={} lines={} lost={} paused={}",
                        game.game.x,
                        game.game.y,
                        game.game.rotation,
                        game.game.score,
                        game.game.lines,
                        game.game.lost,
                        game.paused
                    );
                }
            }
            if changed && matches!(d.apps[2], App::Mines | App::Tetris) {
                only_cursor = false;
                dirty = Some(dirty.map_or(d.windows[2], |r| r.union(d.windows[2])));
            }
        }
        if let Some(dirty) = dirty {
            if only_cursor && pointer_event {
                render(&display, &d, &c, cursor_start)?;
                render(&display, &d, &c, d.cursor())?;
            } else {
                render(&display, &d, &c, dirty)?;
            }
            if trace {
                if only_cursor && pointer_event {
                    os::println!("minikwm: cursor={},{}", d.x, d.y);
                }
                os::println!("minikwm: repaint complete");
            }
        }
        if previous_fullscreen != d.fullscreen {
            os::println!(
                "minikwm: fullscreen={} frame complete",
                d.fullscreen.is_some()
            );
        }
        let widget_area = if c.widgets.visible {
            let bounds = widgets::Widgets::bounds(width);
            Rect {
                x: bounds.x,
                y: 0,
                w: bounds.w + 24,
                h: bounds.y + bounds.h + 5,
            }
        } else {
            Rect {
                x: width - 250,
                y: 0,
                w: 250,
                h: 40,
            }
        };
        if widget_changed
            && d.fullscreen.is_none()
            && !dirty.is_some_and(|r| {
                !only_cursor
                    && r.contains(widget_area.x, widget_area.y)
                    && r.contains(
                        widget_area.x + widget_area.w - 1,
                        widget_area.y + widget_area.h - 1,
                    )
            })
        {
            let start = os::monotonic_ms()?;
            render(&display, &d, &c, widget_area)?;
            performance.compose_ms += os::monotonic_ms()?.saturating_sub(start);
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
