#![no_std]
#![no_main]
use core::fmt::Write;
use minik_apps::console::{
    Keyboard, RgbGrid as Grid, RgbScrollback as Scrollback, COLORS, COLS, ROWS,
};
use minik_apps::graphical_games::{GameKey, MinesWidget, Painter, TetrisWidget};
use minik_apps::paint_trace::{Reason as PaintReason, Trace as PaintTrace};
use minik_apps::ui;
use minik_apps::wm::{glyph, App, Desktop, Rect};
use minik_apps::{image::Size, world};
use minik_user::{self as os, buffer::Buffer, display::Display};
minik_user::entry!(main);
#[path = "minikwm/activity_view.rs"]
mod activity_view;
#[path = "minikwm/arcade_client.rs"]
mod arcade_client;
#[path = "minikwm/browser.rs"]
mod browser;
#[path = "minikwm/calendar_view.rs"]
mod calendar_view;
#[path = "minikwm/controls.rs"]
mod controls;
#[path = "minikwm/desktop_apps.rs"]
mod desktop_apps;
#[path = "minikwm/external.rs"]
mod external;
#[path = "minikwm/launcher.rs"]
mod launcher;
#[path = "minikwm/mail.rs"]
mod mail;
#[path = "minikwm/menu.rs"]
mod menu;
#[path = "minikwm/music_view.rs"]
mod music_view;
#[path = "minikwm/notes_view.rs"]
mod notes_view;
#[path = "minikwm/photos_view.rs"]
mod photos_view;
#[path = "minikwm/recorder_view.rs"]
mod recorder_view;
#[path = "minikwm/store_view.rs"]
mod store_view;
#[path = "minikwm/trash.rs"]
mod trash;
#[path = "minikwm/video.rs"]
mod video;
#[path = "minikwm/widgets.rs"]
mod widgets;
#[path = "minikwm/whiteboard_view.rs"]
mod whiteboard_view;
#[path = "minikwm/voice_memos_view.rs"]
mod voice_memos_view;
#[path = "minikwm/photo_booth_view.rs"]
mod photo_booth_view;
#[path = "minikwm/upload.rs"]
mod upload;
#[path = "minikwm/composition.rs"]
mod composition;
#[path = "minikwm/layers.rs"]
mod layers;
#[path = "minikwm/cursor_backing.rs"]
mod cursor_backing;
#[path = "minikwm/invalidation.rs"]
mod invalidation;

struct CursorBacking {
    address: u64,
    state: cursor_backing::Backing,
}
impl CursorBacking {
    fn new() -> os::Result<Self> {
        Ok(Self {
            address: os::memory::reserve(2, os::VM_READ | os::VM_WRITE)?,
            state: cursor_backing::Backing::new(),
        })
    }
    fn capture(&mut self, x: u64, y: u64, pixels: &[u32]) {
        let storage = unsafe {
            core::slice::from_raw_parts_mut(self.address as *mut u32, cursor_backing::PIXELS)
        };
        self.state.capture(storage, x, y, pixels);
    }
}
impl Drop for CursorBacking {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.address, 2) {
            os::eprintln!("wm: pointer backing unmap error={}", error);
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Target {
    handle: u64,
    x: u64,
    y: u64,
    alpha: bool,
    sample_only: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Scene,
    Backdrop,
    Window(usize),
    Overlay,
}

struct Upload {
    address: u64,
    pages: usize,
    batch: upload::Batch,
}
impl Upload {
    fn new(desktop_profile: bool) -> os::Result<Self> {
        let pages = if desktop_profile { 4 } else { 2 };
        Ok(Self {
            address: os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?,
            pages,
            batch: upload::Batch::default(),
        })
    }
    fn capacity(&self) -> usize {
        self.pages * os::PAGE_SIZE / core::mem::size_of::<u32>()
    }
    fn span(
        &mut self,
        x: u64,
        y: u64,
        pixels: &[u32],
        submit: impl FnMut(u64, u64, usize, usize, &[u32]) -> os::Result<()>,
    ) -> os::Result<()> {
        let storage = unsafe {
            core::slice::from_raw_parts_mut(self.address as *mut u32, self.capacity())
        };
        self.batch.span(storage, x, y, pixels, submit)
    }
}
impl Drop for Upload {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.address, self.pages) {
            os::eprintln!("wm: upload storage unmap error={}", error);
        }
    }
}
struct Output<'a> {
    // Drop capture before GPU teardown; Session drops audio before file sync.
    recorder: core::cell::RefCell<recorder_view::Recorder>,
    upload: core::cell::RefCell<Upload>,
    cursor_backing: core::cell::RefCell<CursorBacking>,
    lease: &'a Display,
    info: os::DisplayInfo,
    gpu: Option<(os::graphics::Compositor<'a>, os::GpuTexture)>,
    layers: core::cell::RefCell<layers::Layers>,
    target: core::cell::Cell<Target>,
    scale: i32,
    pending: core::cell::RefCell<PendingInput>,
    paint_trace: PaintTrace,
    last_input: core::cell::Cell<Option<(u64, u64)>>,
    invalidation: core::cell::RefCell<invalidation::Frame>,
}
struct PendingInput {
    events: [os::DisplayInput; 64],
    head: usize,
    len: usize,
}
impl<'a> Output<'a> {
    fn open(lease: &'a Display, args: &str, scale: i32) -> os::Result<Self> {
        let mut output = Self {
            lease,
            info: lease.info,
            gpu: None,
            layers: core::cell::RefCell::new(layers::Layers::new()),
            target: core::cell::Cell::new(Target::default()),
            scale,
            paint_trace: PaintTrace::new(args.split_whitespace().any(|arg| arg == "--trace")),
            last_input: core::cell::Cell::new(None),
            invalidation: core::cell::RefCell::new(invalidation::Frame::new()),
            recorder: core::cell::RefCell::new(recorder_view::Recorder::new()),
            upload: core::cell::RefCell::new(Upload::new(
                args.split_whitespace().any(|arg| arg == "--desktop-profile"),
            )?),
            cursor_backing: core::cell::RefCell::new(CursorBacking::new()?),
            pending: core::cell::RefCell::new(PendingInput {
                events: [os::DisplayInput::default(); 64],
                head: 0,
                len: 0,
            }),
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
                    "minikwm: VirGL native scanout {}x{}; retained per-window GPU layers; CPU raster",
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
        let mut pending = self.pending.borrow_mut();
        if pending.len != 0 {
            let event = pending.events[pending.head];
            pending.head = (pending.head + 1) % pending.events.len();
            pending.len -= 1;
            return Ok(Some(event));
        }
        self.lease.input()
    }
    fn capture_input(&self) -> os::Result<()> {
        let mut pending = self.pending.borrow_mut();
        // Preserve PS/2 press/release order while a large CPU repaint is in progress.
        // When full, leave further events in the device rather than discarding them.
        while pending.len < pending.events.len() {
            let Some(event) = self.lease.input()? else {
                break;
            };
            let index = (pending.head + pending.len) % pending.events.len();
            pending.events[index] = event;
            pending.len += 1;
        }
        Ok(())
    }
    fn span(&self, x: u64, y: u64, pixels: &mut [u32]) -> os::Result<()> {
        let target = self.target.get();
        if target.sample_only {
            self.recorder.borrow_mut().sample(
                self.info.width as usize, self.info.height as usize, x as usize, y as usize, pixels,
            );
            return Ok(());
        }
        if pixels.is_empty() {
            return Err(os::INVALID);
        }
        if self.gpu.is_some() && !target.alpha {
            for pixel in pixels.iter_mut() {
                *pixel |= 0xff000000;
            }
        }
        let (upload_x, upload_y) = (x - target.x, y - target.y);
        self.upload.borrow_mut().span(upload_x, upload_y, pixels, |x, y, w, h, p| {
            self.submit_upload(x, y, w, h, p)
        })?;
        if !self.layers.borrow().enabled {
            self.recorder.borrow_mut().sample(
                self.info.width as usize, self.info.height as usize, x as usize, y as usize, pixels,
            );
        }
        Ok(())
    }
    fn target(&self, target: Target) -> os::Result<()> {
        self.flush()?;
        self.target.set(target);
        Ok(())
    }
    fn flush(&self) -> os::Result<()> {
        let mut upload = self.upload.borrow_mut();
        let capacity = upload.capacity();
        let Upload { address, batch, .. } = &mut *upload;
        let pixels = unsafe { core::slice::from_raw_parts(*address as *const u32, capacity) };
        batch.flush(pixels, |x, y, width, height, pixels| {
            self.submit_upload(x, y, width, height, pixels)
        })
    }
    fn submit_upload(
        &self, x: u64, y: u64, width: usize, height: usize, pixels: &[u32],
    ) -> os::Result<()> {
        self.paint_trace.span(pixels.len(), || {
            if let Some((gpu, texture)) = &self.gpu {
                let handle = self.target.get().handle;
                gpu.upload_block(if handle == 0 { texture.handle } else { handle },
                    x, y, width as u64, height as u64, width as u64, pixels)
            } else {
                self.lease.block(x, y, width as u64, height as u64, width as u64, pixels)
            }
        })
    }
    fn present(&self) -> os::Result<()> {
        self.flush()?;
        if let Some((gpu, texture)) = &self.gpu {
            let (layers, count) = self.layers.borrow().frame(*texture, self.scale);
            gpu.present(0, &layers[..count])?;
            if self.paint_trace.sampler().is_some() {
                os::println!("wm: gpu-present layers={}", count);
            }
        }
        self.recorder.borrow_mut().presented();
        Ok(())
    }
    fn verify(&self, desktop: &Desktop, content: &Content) -> os::Result<()> {
        let Some((gpu, _)) = &self.gpu else {
            return Ok(());
        };
        let scale = content.scale;
        let mut menu_pixel = [0u32];
        if let Some(picture) = &content.world {
            picture.row(8, 8, &mut menu_pixel);
        } else if content.wallpaper.is_empty() {
            let mut row = Row {
                x: 8,
                y: 8 / scale,
                physical_y: 8,
                scale,
                large_font: content.large_font,
                inter2: content.inter2,
                pixels: &mut menu_pixel,
            };
            launcher::backdrop(
                &mut row,
                self.info.width as i32 / scale,
                self.info.height as i32 / scale,
                content.active_background,
            );
        } else {
            let (pw, ph) = content.wallpaper_dimensions;
            let mut wallpaper_row = [0u16; 2560];
            ui::wallpaper_row(
                content.wallpaper,
                pw,
                8 * ph / self.info.height as usize,
                &mut wallpaper_row,
            );
            menu_pixel[0] = ui::rgb565(wallpaper_row[8 * pw / self.info.width as usize]);
        }
        let menu_color = ui::blend(menu_pixel[0], 0x202127, 145);
        let r = desktop.windows[desktop.focused()];
        for (x, y, expected) in [
            desktop.fullscreen.is_none().then_some((8, 8, menu_color)),
            desktop.visible(desktop.focused()).then_some((
                (r.x + 100) * scale,
                (r.y + 4) * scale,
                if desktop.focused() == 1 && !content.settings.prefs.light {
                    0x242b2d
                } else {
                    0x363740
                },
            )),
            Some(((desktop.x + 2) * scale, (desktop.y + 5) * scale, 0x08090c)),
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
        if !desktop.visible(desktop.focused()) {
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
    fn scanline(&self) -> Option<i32> {
        Some(self.y)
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
        0x153 => Some(GameKey::Erase),
        _ => match bytes {
            b"r" => Some(GameKey::Restart),
            b"p" => Some(GameKey::Pause),
            b"f" => Some(GameKey::Flag),
            b" " => Some(GameKey::Drop),
            b"\r" => Some(GameKey::Reveal),
            b"u" => Some(GameKey::Undo),
            b"n" => Some(GameKey::Notes),
            b"g" => Some(GameKey::Menu),
            b"x" | b"\x08" | b"\x7f" => Some(GameKey::Erase),
            [digit @ b'1'..=b'9'] => Some(GameKey::Digit(digit - b'0')),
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
    fn physical_fill(&mut self, left: i32, right: i32, color: u32) {
        let start = left.max(self.x);
        let end = right.min(self.x + self.pixels.len() as i32);
        if start < end {
            self.pixels[(start - self.x) as usize..(end - self.x) as usize].fill(color | 0xff000000);
        }
    }
    fn rect(&mut self, r: Rect, color: u32) {
        if self.y < r.y || self.y >= r.y + r.h {
            return;
        }
        let start = (r.x * self.scale).max(self.x);
        let end = ((r.x + r.w) * self.scale).min(self.x + self.pixels.len() as i32);
        if start < end {
            self.pixels[(start - self.x) as usize..(end - self.x) as usize].fill(color | 0xff000000);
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
                *pixel = color | 0xff000000;
            } else if alpha != 0 {
                *pixel = composition::over(*pixel, color, alpha);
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
    fn line(&mut self, a: (i32, i32), b: (i32, i32), color: u32) {
        let scale = self.scale;
        let y = self.physical_y - a.1 * scale;
        if self.physical_y < a.1.min(b.1) * scale - scale
            || self.physical_y > a.1.max(b.1) * scale + scale
        {
            return;
        }
        let dx = i64::from((b.0 - a.0) * scale * 4);
        let dy = i64::from((b.1 - a.1) * scale * 4);
        let length = (dx * dx + dy * dy).max(1);
        let radius = i64::from(scale * scale * 16);
        let left = (a.0.min(b.0) * scale - scale).max(self.x);
        let right = (a.0.max(b.0) * scale + scale + 1).min(self.x + self.pixels.len() as i32);
        for x in left..right {
            let mut covered = 0u16;
            for sy in [1, 3] {
                for sx in [1, 3] {
                    let xx = i64::from((x - a.0 * scale) * 4 + sx);
                    let yy = i64::from(y * 4 + sy);
                    let dot = xx * dx + yy * dy;
                    let inside = if dot <= 0 {
                        xx * xx + yy * yy <= radius
                    } else if dot >= length {
                        (xx - dx).pow(2) + (yy - dy).pow(2) <= radius
                    } else {
                        (xx * dy - yy * dx).pow(2) <= radius * length
                    };
                    covered += u16::from(inside);
                }
            }
            if covered != 0 {
                self.physical_alpha(x, color, (covered * 255 / 4) as u8);
            }
        }
    }
    fn icon_round(&mut self, r: Rect, radius: i32, color: u32, alpha: u8) {
        let top = r.y * self.scale;
        let bottom = (r.y + r.h) * self.scale;
        if self.physical_y < top || self.physical_y >= bottom {
            return;
        }
        let left = r.x * self.scale;
        let right = (r.x + r.w) * self.scale;
        let radius = radius.min(r.w / 2).min(r.h / 2) * self.scale;
        for x in left.max(self.x)..right.min(self.x + self.pixels.len() as i32) {
            let coverage = if (x >= left + radius && x < right - radius)
                || (self.physical_y >= top + radius && self.physical_y < bottom - radius)
            {
                4
            } else {
                let mut covered = 0u16;
                for sy in [1, 3] {
                    for sx in [1, 3] {
                        let xx = (x - left) * 4 + sx;
                        let yy = (self.physical_y - top) * 4 + sy;
                        let dx = xx - xx.clamp(radius * 4, (right - left - radius) * 4);
                        let dy = yy - yy.clamp(radius * 4, (bottom - top - radius) * 4);
                        covered += u16::from(dx * dx + dy * dy <= radius * radius * 16);
                    }
                }
                covered
            };
            if coverage != 0 {
                self.physical_alpha(x, color, (coverage * u16::from(alpha) / 4) as u8);
            }
        }
    }
    fn icon_triangle(&mut self, points: [(i32, i32); 3], color: u32) {
        let points = points.map(|(x, y)| (x * self.scale * 4, y * self.scale * 4));
        let top = points[0].1.min(points[1].1).min(points[2].1) / 4;
        let bottom = points[0].1.max(points[1].1).max(points[2].1) / 4;
        if self.physical_y < top || self.physical_y > bottom {
            return;
        }
        let left = (points[0].0.min(points[1].0).min(points[2].0) / 4).max(self.x);
        let right = (points[0].0.max(points[1].0).max(points[2].0) / 4 + 1)
            .min(self.x + self.pixels.len() as i32);
        for x in left..right {
            let mut covered = 0u16;
            for sy in [1, 3] {
                for sx in [1, 3] {
                    let crosses = [0, 1, 2].map(|i| {
                        let a = points[i];
                        let b = points[(i + 1) % 3];
                        (b.0 - a.0) * (self.physical_y * 4 + sy - a.1)
                            - (b.1 - a.1) * (x * 4 + sx - a.0)
                    });
                    covered += u16::from(
                        crosses.iter().all(|v| *v <= 0) || crosses.iter().all(|v| *v >= 0),
                    );
                }
            }
            if covered != 0 {
                self.physical_alpha(x, color, (covered * 255 / 4) as u8);
            }
        }
    }
}

struct Content {
    terminal: Option<&'static mut Grid>,
    terminal_status: Buffer<64>,
    terminal_exited: bool,
    terminal_history: u64,
    browser: Option<NativeModel<browser::Browser>>,
    wallpaper: &'static [u8],
    scale: i32,
    files_app: desktop_apps::Files,
    settings: desktop_apps::Settings,
    wallpaper_dimensions: (usize, usize),
    world: Option<world::CachedPicture>,
    world_motion: world::Motion,
    background_workspace: u8,
    active_background: u8,
    mines: Option<MinesWidget>,
    tetris: Option<TetrisWidget>,
    arcade: Option<NativeModel<arcade_client::Games>>,
    large_font: &'static [u8],
    inter2: &'static [u8],
    mail: Option<&'static mut mail::Mail>,
    video: Option<NativeModel<video::Video>>,
    music: Option<music_view::Music>,
    notes: Option<notes_view::Notes>,
    whiteboard: Option<whiteboard_view::Whiteboard>,
    voice_memos: Option<voice_memos_view::VoiceMemos>,
    weather: Option<NativeModel<minik_apps::weather_native::Session>>,
    photo_booth: Option<photo_booth_view::PhotoBooth>,
    calendar: Option<NativeModel<calendar_view::CalendarView>>,
    activity: Option<NativeModel<activity_view::Activity>>,
    photos: Option<photos_view::Photos>,
    store: Option<&'static mut store_view::Store>,
    launcher: launcher::Launcher,
    menu: menu::Menu,
    widgets: widgets::Widgets,
    search: minik_apps::quick_search::Search,
    external: external::Host,
}
const _: () = assert!(core::mem::size_of::<Content>() <= 3 * os::PAGE_SIZE);
fn menu_context(desktop: &Desktop, content: &Content, width: i32) -> menu::Context {
    let id = desktop.focused();
    menu::Context {
        app: desktop.apps[id],
        visible: desktop.visible(id),
        music: content.music.is_some(),
        audio: content.widgets.audio.is_some(),
        width,
        external: desktop.fullscreen.is_none() && content.external.owns_input(desktop),
        local: desktop.visible(id)
            && (desktop.fullscreen.is_some() || !content.external.owns_input(desktop))
            && (id != 1 || !content.files_app.modal()),
        address: content
            .browser
            .as_ref()
            .is_some_and(|browser| browser.editing),
        blocked: shortcut_modal(desktop, content) || content.external.panel,
    }
}
fn shortcut_modal(desktop: &Desktop, content: &Content) -> bool {
    content.external.modal()
        || (desktop.focused() == 1 && desktop.visible(1) && content.files_app.modal())
        || (desktop.visible(desktop.focused())
            && desktop.apps[desktop.focused()] == App::Notes
            && content.notes.as_ref().is_some_and(|notes| notes.modal()))
        || (desktop.visible(desktop.focused())
            && desktop.apps[desktop.focused()] == App::Whiteboard
            && content.whiteboard.as_ref().is_some_and(|board| board.modal()))
        || (desktop.visible(desktop.focused())
            && desktop.apps[desktop.focused()] == App::VoiceMemos
            && content.voice_memos.as_ref().is_some_and(|memos| memos.modal()))
        || (desktop.visible(desktop.focused())
            && desktop.apps[desktop.focused()] == App::PhotoBooth
            && content.photo_booth.as_ref().is_some_and(|camera| camera.modal()))
}
impl Content {
    fn arcade_key(&mut self, key: GameKey, now: u64) -> bool {
        self.arcade
            .as_mut()
            .expect("arcade")
            .key(key, now, &mut self.mines, &mut self.tetris)
    }
    fn arcade_pointer(&mut self, r: Rect, x: i32, y: i32, pressed: u64, now: u64) -> bool {
        self.arcade.as_mut().expect("arcade").pointer(
            r,
            x,
            y,
            pressed,
            now,
            &mut self.mines,
            &mut self.tetris,
        )
    }
}
// Keep bounded client models off the existing 64KiB desktop stack, and retire
// their mappings on close rather than leaking one arena per reopen.
struct NativeModel<T> {
    pointer: core::ptr::NonNull<T>,
}
impl<T> NativeModel<T> {
    // The caller transfers an initialized, exclusive VM_RESERVE mapping of T.
    unsafe fn from_reserved(value: &'static mut T) -> Self {
        Self {
            pointer: core::ptr::NonNull::from(value),
        }
    }

    #[inline(never)]
    fn new(value: T) -> os::Result<Self> {
        let pages = core::mem::size_of::<T>().div_ceil(os::PAGE_SIZE);
        let address = os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?;
        let pointer = core::ptr::NonNull::new(address as *mut T).ok_or(os::NO_MEMORY)?;
        unsafe {
            pointer.as_ptr().write(value);
        }
        Ok(Self { pointer })
    }
}
impl<T> core::ops::Deref for NativeModel<T> {
    type Target = T;
    fn deref(&self) -> &T {
        unsafe { self.pointer.as_ref() }
    }
}
impl<T> core::ops::DerefMut for NativeModel<T> {
    fn deref_mut(&mut self) -> &mut T {
        unsafe { self.pointer.as_mut() }
    }
}
impl<T> Drop for NativeModel<T> {
    fn drop(&mut self) {
        unsafe {
            core::ptr::drop_in_place(self.pointer.as_ptr());
        }
        if let Err(error) = os::memory::unmap(
            self.pointer.as_ptr() as u64,
            core::mem::size_of::<T>().div_ceil(os::PAGE_SIZE),
        ) {
            os::eprintln!(
                "desktop model unmap: {} ({})",
                os::error_message(error),
                error
            );
        }
    }
}
impl Drop for Content {
    fn drop(&mut self) {
        if let Some(store) = &mut self.store {
            unsafe {
                core::ptr::drop_in_place(&mut **store);
            }
        }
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
fn paint<T>(
    display: &Output<'_>,
    desktop: &Desktop,
    content: &Content,
    dirty: Rect,
    reason: PaintReason,
    compose: impl FnOnce() -> os::Result<T>,
    present: impl FnOnce() -> os::Result<()>,
) -> os::Result<T> {
    {
        let mut frame = display.invalidation.borrow_mut();
        frame.completion(os::display::completion_epoch());
        frame.note(invalidation::Source::Paint);
    }
    let ticket = if let Some(id) = display.paint_trace.begin() {
        let frame = display.invalidation.borrow().snapshot();
        os::println!(
            "wm: invalidation id={} unknown={} windows={} placement={} sources={}",
            id, frame.unknown, frame.windows, frame.placement, frame.sources
        );
        os::println!(
            "wm: paint-begin id={} reason={} logical={},{},{},{} scale={} backend={}",
            id, reason.label(), dirty.x, dirty.y, dirty.w, dirty.h, content.scale,
            if display.gpu.is_some() { "gpu" } else { "cpu" }
        );
        content.external.trace_paint(id, desktop);
        let started = os::monotonic_ms().map_err(|error| {
            let _ = display.paint_trace.submit(|| Err::<(), _>(error), || Ok(()));
            os::eprintln!("wm: paint-failed id={} stage=clock-start error={}", id, error);
            error
        })?;
        Some((id, started))
    } else {
        None
    };
    let mut composed = None;
    let (result, counts) = display.paint_trace.submit(|| {
        let value = compose()?;
        display.flush()?;
        if ticket.is_some() {
            composed = Some(os::monotonic_ms()?);
        }
        Ok(value)
    }, present);
    match result {
        Ok(value) => {
            if let Some((id, started)) = ticket {
                let finished = os::monotonic_ms().map_err(|error| {
                    os::eprintln!(
                        "wm: paint-failed id={} stage=clock-end error={} spans-ok={} physical-pixels-ok={} retained-surface-samples={}",
                        id, error, counts.spans, counts.physical_pixels, counts.surface_samples
                    );
                    error
                })?;
                let composed = composed.expect("successful traced composition clock");
                os::println!(
                    "wm: paint-end id={} compose-submit-ms={} spans-ok={} physical-pixels-ok={} retained-surface-samples={} compose-ms={} present-ms={} input-seq={} input-dequeue-to-present-ms={}",
                    id, finished.saturating_sub(started), counts.spans,
                    counts.physical_pixels, counts.surface_samples,
                    composed.saturating_sub(started),
                    finished.saturating_sub(composed),
                    display.last_input.get().map_or(0, |(seq, _)| seq),
                    display.last_input.get().map_or(0, |(_, at)| finished.saturating_sub(at))
                );
            }
            Ok(value)
        }
        Err(failure) => {
            if let Some((id, _)) = ticket {
                os::eprintln!(
                    "wm: paint-failed id={} stage={} error={} spans-ok={} physical-pixels-ok={} retained-surface-samples={}",
                    id, failure.stage.label(), failure.error, counts.spans,
                    counts.physical_pixels, counts.surface_samples
                );
            }
            Err(failure.error)
        }
    }
}
fn render(
    display: &Output<'_>,
    desktop: &Desktop,
    content: &Content,
    dirty: Rect,
    reason: PaintReason,
) -> os::Result<()> {
    paint(display, desktop, content, dirty, reason,
        || render_pixels(display, desktop, content, dirty, reason),
        || display.present())
}
fn render_pixels(
    display: &Output<'_>,
    desktop: &Desktop,
    content: &Content,
    dirty: Rect,
    reason: PaintReason,
) -> os::Result<()> {
    let Some((gpu, _)) = &display.gpu else {
        if matches!(reason, PaintReason::CursorOld) && restore_cursor(display, desktop, content, dirty)? {
            return Ok(());
        }
        return raster_pixels(display, desktop, content, dirty, Pass::Scene);
    };
    let reset = display.layers.borrow_mut().prepare(gpu, desktop, content.scale)?;
    let screen = Rect {
        x: 0, y: 0,
        w: display.info.width as i32 / content.scale, h: display.info.height as i32 / content.scale,
    };
    let dirty = if reset { screen } else { dirty };
    let (enabled, overlay, windows) = {
        let layers = display.layers.borrow();
        (layers.enabled, layers.overlay, layers.windows)
    };
    if !enabled {
        display.target(Target::default())?;
        if matches!(reason, PaintReason::CursorOld) && !reset && restore_cursor(display, desktop, content, dirty)? {
            return Ok(());
        }
        return raster_pixels(display, desktop, content, dirty, Pass::Scene);
    }
    let cursor = matches!(reason, PaintReason::CursorOld | PaintReason::CursorNew) && !reset;
    let client_only = matches!(reason,
        PaintReason::Video | PaintReason::VideoControls | PaintReason::ExternalDamage
            | PaintReason::Loading | PaintReason::Navigation) && !reset;
    let widget_only = matches!(reason, PaintReason::Widget) && !reset;
    if !cursor {
        if !client_only {
            display.target(Target::default())?;
            raster_pixels(display, desktop, content, dirty, Pass::Backdrop)?;
        }
        for window in windows.into_iter().flatten().filter(|_| !widget_only) {
            if let Some(area) = layers::intersect(window.rect, dirty) {
                display.target(Target {
                    handle: window.texture.handle,
                    x: (window.rect.x * content.scale) as u64,
                    y: (window.rect.y * content.scale) as u64,
                    alpha: true,
                    ..Target::default()
                })?;
                raster_pixels(display, desktop, content, area, Pass::Window(window.id))?;
            }
        }
    }
    if !client_only {
        display.target(Target {
            handle: overlay.ok_or(os::INVALID)?.handle, alpha: true, ..Target::default()
        })?;
        raster_pixels(display, desktop, content, dirty, Pass::Overlay)?;
    }
    display.flush()?;
    if display.recorder.borrow().needs_scene() {
        display.target(Target { sample_only: true, ..Target::default() })?;
        raster_pixels(display, desktop, content, dirty, Pass::Scene)?;
    }
    display.target(Target::default())
}
fn physical_area(display: &Output<'_>, r: Rect, scale: i32) -> Option<cursor_backing::Area> {
    layers::intersect(r, Rect {
        x: 0, y: 0, w: display.info.width as i32 / scale, h: display.info.height as i32 / scale,
    }).map(|r| ((r.x * scale) as u64, (r.y * scale) as u64,
        (r.w * scale) as usize, (r.h * scale) as usize))
}
fn restore_cursor(
    display: &Output<'_>, desktop: &Desktop, content: &Content, dirty: Rect,
) -> os::Result<bool> {
    let Some(area) = physical_area(display, dirty, content.scale) else { return Ok(true) };
    let backing = display.cursor_backing.borrow();
    if !backing.state.ready(area) {
        return Ok(false);
    }
    let storage = unsafe {
        core::slice::from_raw_parts(backing.address as *const u32, cursor_backing::PIXELS)
    };
    let mut pixels = [0u32; 36];
    for row in 0..area.3 {
        pixels[..area.2].copy_from_slice(backing.state.row(storage, row));
        let mut output = Row {
            x: area.0 as i32, y: (area.1 as i32 + row as i32) / content.scale,
            physical_y: area.1 as i32 + row as i32,
            scale: content.scale, large_font: content.large_font, inter2: content.inter2,
            pixels: &mut pixels[..area.2],
        };
        draw_cursor(&mut output, desktop);
        display.span(area.0, area.1 + row as u64, output.pixels)?;
    }
    Ok(true)
}
fn raster_pixels(
    display: &Output<'_>,
    desktop: &Desktop,
    content: &Content,
    dirty: Rect,
    pass: Pass,
) -> os::Result<()> {
    if pass == Pass::Scene {
        if let Some(area) = physical_area(display, desktop.cursor(), content.scale) {
            display.cursor_backing.borrow_mut().state.prepare(area);
        }
    }
    let mut pixels = [0u32; 960];
    let scale = content.scale;
    let width = display.info.width as i32 / scale;
    let height = display.info.height as i32 / scale;
    let external_frame = content.external.frames();
    let sample_trace = display.paint_trace.sampler();
    let left = dirty.x.max(0) * scale;
    let right = (dirty.x + dirty.w).min(width) * scale;
    let (pw, ph) = content.wallpaper_dimensions;
    let mut wallpaper_row = [0u16; 2560];
    for physical_y in dirty.y.max(0) * scale..(dirty.y + dirty.h).min(height) * scale {
        if physical_y % (32 * scale) == 0 {
            display.capture_input()?;
            if let Some(music) = &content.music {
                music.service();
            }
        }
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
            for id in desktop.order.into_iter().rev().filter(|_| pass == Pass::Scene) {
                if !desktop.visible(id) || desktop.fullscreen.is_some_and(|current| current != id) {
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
            if matches!(pass, Pass::Window(_) | Pass::Overlay) {
                row.pixels.fill(0);
            } else if let Some(photo) = &content.world {
                photo.row(x as u32, physical_y as u32, row.pixels);
            } else {
                for (i, pixel) in row.pixels.iter_mut().enumerate() {
                    *pixel = if content.wallpaper.is_empty() {
                        background
                    } else {
                        ui::rgb565(
                            wallpaper_row[(x as usize + i) * pw / display.info.width as usize],
                        )
                    };
                }
            }
            if matches!(pass, Pass::Backdrop | Pass::Scene) {
                for pixel in row.pixels.iter_mut() {
                    *pixel |= 0xff000000;
                }
            }
            if matches!(pass, Pass::Backdrop | Pass::Scene) {
            if content.world.is_none()
                && content.wallpaper.is_empty()
                && !(pass == Pass::Scene && desktop.order.iter().any(|id| {
                    desktop.visible(*id)
                        && !desktop.fullscreen.is_some_and(|current| current != *id)
                        && opaque_window_span(desktop.windows[*id], y, scale)
                            .is_some_and(|(a, b)| x >= a && end <= b)
                }))
            {
                launcher::backdrop(&mut row, width, height, content.active_background);
            }
            if desktop.fullscreen.is_none() {
                if !(pass == Pass::Scene && desktop.order.iter().any(|id| {
                    desktop.visible(*id)
                        && opaque_window_span(desktop.windows[*id], y, scale)
                            .is_some_and(|(a, b)| x >= a && end <= b)
                })) {
                    content
                        .widgets
                        .draw(&mut row, width, content.settings.prefs.accent_color());
                    if content.widgets.visible {
                        if let Some(weather) = &content.weather {
                            if weather.model.settings.widget && weather.model.settings.workspace == desktop.workspace {
                                minik_apps::weather_view::draw_widget(&mut row, &weather.model);
                            }
                        }
                    }
                }
                row.rounded(
                    Rect {
                        x: 0,
                        y: 0,
                        w: width,
                        h: 32,
                    },
                    1,
                    0x202127,
                    145,
                );
                if !content.widgets.draw_header(&mut row, width) {
                    row.sized_text(width - 150, 9, "Minik desktop", 0xb5b7c5, 12);
                }
                if content.settings.prefs.footer {
                    row.rounded(
                        Rect {
                            x: 0,
                            y: height - 28,
                            w: width,
                            h: 28,
                        },
                        1,
                        0x202127,
                        125,
                    );
                    if desktop.apps[desktop.focused()] == App::Terminal {
                        row.sized_text(
                            16,
                            height - 22,
                            content.terminal_status.text(),
                            0xb5b7c5,
                            12,
                        );
                    }
                }
            }
            }
            for (position, id) in desktop.order.into_iter().enumerate() {
                if pass != Pass::Scene && pass != Pass::Window(id) {
                    continue;
                }
                if !desktop.visible(id) || desktop.fullscreen.is_some_and(|current| current != id) {
                    continue;
                }
                if pass == Pass::Scene && desktop.order[position + 1..].iter().any(|next| {
                    desktop.visible(*next)
                        && !desktop.fullscreen.is_some_and(|current| current != *next)
                        && opaque_window_span(desktop.windows[*next], y, scale)
                            .is_some_and(|(a, b)| x >= a && end <= b)
                }) {
                    continue;
                }
                if let Some(index) = content.external.slot(id) {
                    content.external.draw(index, &mut row, desktop, external_frame[index].as_ref(), sample_trace);
                    continue;
                }
                let r = desktop.windows[id];
                let active = desktop.focused() == id;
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
                    if desktop.apps[id] == App::Terminal {
                        COLORS[0]
                    } else if desktop.apps[id] == App::Browser {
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
                        if id == 1 && !content.settings.prefs.light {
                            0x242b2d
                        } else if active {
                            0x363740
                        } else {
                            0x292a32
                        },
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
                    row.icon_round(
                        Rect {
                            x: r.x + 14 + index as i32 * 22,
                            y: r.y + 14,
                            w: 12,
                            h: 12,
                        },
                        6,
                        color,
                        255,
                    );
                }
                if (r.x + 8..r.x + 78).contains(&desktop.x)
                    && (r.y + 4..r.y + 36).contains(&desktop.y)
                {
                    row.sized_text(r.x + 16, r.y + 12, "x", 0x612825, 8);
                    row.sized_text(r.x + 38, r.y + 12, "-", 0x6c5120, 8);
                    row.sized_text(r.x + 60, r.y + 12, "+", 0x235936, 8);
                }
                let title = desktop.apps[id].title();
                let title_width: i32 = title.bytes().map(ui::ui_advance).sum();
                row.text(
                    r.x + ((r.w - title_width) / 2).max(90),
                    r.y + 9,
                    title,
                    if active { 0xf1f1f5 } else { 0xb2b3bd },
                );
                if id == 0 {
                    row.client(r, |row| content.settings.draw(row, r, desktop.workspace));
                    continue;
                }
                if id == 1 {
                    row.client(r, |row| {
                        content.files_app.draw(
                            row,
                            r,
                            content.settings.prefs,
                            (desktop.x, desktop.y),
                        )
                    });
                    continue;
                }
                if id >= 2 {
                    if let Some(game) = content
                        .arcade
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Arcade)
                    {
                        row.client(r, |row| {
                            game.draw(
                                row,
                                game_rect(r),
                                content.mines.as_ref(),
                                content.tetris.as_ref(),
                            )
                        });
                        continue;
                    }
                    if let Some(notes) = content
                        .notes
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Notes)
                    {
                        row.client(r, |row| notes.draw(row, r, content.settings.prefs.light));
                        continue;
                    }
                    if let Some(weather) = content.weather.as_ref().filter(|_| desktop.apps[id] == App::Weather) {
                        row.client(r, |row| minik_apps::weather_view::draw(row, &weather.model, r));
                        continue;
                    }
                    if let Some(board) = content.whiteboard.as_ref().filter(|_| desktop.apps[id] == App::Whiteboard) {
                        row.client(r, |row| board.draw(row, r, content.settings.prefs.light));
                        continue;
                    }
                    if let Some(memos) = content.voice_memos.as_ref().filter(|_| desktop.apps[id] == App::VoiceMemos) {
                        row.client(r, |row| memos.draw(row, r));
                        continue;
                    }
                    if let Some(camera) = content.photo_booth.as_ref().filter(|_| desktop.apps[id] == App::PhotoBooth) {
                        row.client(r, |row| camera.draw(row, r));
                        continue;
                    }
                    if let Some(calendar) = content
                        .calendar
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Calendar)
                    {
                        row.client(r, |row| calendar.draw(row, r, content.settings.prefs.light));
                        continue;
                    }
                    if let Some(activity) = content
                        .activity
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Activity)
                    {
                        row.client(r, |row| activity.draw(row, r, content.settings.prefs.light));
                        continue;
                    }
                    if let Some(photos) = content
                        .photos
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Photos)
                    {
                        row.client(r, |row| photos.draw(row, r, content.settings.prefs.light));
                        continue;
                    }
                    if let Some(store) = content
                        .store
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Store)
                    {
                        row.client(r, |row| store.draw(row, r, content.settings.prefs.light));
                        continue;
                    }
                    if let Some(music) = content
                        .music
                        .as_ref()
                        .filter(|_| desktop.apps[id] == App::Music)
                    {
                        row.client(r, |row| music.draw(row, r));
                        continue;
                    }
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
                                let cell = grid.display_cell(line * COLS + col);
                                let cx = r.x + 16 + col as i32 * 10;
                                row.rect(
                                    Rect {
                                        x: cx,
                                        y,
                                        w: 10,
                                        h: 1,
                                    },
                                    cell.background(),
                                );
                                if let Some(character) =
                                    minik_apps::console::symbol(cell.byte).filter(|&c| c != ' ')
                                {
                                    for bit in 0..10 * scale {
                                        row.physical_alpha(
                                            cx * scale + bit,
                                            cell.foreground(),
                                            ui::terminal_coverage(
                                                character,
                                                scale,
                                                row.large_font,
                                                bit as usize,
                                                (physical_y - (r.y + 48) * scale) as usize
                                                    % (20 * scale) as usize,
                                            ),
                                        );
                                    }
                                }
                                if active
                                    && grid.visible
                                    && grid.view_offset() == 0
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
            if matches!(pass, Pass::Scene | Pass::Overlay) {
            if desktop.fullscreen.is_none() {
                let dock = launcher::dock(width, height);
                row.icon_round(
                    Rect {
                        x: dock.x - 6,
                        y: dock.y + 6,
                        w: dock.w + 12,
                        h: dock.h + 6,
                    },
                    22,
                    0,
                    36,
                );
                row.icon_round(
                    Rect {
                        x: dock.x - 1,
                        y: dock.y - 1,
                        w: dock.w + 2,
                        h: dock.h + 2,
                    },
                    21,
                    0x70869a,
                    100,
                );
                row.icon_round(dock, 20, 0x182530, 200);
                let hovered = launcher::hovered(width, height, desktop.x, desktop.y);
                for (index, kind) in launcher::DOCK.iter().enumerate() {
                    let app = kind.app();
                    let item = launcher::dock_item(width, height, index);
                    let icon = Rect {
                        x: item.x + (item.w - 48) / 2,
                        y: item.y + if hovered == Some(index) { -3 } else { 0 },
                        w: 48,
                        h: 48,
                    };
                    if hovered == Some(index) {
                        row.rounded(
                            Rect {
                                x: icon.x - 3,
                                y: icon.y - 3,
                                w: icon.w + 6,
                                h: icon.h + 6,
                            },
                            14,
                            0xe1ecff,
                            112,
                        );
                    }
                    launcher::icon_plate(&mut row, app, icon);
                    let label = if let Some(app) = app {
                        launcher::icon_draw(&mut row, app, icon);
                        if app == App::Mines {
                            "Mines"
                        } else {
                            app.title()
                        }
                    } else {
                        if matches!(kind, launcher::DockItem::Trash) {
                            launcher::trash_icon(&mut row, icon);
                            "Trash"
                        } else {
                            launcher::grid_icon(&mut row, icon);
                            "Apps"
                        }
                    };
                    if hovered == Some(index)
                        && !content.launcher.open
                        && content.menu.open.is_none()
                    {
                        let label_width: i32 = label.bytes().map(ui::ui_advance).sum();
                        let tooltip = Rect {
                            x: item.x + (item.w - label_width - 24) / 2,
                            y: dock.y - 34,
                            w: label_width + 24,
                            h: 28,
                        };
                        row.rounded(tooltip, 8, 0x8290ab, 160);
                        row.rounded(
                            Rect {
                                x: tooltip.x + 1,
                                y: tooltip.y + 1,
                                w: tooltip.w - 2,
                                h: tooltip.h - 2,
                            },
                            7,
                            0x202430,
                            246,
                        );
                        row.text(tooltip.x + 12, tooltip.y + 4, label, 0xf5f7ff);
                    }
                    if let Some(id) =
                        app.and_then(|app| desktop.apps.iter().position(|current| *current == app))
                    {
                        if desktop.visible(id) {
                            row.circle(
                                item.x + item.w / 2,
                                item.y + 64,
                                if desktop.focused() == id { 3 } else { 2 },
                                if desktop.focused() == id {
                                    0xc8baff
                                } else {
                                    0x9a9da9
                                },
                            );
                        }
                    } else if matches!(kind, launcher::DockItem::Applications)
                        && content.launcher.open
                    {
                        row.circle(item.x + item.w / 2, item.y + 64, 2, 0xc8baff);
                    } else if matches!(kind, launcher::DockItem::Trash)
                        && desktop.visible(1)
                        && content.files_app.is_trash()
                    {
                        row.circle(
                            item.x + item.w / 2,
                            item.y + 64,
                            2,
                            content.settings.prefs.accent_color(),
                        );
                    }
                }
            }
            if desktop.fullscreen.is_none() {
                content.external.draw_panel(&mut row, width);
            }
            content
                .launcher
                .draw(&mut row, content.settings.prefs.accent_color());
            if desktop.fullscreen.is_none() {
                content.widgets.draw_attention(&mut row, width);
                let (_, memory) = content.widgets.summary();
                let (network, network_detail) = content.widgets.network();
                content.menu.draw(
                    &mut row,
                    menu_context(desktop, content, width),
                    controls::State {
                        light: content.settings.prefs.light,
                        accent: content.settings.prefs.accent_color(),
                        widgets: content.widgets.visible,
                        cpu: content.widgets.cpu_time(),
                        memory,
                        network,
                        network_detail,
                        audio: content.widgets.audio,
                        audio_status: content.widgets.audio_status(),
                        focus: content.widgets.attention.focus,
                        quiet: content.widgets.attention.quiet,
                        music: content.music.as_ref().map(music_view::Music::playback),
                    },
                    content.settings.prefs.accent_color(),
                    controls::toggle_rect(width).contains(desktop.x, desktop.y),
                );
                for index in 0..4 {
                    let button = launcher::workspace_button(width, height, index);
                    row.icon_round(
                        button,
                        6,
                        if desktop.workspace as i32 == index {
                            content.settings.prefs.accent_color()
                        } else {
                            0x303d4b
                        },
                        if desktop.workspace as i32 == index {
                            255
                        } else {
                            220
                        },
                    );
                    let selected = desktop.workspace as i32 == index;
                    let foreground = if selected { 0xf3f7fb } else { 0xa9b6c3 };
                    let background = if selected {
                        content.settings.prefs.accent_color()
                    } else {
                        0x303d4b
                    };
                    row.icon_round(
                        Rect {
                            x: button.x + 6,
                            y: button.y + 4,
                            w: 16,
                            h: 12,
                        },
                        2,
                        foreground,
                        255,
                    );
                    row.rect(
                        Rect {
                            x: button.x + 7,
                            y: button.y + 5,
                            w: 14,
                            h: 10,
                        },
                        background,
                    );
                    row.rect(
                        Rect {
                            x: button.x + 8 + index % 2 * 5,
                            y: button.y + 7 + index / 2 * 3,
                            w: 5,
                            h: 4,
                        },
                        foreground,
                    );
                    row.rect(
                        Rect {
                            x: button.x + 12,
                            y: button.y + 16,
                            w: 4,
                            h: 2,
                        },
                        foreground,
                    );
                    row.rect(
                        Rect {
                            x: button.x + 9,
                            y: button.y + 18,
                            w: 10,
                            h: 1,
                        },
                        foreground,
                    );
                }
            }
            launcher::search_draw(
                &mut row,
                &content.search,
                content.settings.prefs.accent_color(),
            );
            display.recorder.borrow().draw(&mut row);
            if pass == Pass::Scene {
                display.cursor_backing.borrow_mut().capture(x as u64, physical_y as u64, row.pixels);
            }
            draw_cursor(&mut row, desktop);
            }
            display.span(x as u64, physical_y as u64, row.pixels)?;
            x += count as i32;
        }
    }
    Ok(())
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
    let scale = row.scale;
    let y = row.physical_y - c.y * scale;
    if !(0..c.h * scale).contains(&y) {
        return;
    }
    let inside = |x: i32, y: i32| {
        // Eighth-pixel coordinates retain the same hotspot at either display scale.
        let points = [
            (0, 0),
            (0, 176),
            (44, 136),
            (76, 200),
            (104, 188),
            (72, 120),
            (128, 120),
        ];
        let mut previous = points[6];
        let mut covered = false;
        for point in points {
            let (ax, ay) = (previous.0 * scale, previous.1 * scale);
            let (bx, by) = (point.0 * scale, point.1 * scale);
            if (ay > y) != (by > y) && (((x - ax) * (by - ay) < (bx - ax) * (y - ay)) == (by > ay))
            {
                covered = !covered;
            }
            previous = point;
        }
        covered
    };
    let left = (row.x - c.x * scale).max(0);
    let right = (row.x + row.pixels.len() as i32 - c.x * scale).min(c.w * scale);
    for x in left..right {
        let (mut shadow, mut coverage, mut fill) = (0, 0, 0);
        for sy in [2, 6] {
            for sx in [2, 6] {
                let (px, py) = (x * 8 + sx, y * 8 + sy);
                shadow += inside(px - 8 * scale, py - 16 * scale) as u16;
                if inside(px, py) {
                    coverage += 1;
                    let edge = 10 * scale;
                    fill += (inside(px - edge, py)
                        && inside(px + edge, py)
                        && inside(px, py - edge)
                        && inside(px, py + edge)) as u16;
                }
            }
        }
        row.physical_alpha(c.x * scale + x, 0x030408, (shadow * 48 / 4) as u8);
        if coverage != 0 {
            row.physical_alpha(c.x * scale + x, 0xf4f8ff, (coverage * 255 / 4) as u8);
            row.physical_alpha(c.x * scale + x, 0x08090c, (fill * 255 / coverage) as u8);
        }
    }
}
fn render_video_frame(
    display: &Output<'_>,
    desktop: &Desktop,
    content: &Content,
) -> os::Result<(u64, u64)> {
    let started = os::monotonic_ms()?;
    let mut finished = started;
    let window = desktop.windows[App::Video.window_id()];
    let submitted = paint(
        display, desktop, content, content.video.as_ref().expect("video").picture(window),
        PaintReason::Video,
        || render_video_pixels(display, desktop, content),
        || {
            display.present()?;
            finished = os::monotonic_ms()?;
            Ok(())
        },
    )?;
    Ok((submitted.saturating_sub(started), finished.saturating_sub(submitted)))
}
fn render_video_pixels(
    display: &Output<'_>,
    desktop: &Desktop,
    content: &Content,
) -> os::Result<u64> {
    let video = content.video.as_ref().expect("video");
    let window = desktop.windows[App::Video.window_id()];
    let image = video.picture(window);
    if display.gpu.is_some() {
        render_pixels(display, desktop, content, image, PaintReason::Video)?;
        return os::monotonic_ms();
    }
    let scale = content.scale;
    let left = (image.x * scale).max(0);
    let right = ((image.x + image.w) * scale).min(display.info.width as i32);
    let mut pixels = [0u32; 960];
    for y in (image.y * scale).max(0)..((image.y + image.h) * scale).min(display.info.height as i32)
    {
        if y % (32 * scale) == 0 {
            display.capture_input()?;
        }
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
            display.cursor_backing.borrow_mut().capture(x as u64, y as u64, row.pixels);
            draw_cursor(&mut row, desktop);
            display.span(x as u64, y as u64, row.pixels)?;
            x += count as i32;
        }
    }
    os::monotonic_ms()
}

// Initialize directly in the arena: constructing and copying Content exceeds
// the existing 64 KiB stack once the bounded desktop clients are combined.
#[inline(never)]
fn content(display: &Output<'_>, scale: i32) -> os::Result<ContentArena> {
    let pages = core::mem::size_of::<Content>().div_ceil(os::PAGE_SIZE);
    let pointer = os::allocate_pages(pages)?.cast::<Content>();
    // Initialize every field before making a reference, without a Content-sized stack temporary.
    unsafe {
        core::ptr::addr_of_mut!((*pointer).terminal).write(None);
        core::ptr::addr_of_mut!((*pointer).terminal_status).write(Buffer::default());
        core::ptr::addr_of_mut!((*pointer).terminal_exited).write(false);
        core::ptr::addr_of_mut!((*pointer).terminal_history).write(0);
        core::ptr::addr_of_mut!((*pointer).browser).write(None);
        core::ptr::addr_of_mut!((*pointer).wallpaper).write(&[]);
        core::ptr::addr_of_mut!((*pointer).scale).write(scale);
        core::ptr::addr_of_mut!((*pointer).files_app).write(desktop_apps::Files::new());
        core::ptr::addr_of_mut!((*pointer).settings).write(desktop_apps::Settings::new(
            display.info.width,
            display.info.height,
            scale,
        ));
        core::ptr::addr_of_mut!((*pointer).search).write(minik_apps::quick_search::Search::new(
            display.info.width as i32 / scale,
            display.info.height as i32 / scale,
        ));
        core::ptr::addr_of_mut!((*pointer).wallpaper_dimensions).write((0, 0));
        core::ptr::addr_of_mut!((*pointer).world).write(None);
        core::ptr::addr_of_mut!((*pointer).world_motion).write(world::Motion::default());
        core::ptr::addr_of_mut!((*pointer).background_workspace).write(0);
        core::ptr::addr_of_mut!((*pointer).active_background).write(0);
        core::ptr::addr_of_mut!((*pointer).mines).write(None);
        core::ptr::addr_of_mut!((*pointer).tetris).write(None);
        core::ptr::addr_of_mut!((*pointer).arcade).write(None);
        core::ptr::addr_of_mut!((*pointer).large_font).write(&[]);
        core::ptr::addr_of_mut!((*pointer).inter2).write(&[]);
        core::ptr::addr_of_mut!((*pointer).mail).write(None);
        core::ptr::addr_of_mut!((*pointer).video).write(None);
        core::ptr::addr_of_mut!((*pointer).music).write(None);
        core::ptr::addr_of_mut!((*pointer).notes).write(None);
        core::ptr::addr_of_mut!((*pointer).whiteboard).write(None);
        core::ptr::addr_of_mut!((*pointer).voice_memos).write(None);
        core::ptr::addr_of_mut!((*pointer).weather).write(None);
        core::ptr::addr_of_mut!((*pointer).photo_booth).write(None);
        core::ptr::addr_of_mut!((*pointer).calendar).write(None);
        core::ptr::addr_of_mut!((*pointer).activity).write(None);
        core::ptr::addr_of_mut!((*pointer).photos).write(None);
        core::ptr::addr_of_mut!((*pointer).store).write(None);
        core::ptr::addr_of_mut!((*pointer).launcher).write(launcher::Launcher::new(
            false,
            display.info.width as i32 / scale,
            display.info.height as i32 / scale,
        ));
        core::ptr::addr_of_mut!((*pointer).menu).write(menu::Menu::default());
        core::ptr::addr_of_mut!((*pointer).widgets).write(widgets::Widgets::default());
        core::ptr::addr_of_mut!((*pointer).external).write(external::Host::new());
        Ok(ContentArena(&mut *pointer))
    }
}

#[inline(never)]
fn prepare_terminal(c: &mut Content, d: &mut Desktop) -> os::Result<()> {
    c.terminal = None;
    let bytes = core::mem::size_of::<Grid>() + core::mem::size_of::<Scrollback>();
    let pages = bytes.div_ceil(os::PAGE_SIZE);
    if c.terminal_history != 0 {
        os::memory::unmap(c.terminal_history, pages)?;
        c.terminal_history = 0;
    }
    let address = os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?;
    let grid = Grid::initialize(unsafe {
        &mut *(address as *mut core::mem::MaybeUninit<Grid>)
    });
    // Both types have usize alignment; the grid size preserves history alignment.
    // Zero-filled history cells and counters admit all-zero values.
    let history = unsafe {
        &mut *((address + core::mem::size_of::<Grid>() as u64) as *mut Scrollback)
    };
    grid.attach_history(history);
    c.terminal = Some(grid);
    c.widgets.attention.source(0);
    c.terminal_history = address;
    c.terminal_status = Buffer::default();
    write!(
        c.terminal_status,
        "PgUp/PgDn history / typing returns live / F10 close"
    )
    .map_err(|_| os::TOO_LARGE)?;
    d.windows[App::Terminal.window_id()] = Rect {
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
        "minikwm: vm stage={} limit={} reserved={} content-pages={}",
        stage,
        os::memory::page_limit()?,
        os::memory::reserved_pages(),
        core::mem::size_of::<Content>().div_ceil(os::PAGE_SIZE)
    );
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
fn switch_workspace(c: &mut Content, d: &mut Desktop, target: u8) {
    if let Some(weather) = &mut c.weather {
        if weather.widget_input.dragging() { weather.save(); }
        weather.widget_input.cancel();
    }
    d.switch_workspace(target);
    c.external.sync(d, c.scale, c.settings.prefs.light);
}

fn move_workspace(c: &mut Content, d: &mut Desktop, target: u8) {
    if let Some(id) = d.active() {
        d.move_to_workspace(id, target);
    }
    c.external.sync(d, c.scale, c.settings.prefs.light);
}

fn create_calendar() -> os::Result<NativeModel<calendar_view::CalendarView>> {
    NativeModel::new(calendar_view::CalendarView::new()?)
}

#[inline(never)]
fn create_activity() -> os::Result<NativeModel<activity_view::Activity>> {
    NativeModel::new(activity_view::Activity::new())
}

#[inline(never)]
fn create_video(source: &str, credit: &str, repeat: bool) -> os::Result<NativeModel<video::Video>> {
    const { assert!(core::mem::size_of::<video::Video>() <= os::PAGE_SIZE); }
    NativeModel::new(video::Video::new(source, credit, repeat)?)
}

#[inline(never)]
fn create_browser(profile: bool, scale: i32) -> Result<NativeModel<browser::Browser>, os::http::Error> {
    let browser = browser::Browser::new(profile, scale)?;
    NativeModel::new(browser).map_err(os::http::Error::System)
}

#[inline(never)]
fn dispatch_pdf(c: &mut Content, d: &mut Desktop) -> bool {
    let Some(path) = c.files_app.take_pdf() else {
        return false;
    };
    let result = c.external.open_pdf(path.as_str(), c.scale, c.settings.prefs.light, d);
    c.files_app.pdf_result(result);
    true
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
    let client = match app {
        App::Calculator => Some(0),
        App::Preview => Some(1),
        App::Office => Some(3),
        App::Messages => Some(4),
        App::TextEditor => Some(5),
        App::DiskUtility => Some(6),
        App::AppMonitor => Some(7),
        _ => None,
    };
    if let Some(index) = client {
        c.external.launch(index, c.scale, c.settings.prefs.light, d)?;
        c.launcher.open = false;
        c.search.open = false;
        c.menu.close();
        os::println!(
            "applications: opened {} independent-client=true",
            app.title()
        );
        return Ok(());
    }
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
        App::Arcade => c.arcade.is_some(),
        App::Mail => c.mail.is_some(),
        App::Music => c.music.is_some(),
        App::Notes => c.notes.is_some(),
        App::Whiteboard => c.whiteboard.is_some(),
        App::VoiceMemos => c.voice_memos.is_some(),
        App::Weather => c.weather.is_some(),
        App::PhotoBooth => c.photo_booth.is_some(),
        App::Calendar => c.calendar.is_some(),
        App::Activity => c.activity.is_some(),
        App::Photos => c.photos.is_some(),
        App::Store => c.store.is_some(),
        App::Terminal => console.is_some(),
        App::Welcome => return Err(os::INVALID),
        _ => return Err(os::INVALID),
    };
    if !existing {
        match app {
            App::Browser => {
                c.browser = Some(create_browser(options.profile, c.scale).map_err(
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
                c.video = Some(create_video(
                    options.video_file,
                    options.credit,
                    options.repeat,
                )?);
            }
            App::Mines => c.mines = Some(MinesWidget::new(os::monotonic_ms()?)),
            App::Tetris => c.tetris = Some(TetrisWidget::new(os::monotonic_ms()?)),
            App::Arcade => c.arcade = Some(NativeModel::new(
                arcade_client::Games::new(None, os::monotonic_ms()?)?,
            )?),
            App::Mail => c.mail = Some(mail::Mail::new(options.mail_client)?),
            App::Music => c.music = Some(music_view::Music::new(options.profile)),
            App::Notes => c.notes = Some(notes_view::Notes::new()?),
            App::Whiteboard => c.whiteboard = Some(whiteboard_view::Whiteboard::new()?),
            App::VoiceMemos => c.voice_memos = Some(voice_memos_view::VoiceMemos::new()?),
            App::Weather => c.weather = Some(NativeModel::new(minik_apps::weather_native::Session::new())?),
            App::PhotoBooth => {
                c.photo_booth = Some(photo_booth_view::PhotoBooth::new());
            }
            App::Calendar => {
                let mut model = create_calendar()?;
                model.load();
                c.calendar = Some(model);
            }
            App::Activity => c.activity = Some(create_activity()?),
            App::Photos => c.photos = Some(photos_view::Photos::new(options.profile)),
            App::Store => c.store = Some(store_view::Store::new()?),
            App::Terminal => {
                prepare_terminal(c, d)?;
                *console = Some(os::graphical_console::Console::open()?);
                os::println!(
                    "terminal: ready pid={} grid=80x24 F6 focus / F10 exit",
                    console.as_ref().expect("terminal").pid
                );
            }
            _ => {}
        }
    }
    if app == App::Store && existing {
        c.store.as_mut().expect("store").reopen();
    }
    let default = match app {
            App::Mines | App::Tetris | App::Arcade => Rect {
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
            App::Store => Rect {
                x: 100,
                y: 96,
                w: 880,
                h: 560,
            },
            App::Music => Rect {
                x: 100,
                y: 96,
                w: 780,
                h: 520,
            },
            App::Whiteboard | App::VoiceMemos | App::PhotoBooth => Rect {
                x: 16,
                y: 48,
                w: (display.info.width as i32 / c.scale - 32).clamp(320, 980),
                h: (display.info.height as i32 / c.scale - 144).clamp(220, 600),
            },
            App::Notes => Rect {
                x: 100,
                y: 64,
                w: 980,
                h: 600,
            },
            App::Weather => Rect {
                x: 24,
                y: 48,
                w: (display.info.width as i32 / c.scale - 48).clamp(240, 1040),
                h: (display.info.height as i32 / c.scale - 140).clamp(220, 760),
            },
            App::Calendar | App::Activity => Rect {
                x: 100,
                y: 96,
                w: 800,
                h: 600,
            },
            App::Photos => Rect {
                x: 100,
                y: 96,
                w: 900,
                h: 560,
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
    let id = app.window_id();
    if d.windows[id].w == 0 {
        d.windows[id] = default;
    }
    d.open_app(id, app);
    if app == App::Browser {
        c.browser.as_mut().expect("browser").viewport(d.windows[id]);
    }
    if app == App::Video && !existing {
        render(display, d, c, d.windows[id], PaintReason::Loading)?;
        c.video.as_mut().expect("video").load();
    }
    c.launcher.clear();
    os::println!("applications: opened {} existing={}", app.title(), existing);
    if app == App::Music {
        c.music.as_ref().expect("music").trace();
    }
    if app == App::Notes {
        c.notes.as_mut().expect("notes").layout(d.windows[id]);
        c.notes.as_ref().expect("notes").trace();
    }
    if app == App::Photos {
        c.photos.as_ref().expect("photos").trace();
    }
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
    let id = d.focused();
    let before = d.windows[App::Browser.window_id()];
    if !menu::available(action, menu_context(d, c, display.info.width as i32 / c.scale)) {
        return Err(os::UNAVAILABLE);
    }
    match action {
        Action::Open(app) => {
            open_application(app, c, d, console, options, display)?;
        }
        Action::Menu(group) => {
            if d.fullscreen.is_some() {
                d.toggle_fullscreen();
            }
            c.menu.close();
            c.menu.open = Some(usize::from(group));
        }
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
        Action::Next => {
            d.next_window();
        }
        Action::Desktop => {
            for id in 0..minik_apps::wm::WINDOWS {
                if d.visible(id) {
                    d.minimize(id);
                }
            }
        }
        Action::Workspace(target) => switch_workspace(c, d, target),
        Action::MoveWorkspace(target) => move_workspace(c, d, target),
        Action::Widgets => {
            c.widgets.visible = !c.widgets.visible;
            if let Some(weather) = &mut c.weather {
                if weather.widget_input.dragging() { weather.save(); }
                weather.widget_input.cancel();
            }
        }
        Action::Recorder => display.recorder.borrow_mut().toggle(),
        Action::Theme => c.settings.toggle_appearance(),
        Action::OpenMusic => open_application(App::Music, c, d, console, options, display)?,
        Action::Music(bytes) => c.music.as_ref().ok_or(os::UNAVAILABLE)?.key(0, bytes),
        Action::Volume(value) => {
            let (_, muted) = c.widgets.audio.ok_or(os::UNAVAILABLE)?;
            c.widgets.set_audio(value, muted)?;
        }
        Action::MasterMute => {
            let (volume, muted) = c.widgets.audio.ok_or(os::UNAVAILABLE)?;
            c.widgets.set_audio(volume, !muted)?;
        }
        Action::MasterStep(up) => {
            let (volume, muted) = c.widgets.audio.ok_or(os::UNAVAILABLE)?;
            let value = if up {
                volume.saturating_add(100).min(1000)
            } else {
                volume.saturating_sub(100)
            };
            c.widgets.set_audio(value, muted)?;
        }
        Action::Focus(mode) => c.widgets.select_focus(mode, os::monotonic_ms()?)?,
        Action::Compose => {
            d.focus(id);
            c.mail.as_mut().ok_or(os::UNAVAILABLE)?.compose_message();
        }
        Action::ClientKey(key, bytes) => {
            if !c.external.key(u64::from(key), bytes, c.scale, c.settings.prefs.light, d) {
                return Err(os::UNAVAILABLE);
            }
            os::println!("menu: GUI {} key={} bytes={:?}", d.apps[id].title(), key, bytes);
        }
        Action::TerminalInput(bytes) => {
            if console.as_ref().ok_or(os::UNAVAILABLE)?.input(bytes)? != bytes.len() {
                return Err(os::BUSY);
            }
            os::println!("menu: Terminal input bytes={:?}", bytes);
        }
        Action::Unavailable => return Err(os::UNAVAILABLE),
        Action::Key(key, bytes) => {
            d.focus(id);
            if id == 0 {
                c.settings.key(key, bytes);
            } else if id == 1 {
                c.files_app.key(key, bytes);
                dispatch_pdf(c, d);
            } else {
                match d.apps[id] {
                    App::Calendar => c.calendar.as_mut().ok_or(os::UNAVAILABLE)?.key(key, bytes),
                    App::Activity => c.activity.as_mut().ok_or(os::UNAVAILABLE)?.key(key, bytes),
                    App::Store => c.store.as_mut().ok_or(os::UNAVAILABLE)?.key(key, bytes),
                    App::Music => c.music.as_ref().ok_or(os::UNAVAILABLE)?.key(key, bytes),
                    App::Notes => c.notes.as_mut().ok_or(os::UNAVAILABLE)?.key(key, bytes),
                    App::Whiteboard => c.whiteboard.as_mut().ok_or(os::UNAVAILABLE)?.key(key, bytes, d.windows[id]),
                    App::VoiceMemos => c.voice_memos.as_mut().ok_or(os::UNAVAILABLE)?.key(key, bytes, d.windows[id]),
                    App::Weather => {
                        let weather = c.weather.as_mut().ok_or(os::UNAVAILABLE)?;
                        let pinned = weather.model.settings.widget;
                        weather.key(key, bytes, d.workspace);
                        if !pinned && weather.model.settings.widget { c.widgets.visible = true; }
                    }
                    App::PhotoBooth => c.photo_booth.as_mut().ok_or(os::UNAVAILABLE)?.key(key, bytes),
                    App::Photos => c.photos.as_mut().ok_or(os::UNAVAILABLE)?.key(key, bytes),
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
                                PaintReason::Loading,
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
                    App::Arcade => {
                        let key = game_key(u64::from(key), bytes).ok_or(os::INVALID)?;
                        c.arcade.as_mut().ok_or(os::UNAVAILABLE)?.key(
                            key,
                            os::monotonic_ms()?,
                            &mut c.mines,
                            &mut c.tetris,
                        );
                    }
                    _ => return Err(os::UNAVAILABLE),
                }
            }
            os::println!(
                "menu: invoked {} key={} bytes={:?}",
                d.apps[id].title(),
                key,
                bytes
            );
        }
        Action::Quit => {
            if c.photo_booth.as_mut().is_some_and(|camera| !camera.close()) {
                open_application(App::PhotoBooth, c, d, console, options, display)?;
                return Ok(false);
            }
            if c.voice_memos.as_mut().is_some_and(|memos| !memos.close()) {
                open_application(App::VoiceMemos, c, d, console, options, display)?;
                return Ok(false);
            }
            if c.weather.as_mut().is_some_and(|weather| !weather.can_quit()) {
                open_application(App::Weather, c, d, console, options, display)?;
                return Ok(false);
            }
            if c.whiteboard.as_mut().is_some_and(|board| !board.close()) {
                open_application(App::Whiteboard, c, d, console, options, display)?;
                return Ok(false);
            }
            if let Some(notes) = &mut c.notes {
                if !notes.close() {
                    open_application(App::Notes, c, d, console, options, display)?;
                    return Ok(false);
                }
            }
            return Ok(true);
        }
        Action::Cancel | Action::ConfirmQuit => (),
    }
    if d.visible_app(App::Browser)
        && d.visible_app(App::Browser)
        && (before.w != d.windows[App::Browser.window_id()].w || before.h != d.windows[App::Browser.window_id()].h)
    {
        c.browser
            .as_mut()
            .ok_or(os::UNAVAILABLE)?
            .viewport(d.windows[App::Browser.window_id()]);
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
    os::runtime::set_scheduling_class(os::SCHEDULING_INTERACTIVE)?;
    os::println!("minikwm: interactive UI thread; newly spawned workers remain normal");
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
    c.weather = Some(NativeModel::new(minik_apps::weather_native::Session::new())?);
    let saved_background = c.settings.prefs.backgrounds[0];
    c.active_background = saved_background;
    if saved_background >= 3 && !args.split_whitespace().any(|arg| arg == "--wallpaper") {
        c.active_background = 0;
        match world::CachedPicture::load(
            saved_background,
            Size {
                width: display.info.width as u32,
                height: display.info.height as u32,
            },
        ) {
            Ok(photo) => {
                c.world = Some(photo);
                c.active_background = saved_background;
                os::println!(
                    "world: restored photograph={saved_background} motion={}",
                    c.settings.prefs.motion
                );
            }
            Err(error) => {
                c.settings.status.set("").expect("empty");
                let _ = write!(
                    c.settings.status,
                    "Restore photograph failed: {error}; original Aurora remains"
                );
                os::eprintln!("world: {}", c.settings.status.as_str());
            }
        }
    }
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
    let light = c.settings.prefs.light;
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
        d.hidden.fill(true);
    }
    d.windows[0] = Rect {
        x: 30,
        y: 40,
        w: 720,
        h: 640,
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
    let arcade_kind = args
        .split_whitespace()
        .find_map(minik_apps::arcade::Kind::parse);
    let arcade_mode = arcade_kind.is_some()
        || args
            .split_whitespace()
            .any(|arg| matches!(arg, "games" | "arcade"));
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
        arcade_mode,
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
        let app = if mines_mode { App::Mines } else { App::Tetris };
        let now = os::monotonic_ms()?;
        if mines_mode {
            c.mines = Some(MinesWidget::new(now));
        }
        if tetris_mode {
            c.tetris = Some(TetrisWidget::new(now));
        }
        d.windows[app.window_id()] = Rect {
            x: 100,
            y: 96,
            w: 600,
            h: 580,
        };
        d.open_app(app.window_id(), app);
    }
    if arcade_mode {
        c.arcade = Some(NativeModel::new(
            arcade_client::Games::new(arcade_kind, os::monotonic_ms()?)?,
        )?);
        d.windows[App::Arcade.window_id()] = Rect {
            x: 100,
            y: 96,
            w: 600,
            h: 580,
        };
        d.open_app(App::Arcade.window_id(), App::Arcade);
    }
    if mail_mode {
        let id = args
            .split_whitespace()
            .skip_while(|arg| *arg != "--mail-client")
            .nth(1)
            .unwrap_or("");
        c.mail = Some(mail::Mail::new(id)?);
        d.windows[App::Mail.window_id()] = Rect {
            x: 100,
            y: 96,
            w: 840,
            h: 600,
        };
        d.open_app(App::Mail.window_id(), App::Mail);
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
        c.video = Some(create_video(
            source,
            credit,
            args.split_whitespace().any(|arg| arg == "--loop"),
        )?);
        d.windows[App::Video.window_id()] = Rect {
            x: 100,
            y: 96,
            w: 720,
            h: 560,
        };
        d.open_app(App::Video.window_id(), App::Video);
    }
    if settings_mode {
        d.focus(0);
    }
    if files_mode {
        d.focus(1);
    }
    let mut console = if term {
        prepare_terminal(&mut c, &mut d)?;
        d.open_app(App::Terminal.window_id(), App::Terminal);
        Some(os::graphical_console::Console::open()?)
    } else {
        None
    };
    if browser_mode {
        d.open_app(App::Browser.window_id(), App::Browser);
        c.browser = Some(
            create_browser(desktop_profile, c.scale).map_err(|error| {
                os::eprintln!("browser: initialization: {}", error);
                os::UNAVAILABLE
            })?,
        );
        d.windows[App::Browser.window_id()] = Rect {
            x: 100,
            y: 96,
            w: (width - 200).min(1080),
            h: (height - 200).min(600),
        };
        c.browser.as_mut().expect("browser").viewport(d.windows[App::Browser.window_id()]);
    }
    c.external.startup(args, scale, light, &mut d);
    let mut keyboard = Keyboard::default();
    let mut hotkeys = minik_apps::quick_search::Hotkeys::default();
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
        PaintReason::Startup,
    )?;
    if trace {
        report_memory("ready")?;
        c.external.trace(&d);
    }
    display.verify(&d, &c)?;
    os::println!(
        "minikwm: scale={} logical={}x{} native-font={}px",
        scale,
        width,
        height,
        16 * scale
    );
    if mines_mode || tetris_mode {
        let r = game_rect(d.windows[d.focused()]);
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
    if arcade_mode {
        let r = game_rect(d.windows[d.focused()]);
        os::println!(
            "arcade: ready kind={} content={},{},{},{} scale={}",
            c.arcade.as_ref().expect("arcade").kind(),
            r.x,
            r.y,
            r.w,
            r.h,
            scale
        );
        if trace {
            c.arcade
                .as_ref()
                .expect("arcade")
                .trace(c.mines.as_ref(), c.tetris.as_ref());
        }
    }
    if mail_mode {
        os::println!("mail: ready; no account connected; native provider configuration required");
    }
    if video_mode {
        os::println!("video: loading in retained desktop window");
        c.video.as_mut().expect("video").load();
        render(&display, &d, &c, d.windows[d.focused()], PaintReason::Loading)?;
        if trace {
            report_memory("video-requested")?;
        }
    }
    os::println!(
        "minikwm: ready {}x{} focus={} pointer={},{} ({})",
        display.info.width,
        display.info.height,
        d.focused(),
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
        os::println!(
            "applications: ready F1/menu; {} actual native frontends; state retained",
            launcher::APPS.len()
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
            render(&display, &d, &c, d.windows[d.focused()], PaintReason::Loading)?;
            c.browser.as_mut().expect("browser").initial(url);
            render(&display, &d, &c, d.windows[d.focused()], PaintReason::Navigation)?;
        }
    }
    let mut video_controls = 0u64;
    let mut performance = VideoPerformance::default();
    let mut last_poll = os::monotonic_ms()?;
    let mut external_pending_damage: Option<Rect> = None;
    let (mut wait_calls, mut waited_ms, mut wait_report_at) = (0u64, 0u64, 0u64);
    loop {
        let completion_epoch = os::display::completion_epoch();
        display.invalidation.borrow_mut().begin(completion_epoch);
        let poll = os::monotonic_ms()?;
        let interval = poll.saturating_sub(last_poll);
        last_poll = poll;
        if c.video.as_ref().is_some_and(|video| video.playing()) {
            performance.poll_playing_ms = performance.poll_playing_ms.max(interval);
        } else {
            performance.poll_paused_ms = performance.poll_paused_ms.max(interval);
        }
        let previous_fullscreen = d.fullscreen;
        let mut dirty = external_pending_damage.take();
        let cursor_start = d.cursor();
        let mut only_cursor = dirty.is_none();
        let mut pointer_event = false;
        let mut world_input = false;
        let mut world_activity = false;
        for _ in 0..32 {
            let light = c.settings.prefs.light;
            if !c.external.sync(&mut d, scale, light) || !c.external.input_ready() {
                break;
            }
            let Some(event) = display.input()? else {
                break;
            };
            display.invalidation.borrow_mut().note(invalidation::Source::Input);
            if trace {
                let sequence = display.last_input.get().map_or(1, |(seq, _)| seq.saturating_add(1));
                let now = os::monotonic_ms()?;
                display.last_input.set(Some((sequence, now)));
                os::println!("wm: input-begin seq={} at-ms={}", sequence, now);
            }
            world_input = true;
            let old = d.windows;
            let cursor = d.cursor();
            let focus = d.focused();
            let active = d.active();
            let buttons = d.buttons;
            let preferences_before = c.settings.prefs;
            let cancel_whiteboard_pointer = !d.visible_app(App::Whiteboard)
                || d.apps[d.focused()] != App::Whiteboard
                || c.launcher.open || c.search.open || c.menu.open.is_some();
            if let Some(board) = &mut c.whiteboard {
                if cancel_whiteboard_pointer {
                    board.cancel_pointer();
                }
            }
            c.files_app.layout(d.windows[1]);
            if event.kind == 1 {
                only_cursor = false;
                let mut bytes = [0; 8];
                let count = keyboard.key(event.key, &mut bytes);
                if event.key == 68 {
                    if c.photo_booth.as_mut().is_some_and(|camera| !camera.close()) {
                        open_application(App::PhotoBooth, &mut c, &mut d, &mut console, &options, &display)?;
                        dirty = Some(d.windows[d.focused()]);
                        continue;
                    }
                    if c.voice_memos.as_mut().is_some_and(|memos| !memos.close()) {
                        open_application(App::VoiceMemos, &mut c, &mut d, &mut console, &options, &display)?;
                        dirty = Some(d.windows[d.focused()]);
                        continue;
                    }
                    if c.weather.as_mut().is_some_and(|weather| !weather.can_quit()) {
                        open_application(App::Weather, &mut c, &mut d, &mut console, &options, &display)?;
                        dirty = Some(d.windows[d.focused()]);
                        continue;
                    }
                    if c.whiteboard.as_mut().is_some_and(|board| !board.close()) {
                        open_application(App::Whiteboard, &mut c, &mut d, &mut console, &options, &display)?;
                        dirty = Some(d.windows[d.focused()]);
                        continue;
                    }
                    if let Some(notes) = &mut c.notes {
                        if !notes.close() {
                            open_application(
                                App::Notes,
                                &mut c,
                                &mut d,
                                &mut console,
                                &options,
                                &display,
                            )?;
                            dirty = Some(d.windows[d.focused()]);
                            continue;
                        }
                    }
                    if c.external.request_quit(&mut d) {
                        return Ok(());
                    }
                    dirty = Some(c.external.damage(width, &d));
                    continue;
                }
                let shortcut = hotkeys.key(event.key);
                if let minik_apps::quick_search::Shortcut::Command(code) = shortcut {
                    if !c.search.open
                        && !c.launcher.open
                        && c.menu.open.is_none()
                        && !shortcut_modal(&d, &c)
                        && !(d.fullscreen.is_none() && c.external.panel)
                    {
                        let context = menu_context(&d, &c, width);
                        if let Some(action) = menu::shortcut(code, context) {
                            manager = true;
                            let app = context.app;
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
                            dirty = Some(Rect {
                                x: 0,
                                y: 0,
                                w: width,
                                h: height,
                            });
                            if trace {
                                os::println!(
                                    "shortcut: code={} app={} menu={:?}",
                                    code,
                                    app.title(),
                                    c.menu.open
                                );
                                if d.focused() == 1 {
                                    os::println!("files: {}", c.files_app.status.as_str());
                                }
                            }
                        }
                    }
                    continue;
                }
                if let minik_apps::quick_search::Shortcut::Workspace { delta, moving } = shortcut {
                    if c.menu.confirming()
                        || shortcut_modal(&d, &c)
                        || (d.fullscreen.is_none() && c.external.panel)
                    {
                        continue;
                    }
                    let target = (i32::from(d.workspace) + delta).rem_euclid(4) as u8;
                    if moving {
                        move_workspace(&mut c, &mut d, target);
                    } else {
                        switch_workspace(&mut c, &mut d, target);
                    }
                    c.search.open = false;
                    c.launcher.open = false;
                    c.menu.close();
                    d.drag = None;
                    dirty = Some(Rect {
                        x: 0,
                        y: 0,
                        w: width,
                        h: height,
                    });
                    if trace {
                        os::println!(
                            "workspace: current={} moving={} target={} tags={:?}",
                            d.workspace + 1,
                            moving,
                            target + 1,
                            d.spaces
                        );
                        c.external.trace(&d);
                    }
                    continue;
                }
                if shortcut == minik_apps::quick_search::Shortcut::Search {
                    let full = c.launcher.open || c.menu.open.is_some();
                    c.search.toggle();
                    c.launcher.open = false;
                    c.menu.close();
                    d.drag = None;
                    let area = if full {
                        Rect {
                            x: 0,
                            y: 0,
                            w: width,
                            h: height,
                        }
                    } else {
                        c.search.damage()
                    };
                    dirty = Some(dirty.map_or(area, |r| r.union(area)));
                    if trace {
                        os::println!(
                            "search: open={} query={} results={} selected={}",
                            c.search.open,
                            c.search.query(),
                            c.search.count,
                            c.search.selected
                        );
                    }
                    continue;
                }
                if shortcut == minik_apps::quick_search::Shortcut::Consume {
                    continue;
                }
                if shortcut == minik_apps::quick_search::Shortcut::Modal && !c.search.open {
                    continue;
                }
                if c.search.open {
                    hotkeys.reserve(event.key);
                    let area = c.search.damage();
                    let app = c.search.key(event.key, &bytes[..count]);
                    if let Some(app) = app {
                        if let Err(error) =
                            open_application(app, &mut c, &mut d, &mut console, &options, &display)
                        {
                            c.launcher.error(app, error);
                        }
                        dirty = Some(Rect {
                            x: 0,
                            y: 0,
                            w: width,
                            h: height,
                        });
                    } else {
                        dirty = Some(dirty.map_or(area, |r| r.union(area)));
                    }
                    if trace && event.key & 128 == 0 {
                        os::println!(
                            "search: open={} query={} results={} selected={}",
                            c.search.open,
                            c.search.query(),
                            c.search.count,
                            c.search.selected
                        );
                    }
                    continue;
                }
                let external_damage = c.external.damage(width, &d);
                let external_state = c.external.visual_state(&d);
                if d.fullscreen.is_none()
                    && !c.launcher.open
                    && c.menu.open.is_none()
                    && c.external
                        .key(event.key, &bytes[..count], scale, preferences_before.light, &mut d)
                {
                    if external_state != c.external.visual_state(&d) {
                        let area = if active != d.active() {
                            Rect { x: 0, y: 0, w: width, h: height }
                        } else {
                            external_damage.union(c.external.damage(width, &d))
                        };
                        dirty = Some(dirty.map_or(area, |r| r.union(area)));
                    }
                    continue;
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
                        if d.apps[d.focused()] == App::Browser && d.visible(d.focused()) {
                            c.browser
                                .as_mut()
                                .ok_or(os::UNAVAILABLE)?
                                .viewport(d.windows[d.focused()]);
                        }
                    }
                    let app = d.apps[d.focused()];
                    let context = menu_context(&d, &c, width);
                    if let Some(action) = c.menu.key(event.key, context) {
                        match menu_action(action, &mut c, &mut d, &mut console, &options, &display)
                        {
                            Ok(true) if c.external.request_quit(&mut d) => return Ok(()),
                            Ok(true) => (),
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
                        d.apps[d.focused()],
                        App::Welcome | App::Files | App::Settings
                    ) && event.key == 15)
                {
                    d.next_window();
                } else if !d.visible(d.focused()) {
                    continue;
                } else if d.focused() == 0 {
                    if event.key == 1 && !manager {
                        if c.external.request_quit(&mut d) {
                            return Ok(());
                        }
                        continue;
                    }
                    c.settings.key(event.key as u16, &bytes[..count]);
                    dirty = Some(Rect {
                        x: 0,
                        y: 0,
                        w: width,
                        h: height,
                    });
                } else if d.focused() == 1 {
                    let editing = c.files_app.path_entry();
                    let status = c.files_app.status.clone();
                    c.files_app.key(event.key as u16, &bytes[..count]);
                    let pdf = dispatch_pdf(&mut c, &mut d);
                    let r = d.windows[1];
                    dirty = Some(
                        if pdf {
                            r.union(c.external.damage(width, &d))
                        } else if (editing || c.files_app.path_entry())
                            && !matches!(&bytes[..count], b"\r" | b"\n")
                            && status.as_str() == c.files_app.status.as_str()
                        {
                            Rect {
                                x: r.x + 100,
                                y: r.y + 48,
                                w: r.w - 114,
                                h: 32,
                            }
                        } else {
                            r
                        },
                    );
                } else if d.apps[d.focused()] == App::Video && d.focused() >= 2 {
                    let video = c.video.as_mut().expect("video");
                    let address_only = video.address_only(&bytes[..count]);
                    if video.key(
                        event.key,
                        &bytes[..count],
                        os::monotonic_ms()?,
                    ) {
                        let r = d.windows[d.focused()];
                        dirty = Some(if address_only { video::Video::address_damage(r) } else { r });
                    }
                } else if d.apps[d.focused()] == App::PhotoBooth && d.visible(d.focused()) {
                    if event.key & 128 == 0 || event.key >= 256 {
                        c.photo_booth.as_mut().expect("photo booth").key(event.key as u16, &bytes[..count]);
                        dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                    }
                } else if d.apps[d.focused()] == App::VoiceMemos && d.visible(d.focused()) {
                    if event.key & 128 == 0 || event.key >= 256 {
                        c.voice_memos.as_mut().expect("voice memos").key(event.key as u16, &bytes[..count], d.windows[d.focused()]);
                        dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                    }
                } else if d.apps[d.focused()] == App::Weather && d.visible(d.focused()) {
                    let weather = &mut **c.weather.as_mut().expect("weather");
                    let pinned = weather.model.settings.widget;
                    weather.key(event.key as u16, &bytes[..count], d.workspace);
                    if !pinned && weather.model.settings.widget { c.widgets.visible = true; }
                    dirty = Some(Rect { x: 0, y: 0, w: width, h: height });
                } else if d.apps[d.focused()] == App::Whiteboard && d.visible(d.focused()) {
                    if event.key & 128 == 0 {
                        c.whiteboard.as_mut().expect("whiteboard").key(event.key as u16, &bytes[..count], d.windows[d.focused()]);
                        dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                    }
                } else if d.apps[d.focused()] == App::Notes && d.focused() >= 2 && !d.hidden[d.focused()] {
                    if event.key & 128 == 0 {
                        let notes = c.notes.as_mut().expect("notes");
                        notes.layout(d.windows[d.focused()]);
                        notes.key(event.key as u16, &bytes[..count]);
                        if notes.take_dirty() {
                            dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                        }
                    }
                } else if d.apps[d.focused()] == App::Calendar && d.focused() >= 2 && !d.hidden[d.focused()] {
                    c.calendar
                        .as_mut()
                        .expect("calendar")
                        .key(event.key as u16, &bytes[..count]);
                    dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                } else if d.apps[d.focused()] == App::Activity && d.focused() >= 2 && !d.hidden[d.focused()] {
                    c.activity
                        .as_mut()
                        .expect("activity")
                        .key(event.key as u16, &bytes[..count]);
                    dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                } else if d.apps[d.focused()] == App::Photos && d.focused() >= 2 && !d.hidden[d.focused()] {
                    c.photos
                        .as_mut()
                        .expect("photos")
                        .key(event.key as u16, &bytes[..count]);
                    dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                } else if d.apps[d.focused()] == App::Store && d.focused() >= 2 && !d.hidden[d.focused()] {
                    c.store
                        .as_mut()
                        .expect("store")
                        .key(event.key as u16, &bytes[..count]);
                    dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                } else if d.apps[d.focused()] == App::Music && d.focused() >= 2 && d.visible(d.focused()) {
                    c.music
                        .as_ref()
                        .expect("music")
                        .key(event.key as u16, &bytes[..count]);
                    dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                } else if d.apps[d.focused()] == App::Mail && d.focused() >= 2 {
                    if c.mail.as_ref().expect("mail").will_load(&bytes[..count]) {
                        c.mail.as_mut().expect("mail").loading();
                        render(&display, &d, &c, d.windows[d.focused()], PaintReason::Loading)?;
                    }
                    c.mail
                        .as_mut()
                        .expect("mail")
                        .key(event.key, &bytes[..count]);
                    dirty = Some(d.windows[d.focused()]);
                } else if d.apps[d.focused()] == App::Arcade && d.focused() >= 2 && d.visible(d.focused()) {
                    if let Some(key) = game_key(event.key, &bytes[..count]) {
                        if c.arcade_key(key, os::monotonic_ms()?) {
                            dirty = Some(d.windows[d.focused()]);
                        }
                    }
                } else if matches!(d.apps[d.focused()], App::Mines | App::Tetris) && d.focused() >= 2 {
                    if let Some(key) = game_key(event.key, &bytes[..count]) {
                        let now = os::monotonic_ms()?;
                        if let Some(game) = c.mines.as_mut().filter(|_| d.apps[d.focused()] == App::Mines) {
                            game.key(key, now);
                        }
                        if let Some(game) = c.tetris.as_mut().filter(|_| d.apps[d.focused()] == App::Tetris) {
                            game.key(key, now);
                        }
                        dirty = Some(d.windows[d.focused()]);
                    }
                } else if d.apps[d.focused()] == App::Browser && d.focused() >= 2 && d.visible(d.focused()) {
                    let bytes = &bytes[..count];
                    let loading = event.key & 128 == 0
                        && c.browser.as_ref().expect("browser").will_load(bytes);
                    if loading {
                        c.browser.as_mut().expect("browser").loading();
                        render(&display, &d, &c, d.windows[d.focused()], PaintReason::Loading)?;
                    }
                    if c.browser.as_mut().expect("browser").key(event.key, bytes) {
                        let r = d.windows[d.focused()];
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
                } else if d.apps[d.focused()] == App::Terminal && d.focused() >= 2 && d.visible(d.focused()) {
                    let exited = c.terminal_exited;
                    let grid = c.terminal.as_mut().expect("terminal grid");
                    if matches!(event.key, 0x149 | 0x151) && grid.history_available() {
                        grid.scroll_view(if event.key == 0x149 { 23 } else { -23 });
                        dirty = Some(d.windows[d.focused()]);
                        if trace {
                            os::println!("terminal: history offset={}", grid.view_offset());
                        }
                    } else if !exited && count != 0 {
                        grid.input(&mut bytes[..count]);
                        if grid.scroll_view(i32::MIN) {
                            dirty = Some(d.windows[d.focused()]);
                        }
                        if pending_len + count > pending.len() {
                            return Err(os::TOO_LARGE);
                        }
                        pending[pending_len..pending_len + count].copy_from_slice(&bytes[..count]);
                        pending_len += count;
                    }
                } else {
                    match event.key {
                        1 if !manager => {
                            if c.external.request_quit(&mut d) {
                                return Ok(());
                            }
                        }
                        15 => {
                            d.next_window();
                        }
                        0x14b => d.move_window(d.focused(), -12, 0),
                        0x14d => d.move_window(d.focused(), 12, 0),
                        0x148 => d.move_window(d.focused(), 0, -12),
                        0x150 => d.move_window(d.focused(), 0, 12),
                        _ => {}
                    }
                }
            } else if event.kind == 2 {
                pointer_event = true;
                let dx = event.dx + pointer_remainder.0;
                let dy = event.dy + pointer_remainder.1;
                pointer_remainder = (dx % i64::from(scale), dy % i64::from(scale));
                let rx = (d.x + (dx / i64::from(scale)) as i32).clamp(0, width - 1);
                let ry = (d.y + (dy / i64::from(scale)) as i32).clamp(0, height - 1);
                if display.recorder.borrow().contains(rx, ry) {
                    if let Some(weather) = &mut c.weather {
                        if weather.widget_input.dragging() { weather.save(); }
                        weather.widget_input.cancel();
                    }
                    display.invalidation.borrow_mut().pointer(&mut d, dx / i64::from(scale), dy / i64::from(scale), 0);
                    d.buttons = event.buttons;
                    if d.buttons & !buttons & 1 != 0 {
                        c.menu.close();
                        c.launcher.open = false;
                        c.search.open = false;
                        display.recorder.borrow_mut().click(d.x, d.y);
                        dirty = Some(Rect { x: 0, y: 0, w: width, h: height });
                        only_cursor = false;
                    } else {
                        let area = cursor.union(d.cursor());
                        dirty = Some(dirty.map_or(area, |previous| previous.union(area)));
                    }
                    continue;
                }
                if c.search.open {
                    display.invalidation.borrow_mut().pointer(&mut d, dx / i64::from(scale), dy / i64::from(scale), 0);
                    d.buttons = event.buttons;
                    let changed = cursor.union(d.cursor());
                    if d.buttons & !buttons != 0 {
                        only_cursor = false;
                        let area = c.search.damage().union(changed);
                        let app = c.search.click(d.x, d.y);
                        if let Some(app) = app {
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
                            dirty = Some(Rect {
                                x: 0,
                                y: 0,
                                w: width,
                                h: height,
                            });
                        } else {
                            dirty = Some(dirty.map_or(area, |r| r.union(area)));
                        }
                        if trace {
                            os::println!(
                                "search: open={} query={} results={} selected={}",
                                c.search.open,
                                c.search.query(),
                                c.search.count,
                                c.search.selected
                            );
                        }
                    } else if cursor != d.cursor() {
                        dirty = Some(dirty.map_or(changed, |r| r.union(changed)));
                    }
                    continue;
                }
                let gx = (d.x + (dx / i64::from(scale)) as i32).clamp(0, width - 1);
                let gy = (d.y + (dy / i64::from(scale)) as i32).clamp(0, height - 1);
                if d.fullscreen.is_none()
                    && c.menu.open.is_none()
                    && !c.launcher.open
                    && c.external.captures(gx, gy, &d)
                {
                    let external_damage = c.external.damage(width, &d);
                    let external_state = c.external.visual_state(&d);
                    let captured_buttons = if c.external.panel { 0 } else { event.buttons };
                    display.invalidation.borrow_mut().pointer(&mut d, dx / i64::from(scale), dy / i64::from(scale), captured_buttons);
                    d.buttons = event.buttons;
                    c.external.pointer(
                        d.x,
                        d.y,
                        (dx / i64::from(scale)) as i32,
                        (dy / i64::from(scale)) as i32,
                        event.buttons,
                        buttons,
                        width,
                        height,
                        scale,
                        preferences_before.light,
                        &mut d,
                    );
                    let changed = external_state != c.external.visual_state(&d);
                    if trace && changed {
                        c.external.trace(&d);
                    }
                    only_cursor &= !changed;
                    let area = if active != d.active() {
                        Rect { x: 0, y: 0, w: width, h: height }
                    } else if changed {
                        external_damage
                            .union(c.external.damage(width, &d))
                            .union(old[focus])
                            .union(cursor)
                            .union(d.cursor())
                    } else {
                        cursor.union(d.cursor())
                    };
                    dirty = Some(dirty.map_or(area, |r| r.union(area)));
                    continue;
                }
                let menu_capture = d.fullscreen.is_none()
                    && (c.menu.open.is_some()
                        || menu::Menu::bar(
                            d.x + (dx / i64::from(scale)) as i32,
                            d.y + (dy / i64::from(scale)) as i32,
                        ));
                let space_x = d.x + (dx / i64::from(scale)) as i32;
                let space_y = d.y + (dy / i64::from(scale)) as i32;
                let space_target = (0..4).find(|index| {
                    launcher::workspace_button(width, height, *index).contains(space_x, space_y)
                });
                let space_capture = d.fullscreen.is_none() && space_target.is_some();
                if menu_capture || space_capture {
                    // Popups own the press; do not focus or drag the window beneath them.
                    display.invalidation.borrow_mut().pointer(&mut d, dx / i64::from(scale), dy / i64::from(scale), 0);
                    d.buttons = event.buttons;
                } else {
                    display.invalidation.borrow_mut().pointer(&mut d, dx / i64::from(scale), dy / i64::from(scale), event.buttons);
                }
                if buttons != d.buttons || old != d.windows || focus != d.focused() {
                    only_cursor = false;
                }
                let weather_capture = c.weather.as_ref().is_some_and(|weather| {
                    d.fullscreen.is_none() && c.widgets.visible
                        && weather.model.settings.widget && weather.model.settings.workspace == d.workspace
                        && !menu_capture && !space_capture && !c.launcher.open && !c.search.open
                        && (weather.widget_input.dragging()
                            || (weather.model.settings.bounds.contains(d.x, d.y)
                                && !d.order.iter().any(|id| d.visible(*id) && d.windows[*id].contains(d.x, d.y))))
                });
                if weather_capture {
                    d.drag = None;
                    let weather = &mut **c.weather.as_mut().expect("weather");
                    let action = weather.widget_input.pointer(&mut weather.model, d.x, d.y,
                        d.buttons & 1 != 0, buttons & 1 != 0, width, height);
                    if action == minik_apps::weather_view::WidgetAction::Save { weather.save(); }
                    if action == minik_apps::weather_view::WidgetAction::Open {
                        if let Err(error) = open_application(App::Weather, &mut c, &mut d, &mut console, &options, &display) {
                            c.launcher.error(App::Weather, error);
                        }
                    }
                    if action != minik_apps::weather_view::WidgetAction::None {
                        only_cursor = false;
                        dirty = Some(Rect { x: 0, y: 0, w: width, h: height });
                    } else {
                        let area = cursor.union(d.cursor());
                        dirty = Some(dirty.map_or(area, |r| r.union(area)));
                    }
                    continue;
                }
                if let Some(weather) = &mut c.weather {
                    if weather.widget_input.dragging() {
                        weather.save();
                        weather.widget_input.cancel();
                    }
                }
                let context = menu_context(&d, &c, width);
                let previous_menu = c.menu.open;
                let previous_popup = c.menu.damage(context);
                let control = controls::toggle_rect(width);
                if d.fullscreen.is_none()
                    && control.contains(cursor.x, cursor.y) != control.contains(d.x, d.y)
                {
                    dirty = Some(dirty.map_or(control, |area| area.union(control)));
                    only_cursor = false;
                }
                if menu_capture && event.buttons == 0 && c.menu.hover(d.x, d.y, context) {
                    let mut area = previous_popup.union(c.menu.damage(context));
                    if previous_menu != c.menu.open {
                        area = area.union(Rect {
                            x: 0,
                            y: 0,
                            w: width,
                            h: 32,
                        });
                    }
                    dirty = Some(dirty.map_or(area, |r| r.union(area)));
                    only_cursor = false;
                }
                if d.apps[d.focused()] == App::Arcade
                    && d.focused() >= 2
                    && d.visible(d.focused())
                    && !menu_capture
                    && !c.launcher.open
                {
                    display.invalidation.borrow_mut().window(App::Arcade, invalidation::Source::AppInput);
                    if c.arcade_pointer(game_rect(d.windows[d.focused()]), d.x, d.y, 0, os::monotonic_ms()?) {
                        only_cursor = false;
                        dirty = Some(d.windows[d.focused()]);
                    }
                }
                let cancel_whiteboard_pointer = !d.visible_app(App::Whiteboard)
                    || d.apps[d.focused()] != App::Whiteboard
                    || menu_capture || space_capture || c.launcher.open || c.search.open
                    || c.menu.open.is_some() || d.drag.is_some();
                if let Some(board) = &mut c.whiteboard {
                    display.invalidation.borrow_mut().window(App::Whiteboard, invalidation::Source::AppInput);
                    if cancel_whiteboard_pointer {
                        board.cancel_pointer();
                    } else if board.dragging() {
                        board.pointer(d.windows[d.focused()], d.x, d.y, d.buttons & 1 != 0, buttons & 1 != 0);
                        only_cursor = false;
                        dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                    }
                }
                if d.buttons & !buttons != 0 {
                    if space_capture {
                        let target = space_target.expect("captured workspace button") as u8;
                        switch_workspace(&mut c, &mut d, target);
                        c.menu.close();
                        c.launcher.open = false;
                        dirty = Some(Rect {
                            x: 0,
                            y: 0,
                            w: width,
                            h: height,
                        });
                        if trace {
                            os::println!(
                                "workspace: current={} moving=false target={} tags={:?}",
                                d.workspace + 1,
                                d.workspace + 1,
                                d.spaces
                            );
                        }
                        continue;
                    }
                    if menu_capture {
                        manager = true;
                        let app = d.apps[d.focused()];
                        let mut area = Rect {
                            x: 0,
                            y: 0,
                            w: width,
                            h: height,
                        };
                        if let Some(action) = c.menu.click(d.x, d.y, context) {
                            if previous_menu == Some(7)
                                && matches!(
                                    action,
                                    menu::Action::Music(_) | menu::Action::Volume(_)
                                    | menu::Action::MasterMute | menu::Action::MasterStep(_)
                                )
                            {
                                area = c.menu.damage(context);
                                if d.apps[d.focused()] == App::Music && d.visible(d.focused()) {
                                    area = area.union(d.windows[d.focused()]);
                                }
                            }
                            match menu_action(
                                action,
                                &mut c,
                                &mut d,
                                &mut console,
                                &options,
                                &display,
                            ) {
                                Ok(true) if c.external.request_quit(&mut d) => return Ok(()),
                                Ok(true) => (),
                                Ok(false) => (),
                                Err(error) => c.launcher.error(app, error),
                            }
                        } else if previous_menu == Some(7) && c.menu.open == Some(7) {
                            area = c.menu.damage(context);
                        }
                        if c.menu.open.is_some() {
                            c.launcher.open = false;
                        }
                        area = area.union(cursor).union(d.cursor());
                        dirty = Some(dirty.map_or(area, |r| r.union(area)));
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
                    if c.launcher.open {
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
                            .any(|id| d.visible(*id) && d.windows[*id].contains(d.x, d.y))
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
                    for (index, kind) in launcher::DOCK.iter().enumerate() {
                        if d.fullscreen.is_some() {
                            break;
                        }
                        if launcher::dock_item(width, height, index).contains(d.x, d.y) {
                            manager = true;
                            d.drag = None;
                            if let Some(app) = kind.app() {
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
                            } else if matches!(kind, launcher::DockItem::Trash) {
                                if let Err(error) = open_application(
                                    App::Files,
                                    &mut c,
                                    &mut d,
                                    &mut console,
                                    &options,
                                    &display,
                                )
                                .and_then(|_| c.files_app.open_trash())
                                {
                                    c.launcher.error(App::Files, error);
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
                    let id = d.focused();
                    let r = d.windows[id];
                    if d.visible(id) && d.y >= r.y + 10 && d.y < r.y + 30 {
                        let control = (d.x - r.x - 10) / 22;
                        if d.x >= r.x + 10 && d.x < r.x + 76 {
                            chrome = true;
                            match control {
                                0 if id >= 2 && !manager => {
                                    if c.external.request_quit(&mut d) {
                                        return Ok(());
                                    }
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::Browser => {
                                    c.browser = None;
                                    d.minimize(id);
                                    os::println!("browser-ui: closed; resources retire with last owner");
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::Video => {
                                    c.video = None;
                                    d.minimize(id);
                                    os::println!("video-ui: closed; decoder released, loader retires with last owner");
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::Photos => {
                                    c.photos = None;
                                    d.minimize(id);
                                    os::println!("photos-ui: closed; images/cache released");
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::Store => {
                                    if !c.store.as_mut().expect("store").can_close() {
                                        os::println!("store-ui: close refused while package operation is active");
                                    } else {
                                        d.minimize(id);
                                        os::println!("store-ui: closed; backend descriptors released; bounded state retained");
                                    }
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::Music => {
                                    c.music = None;
                                    d.minimize(id);
                                    os::println!("music-ui: closed; decoder/audio released");
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::Weather => {
                                    let widget_active = c.widgets.visible && c.weather.as_ref().expect("weather").model.settings.widget;
                                    c.weather.as_mut().expect("weather").close(widget_active);
                                    d.close(id);
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::Whiteboard => {
                                    if c.whiteboard.as_mut().expect("whiteboard").close() {
                                        c.whiteboard = None;
                                        d.minimize(id);
                                    } else {
                                        dirty = Some(r);
                                    }
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::PhotoBooth => {
                                    if c.photo_booth.as_mut().expect("photo booth").close() {
                                        c.photo_booth = None;
                                        d.close(id);
                                    } else {
                                        dirty = Some(r);
                                    }
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::VoiceMemos => {
                                    if c.voice_memos.as_mut().expect("voice memos").close() {
                                        c.voice_memos = None;
                                        d.close(id);
                                    } else {
                                        dirty = Some(r);
                                    }
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::Notes => {
                                    if c.notes.as_mut().expect("notes").close() {
                                        c.notes = None;
                                        d.minimize(id);
                                        os::println!("notes-ui: closed; saved");
                                    }
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::Calendar => {
                                    c.calendar = None;
                                    d.minimize(id);
                                    os::println!(
                                        "calendar-ui: closed; saved events reload on reopen"
                                    );
                                }
                                0 if manager && id >= 2 && d.apps[d.focused()] == App::Activity => {
                                    c.activity = None;
                                    d.minimize(id);
                                    os::println!("activity-ui: closed; sampling released");
                                }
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
                    if d.apps[d.focused()] == App::Browser
                        && d.focused() >= 2
                        && d.visible(d.focused())
                        && !chrome
                        && d.y >= r.y + 40
                    {
                        if c.browser.as_ref().expect("browser").click_will_load(
                            d.x,
                            d.y,
                            d.windows[d.focused()],
                        ) {
                            c.browser.as_mut().expect("browser").loading();
                            render(&display, &d, &c, d.windows[d.focused()], PaintReason::Loading)?;
                        }
                        c.browser
                            .as_mut()
                            .expect("browser")
                            .click(d.x, d.y, d.windows[d.focused()]);
                    }
                    let client_click =
                        !chrome && d.visible(id) && r.contains(d.x, d.y) && d.y >= r.y + 40;
                    if client_click {
                        if id == 0 {
                            c.settings.click(d.x, d.y, r, d.workspace);
                        }
                        if id == 1 {
                            c.files_app.click(d.x, d.y, r);
                            if dispatch_pdf(&mut c, &mut d) {
                                dirty = Some(Rect { x: 0, y: 0, w: width, h: height });
                            }
                        }
                        if id >= 2 {
                            let now = os::monotonic_ms()?;
                            if let Some(video) =
                                c.video.as_mut().filter(|_| d.apps[d.focused()] == App::Video)
                            {
                                video.click(d.x, d.y, r, now);
                            }
                            if let Some(game) = c.mines.as_mut().filter(|_| d.apps[d.focused()] == App::Mines)
                            {
                                game.pointer(game_rect(r), d.x, d.y, d.buttons & !buttons, now);
                            }
                            if let Some(game) =
                                c.tetris.as_mut().filter(|_| d.apps[d.focused()] == App::Tetris)
                            {
                                game.pointer(game_rect(r), d.x, d.y, d.buttons & !buttons, now);
                            }
                            if d.apps[d.focused()] == App::Music {
                                c.music.as_ref().expect("music").click(d.x, d.y, r);
                            }
                            if d.apps[d.focused()] == App::Arcade {
                                c.arcade_pointer(game_rect(r), d.x, d.y, d.buttons & !buttons, now);
                            }
                            if d.apps[d.focused()] == App::Whiteboard {
                                c.whiteboard.as_mut().expect("whiteboard").pointer(r, d.x, d.y, d.buttons & 1 != 0, buttons & 1 != 0);
                            }
                            if d.apps[d.focused()] == App::VoiceMemos && d.buttons & !buttons & 1 != 0 {
                                c.voice_memos.as_mut().expect("voice memos").click(d.x, d.y, r);
                            }
                            if d.apps[d.focused()] == App::Weather {
                                let weather = c.weather.as_mut().expect("weather");
                                if let Some(action) = minik_apps::weather_view::Layout::new(r).hit(&weather.model, d.x, d.y) {
                                    weather.action(action, d.workspace);
                                    if action == minik_apps::weather_view::Action::Pin {
                                        c.widgets.visible = true;
                                    }
                                    dirty = Some(Rect { x: 0, y: 0, w: width, h: height });
                                }
                            }
                            if d.apps[d.focused()] == App::PhotoBooth && d.buttons & !buttons & 1 != 0 {
                                c.photo_booth.as_mut().expect("photo booth").click(d.x, d.y, r);
                            }
                            if d.apps[d.focused()] == App::Notes {
                                let notes = c.notes.as_mut().expect("notes");
                                notes.layout(r);
                                notes.click(d.x, d.y, r);
                            }
                            if d.apps[d.focused()] == App::Calendar {
                                c.calendar.as_mut().expect("calendar").click(d.x, d.y, r);
                            }
                            if d.apps[d.focused()] == App::Activity {
                                c.activity.as_mut().expect("activity").click(d.x, d.y, r);
                            }
                            if d.apps[d.focused()] == App::Photos {
                                c.photos.as_mut().expect("photos").click(d.x, d.y, r);
                            }
                            if d.apps[d.focused()] == App::Store {
                                c.store.as_mut().expect("store").click(d.x, d.y, r);
                            }
                            if d.apps[d.focused()] == App::Mail {
                                if c.mail.as_ref().expect("mail").will_load_click(d.x, d.y, r) {
                                    c.mail.as_mut().expect("mail").loading();
                                    render(&display, &d, &c, r, PaintReason::Loading)?;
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
                hotkeys = minik_apps::quick_search::Hotkeys::default();
                if let Some(board) = &mut c.whiteboard { board.cancel_pointer(); }
                if c.search.open {
                    let area = c.search.damage();
                    c.search.open = false;
                    dirty = Some(dirty.map_or(area, |r| r.union(area)));
                }
                if let Some(browser) = &mut c.browser {
                    browser.input_loss();
                    dirty = Some(dirty.map_or(d.windows[d.focused()], |r| r.union(d.windows[d.focused()])));
                }
                if let Some(weather) = &mut c.weather {
                    if weather.widget_input.dragging() { weather.save(); }
                    weather.widget_input.cancel();
                }
                os::eprintln!(
                    "minikwm: input loss count={} (drag cancelled)",
                    event.errors
                );
            }
            if d.visible_app(App::Browser)
                && old[App::Browser.window_id()] != d.windows[App::Browser.window_id()]
            {
                c.browser.as_mut().expect("browser").viewport(d.windows[App::Browser.window_id()]);
                dirty = Some(dirty.map_or(d.windows[App::Browser.window_id()], |r| r.union(d.windows[App::Browser.window_id()])));
            }
            if cursor != d.cursor() || old != d.windows || focus != d.focused() {
                let mut changed = cursor.union(d.cursor());
                for id in 0..minik_apps::wm::WINDOWS {
                    if old[id] != d.windows[id]
                        || (focus != d.focused() && (id == focus || id == d.focused()))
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
            if trace && event.kind == 1 && d.focused() == 1 {
                os::println!("files: {}", c.files_app.status.as_str());
            }
            if trace
                && d.apps[d.focused()] == App::Mail
                && d.focused() >= 2
                && (event.kind == 1 || buttons != d.buttons)
            {
                os::println!("mail: {}", c.mail.as_ref().expect("mail").trace_status());
            }
            if trace && event.kind == 2 && d.focused() == 0 && buttons != d.buttons {
                os::println!("settings: {}", c.settings.status.as_str());
            }
            if focus != d.focused() {
                let dock = launcher::dock(width, height);
                dirty = Some(dirty.expect("changed").union(dock).union(Rect {
                    x: 0,
                    y: 0,
                    w: width,
                    h: 40,
                }));
            }
            if event.kind == 2
                && d.fullscreen.is_none()
                && launcher::hovered(width, height, cursor.x, cursor.y)
                    != launcher::hovered(width, height, d.x, d.y)
            {
                for index in [
                    launcher::hovered(width, height, cursor.x, cursor.y),
                    launcher::hovered(width, height, d.x, d.y),
                ]
                .into_iter()
                .flatten()
                {
                    let area = launcher::dock_damage(width, height, index);
                    dirty = Some(dirty.map_or(area, |previous| previous.union(area)));
                }
                only_cursor = false;
            }
            if event.kind == 2
                && d.visible(1)
                && desktop_apps::Files::toolbar_hover(cursor.x, cursor.y, d.windows[1])
                    != desktop_apps::Files::toolbar_hover(d.x, d.y, d.windows[1])
            {
                let r = d.windows[1];
                let area = Rect {
                    x: r.x + 1,
                    y: r.y + 48,
                    w: r.w - 2,
                    h: 32,
                };
                dirty = Some(dirty.map_or(area, |previous| previous.union(area)));
                only_cursor = false;
            }
            if event.kind == 2 {
                for id in 0..minik_apps::wm::WINDOWS {
                    let r = d.windows[id];
                    let controls = Rect {
                        x: r.x + 8,
                        y: r.y + 4,
                        w: 70,
                        h: 32,
                    };
                    if d.visible(id)
                        && controls.contains(cursor.x, cursor.y) != controls.contains(d.x, d.y)
                    {
                        dirty = Some(dirty.map_or(controls, |previous| previous.union(controls)));
                        only_cursor = false;
                    }
                }
            }
            if focus != d.focused()
                || (buttons & 1 != 0 && d.buttons & 1 == 0)
                || (event.kind == 1 && old != d.windows)
            {
                let id = d.focused();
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
            if trace && event.kind == 2 {
                os::println!(
                    "world: input pointer={},{} buttons={} settings-window={},{} drag={}",
                    d.x,
                    d.y,
                    d.buttons,
                    d.windows[0].x,
                    d.windows[0].y,
                    d.drag.is_some()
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
                let bells = grid.bells;
                let plain = grid.plain_echo(&bytes[..count]);
                let window = d.windows[App::Terminal.window_id()];
                let echo = Rect {
                    x: window.x + 16 + grid.x as i32 * 10,
                    y: window.y + 48 + grid.y as i32 * 20,
                    w: (count as i32 + 1) * 10,
                    h: 20,
                };
                let mut overflow = false;
                display.invalidation.borrow_mut().terminal(grid, &bytes[..count], |reply| {
                    if pending_len + reply.len() <= pending.len() {
                        pending[pending_len..pending_len + reply.len()].copy_from_slice(reply);
                        pending_len += reply.len();
                    } else {
                        overflow = true;
                    }
                });
                if grid.bells != bells
                    && c.widgets.attention.observe(grid.bells, os::monotonic_ms()?)
                {
                    if d.fullscreen.is_none() {
                        let area = widgets::Widgets::attention_bounds(width);
                        dirty = Some(dirty.map_or(area, |r| r.union(area)));
                        only_cursor = false;
                    }
                    os::println!(
                        "controls: terminal BEL total={} quiet={}",
                        grid.bells,
                        c.widgets.attention.quiet
                    );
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
                    if d.visible_app(App::Terminal) {
                        dirty = Some(dirty.map_or(footer, |r| r.union(footer)));
                    }
                }
                if d.visible_app(App::Terminal) {
                    only_cursor = false;
                    let changed = if plain { echo } else { window };
                    dirty = Some(dirty.map_or(changed, |r| r.union(changed)));
                    if trace && plain {
                        os::println!("terminal: echo damage={}x{}", echo.w, echo.h);
                    }
                }
            }
            if !c.terminal_exited {
                if let Some(status) = os::runtime::wait_poll(console.pid)? {
                    c.terminal_exited = true;
                    c.terminal_status = Buffer::default();
                    write!(c.terminal_status, "SHELL EXIT {} / F10: CLOSE", status)
                        .map_err(|_| os::TOO_LARGE)?;
                    if d.visible_app(App::Terminal) {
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
        if let Some(camera) = &mut c.photo_booth {
            camera.service(now, d.visible_app(App::PhotoBooth));
            if camera.take_dirty() && d.visible_app(App::PhotoBooth) {
                only_cursor = false;
                let area = d.windows[App::PhotoBooth.window_id()];
                dirty = Some(dirty.map_or(area, |r| r.union(area)));
            }
        }
        if let Some(memos) = &mut c.voice_memos {
            memos.service(now);
            if memos.take_dirty() && d.visible_app(App::VoiceMemos) {
                only_cursor = false;
                let area = d.windows[App::VoiceMemos.window_id()];
                dirty = Some(dirty.map_or(area, |r| r.union(area)));
            }
        }
        let weather_widgets_visible = c.widgets.visible;
        if let Some(weather) = &mut c.weather {
            let widget_active = weather_widgets_visible && weather.model.settings.widget
                && weather.model.settings.workspace == d.workspace && d.fullscreen.is_none();
            let active = d.visible_app(App::Weather) || widget_active;
            if weather.service(now, active, width, height) {
                only_cursor = false;
                dirty = Some(Rect { x: 0, y: 0, w: width, h: height });
            }
        }
        let widget_update = c.widgets.sample(now, trace)?;
        let widget_changed = widget_update.telemetry || widget_update.attention;
        if widget_update.attention && d.fullscreen.is_none() {
            let area = widgets::Widgets::attention_bounds(width);
            dirty = Some(dirty.map_or(area, |r| r.union(area)));
            only_cursor = false;
        }
        if let Some(browser) = &mut c.browser {
            let changed = display.invalidation.borrow_mut().browser(|| browser.tick(now));
            if changed && d.visible_app(App::Browser) && d.visible_app(App::Browser) {
                only_cursor = false;
                dirty = Some(dirty.map_or(d.windows[App::Browser.window_id()], |r| r.union(d.windows[App::Browser.window_id()])));
            }
        }
        if let Some(notes) = &mut c.notes {
            notes.service(os::monotonic_ms()?);
            if notes.take_dirty() && d.visible_app(App::Notes) && d.visible_app(App::Notes) {
                only_cursor = false;
                dirty = Some(dirty.map_or(d.windows[App::Notes.window_id()], |r| r.union(d.windows[App::Notes.window_id()])));
            }
        }
        if let Some(store) = &mut c.store {
            store.service();
            if store.take_dirty() && d.visible_app(App::Store) && d.visible_app(App::Store) {
                only_cursor = false;
                dirty = Some(dirty.map_or(d.windows[App::Store.window_id()], |r| r.union(d.windows[App::Store.window_id()])));
            }
        }
        if d.visible_app(App::Activity) && d.visible_app(App::Activity) {
            if let Some(activity) = &mut c.activity {
                activity.service();
                if activity.take_dirty() {
                    only_cursor = false;
                    dirty = Some(dirty.map_or(d.windows[App::Activity.window_id()], |r| r.union(d.windows[App::Activity.window_id()])));
                }
            }
        }
        if let Some(music) = &c.music {
            music.service();
            if music.take_dirty() {
                let mut area = (d.visible_app(App::Music) && d.visible_app(App::Music)).then_some(d.windows[App::Music.window_id()]);
                if c.menu.open == Some(7) {
                    let panel = controls::bounds(width);
                    area = Some(area.map_or(panel, |r| r.union(panel)));
                }
                if let Some(area) = area {
                    only_cursor = false;
                    dirty = Some(dirty.map_or(area, |r| r.union(area)));
                    if trace {
                        music.trace();
                    }
                }
            }
        }
        if c.video.is_some() {
            let now = os::monotonic_ms()?;
            let active = d.visible_app(App::Video)
                && d.focused() == App::Video.window_id()
                && d.visible_app(App::Video)
                && !c.launcher.open
                && !c.search.open
                && (d.fullscreen.is_some() || !c.external.owns_input(&d))
                && c.menu.open.is_none();
            if active && options.repeat && c.video.as_ref().expect("video").ended() {
                performance = VideoPerformance::default();
            }
            let was_ended = c.video.as_ref().expect("video").ended();
            let changed = c.video.as_mut().expect("video").tick(now, active);
            let decoded = os::monotonic_ms()?.saturating_sub(now);
            performance.decode_ms += decoded;
            performance.max_decode_ms = performance.max_decode_ms.max(decoded);
            if changed
                && active
                && !display.recorder.borrow().visible
                && (dirty.is_none() || only_cursor)
                && c.video.as_ref().expect("video").playing()
            {
                world_activity = true;
                let (scale_submit, present) = render_video_frame(&display, &d, &c)?;
                performance.scale_submit_ms += scale_submit;
                performance.present_ms += present;
                performance.frames += 1;
                if now.saturating_sub(video_controls) >= 250 {
                    let compose = os::monotonic_ms()?;
                    render(&display, &d, &c, video::Video::controls(d.windows[App::Video.window_id()]), PaintReason::VideoControls)?;
                    performance.compose_ms += os::monotonic_ms()?.saturating_sub(compose);
                    video_controls = now;
                }
                let cursor_dirty = dirty.take().is_some();
                if cursor_dirty {
                    render(&display, &d, &c, cursor_start, PaintReason::CursorOld)?;
                    render(&display, &d, &c, d.cursor(), PaintReason::CursorNew)?;
                    performance.cursor_paints += 1;
                }
                if trace && cursor_dirty {
                    os::println!("minikwm: cursor={},{}", d.x, d.y);
                    c.video.as_ref().expect("video").trace(d.windows[App::Video.window_id()]);
                    os::println!("minikwm: repaint complete");
                }
            } else if changed && d.visible_app(App::Video) && d.visible_app(App::Video) {
                only_cursor = false;
                dirty = Some(dirty.map_or(d.windows[App::Video.window_id()], |r| r.union(d.windows[App::Video.window_id()])));
            }
            if trace && d.visible_app(App::Video) && dirty.is_some() {
                c.video.as_ref().expect("video").trace(d.windows[App::Video.window_id()]);
            }
            if !was_ended && c.video.as_ref().expect("video").ended() {
                os::println!("video: wm-cumulative-at-eof frames={} decode-ms={} scale-submit-ms={} compose-ms={} present-ms={} max-poll-playing-ms={} max-poll-paused-ms={} max-decode-ms={} cursor-only={}",
                    performance.frames,performance.decode_ms,performance.scale_submit_ms,performance.compose_ms,performance.present_ms,
                    performance.poll_playing_ms,performance.poll_paused_ms,performance.max_decode_ms,performance.cursor_paints);
            }
        }
        if c.mines.is_some() || c.tetris.is_some() || c.arcade.is_some() {
            let now = os::monotonic_ms()?;
            let active = matches!(d.apps[d.focused()], App::Mines | App::Tetris | App::Arcade)
                && d.visible(d.focused())
                && !c.launcher.open
                && !c.search.open
                && (d.fullscreen.is_some() || !c.external.owns_input(&d))
                && c.menu.open.is_none();
            let mut changed = false;
            if let Some(game) = &mut c.arcade {
                if !(active && d.apps[d.focused()] == App::Arcade) {
                    game.suspend(now);
                }
                changed |= game.tick(now);
            }
            let arcade_mines = d.apps[d.focused()] == App::Arcade
                && c.arcade
                    .as_deref()
                    .is_some_and(arcade_client::Games::is_mines);
            let arcade_tetris = d.apps[d.focused()] == App::Arcade
                && c.arcade
                    .as_deref()
                    .is_some_and(arcade_client::Games::is_tetris);
            if let Some(game) = &mut c.mines {
                if !(active && (d.apps[d.focused()] == App::Mines || arcade_mines)) && !game.paused {
                    changed |= game.key(GameKey::Pause, now);
                }
                changed |= game.tick(now);
                if trace && d.apps[d.focused()] == App::Mines && dirty.is_some() {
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
                if !(active && (d.apps[d.focused()] == App::Tetris || arcade_tetris)) && !game.paused {
                    changed |= game.key(GameKey::Pause, now);
                }
                changed |= game.tick(now);
                if trace && d.apps[d.focused()] == App::Tetris && dirty.is_some() {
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
            if trace && d.apps[d.focused()] == App::Arcade && (dirty.is_some() || changed) {
                c.arcade
                    .as_ref()
                    .expect("arcade")
                    .trace(c.mines.as_ref(), c.tetris.as_ref());
            }
            if changed {
                for app in [App::Mines, App::Tetris, App::Arcade] {
                    if d.visible_app(app) {
                        only_cursor = false;
                        let window = d.windows[app.window_id()];
                        dirty = Some(dirty.map_or(window, |r| r.union(window)));
                    }
                }
            }
        }
        if widget_changed && c.menu.open == Some(7) && d.fullscreen.is_none() {
            let area = controls::bounds(width).union(if c.widgets.visible {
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
            });
            dirty = Some(dirty.map_or(area, |r| r.union(area)));
            only_cursor = false;
        }
        let light = c.settings.prefs.light;
        c.external.theme(scale, light, &mut d);
        let external_damage = c.external.damage(width, &d);
        let external_state = c.external.visual_state(&d);
        let external_active = d.active();
        if c.external.pump(os::monotonic_ms()?, &mut d, trace) {
            if trace {
                report_memory("gui-frame")?;
            }
            if c.external.quit_ready() {
                return Ok(());
            }
            if external_state != c.external.visual_state(&d) {
                let area = if external_active != d.active() {
                    Rect { x: 0, y: 0, w: width, h: height }
                } else {
                    external_damage.union(c.external.damage(width, &d))
                };
                dirty = Some(dirty.map_or(area, |r| r.union(area)));
                only_cursor = false;
            } else {
                let start = os::monotonic_ms()?;
                let mut regions = 0;
                let mut pixels = 0;
                for area in c.external.frame_damage(&d) {
                    if let Some(other) = dirty {
                        dirty = Some(other.union(area));
                        only_cursor = false;
                    } else {
                        render(&display, &d, &c, area, PaintReason::ExternalDamage)?;
                        regions += 1;
                        pixels += area.w * area.h;
                    }
                }
                if trace && regions != 0 {
                    os::println!(
                        "gui: paint regions={} pixels={} ms={}",
                        regions,
                        pixels,
                        os::monotonic_ms()?.saturating_sub(start)
                    );
                    os::println!("minikwm: repaint complete");
                }
            }
        }
        if c.background_workspace != d.workspace {
            // Focusing an app can change workspace without switch_workspace().
            if let Some(weather) = &mut c.weather {
                if weather.widget_input.dragging() { weather.save(); }
                weather.widget_input.cancel();
            }
            c.background_workspace = d.workspace;
            let choice = c.settings.prefs.backgrounds[d.workspace as usize];
            // Explicit CLI wallpaper remains an override until a Settings selection.
            if c.wallpaper.is_empty() && choice != c.active_background {
                if let Some(old) = c.world.as_mut() {
                    old.suspend_cache();
                }
                let candidate = if choice < 3 {
                    Ok(None)
                } else {
                    world::CachedPicture::load(
                        choice,
                        Size {
                            width: display.info.width as u32,
                            height: display.info.height as u32,
                        },
                    )
                    .map(Some)
                };
                match candidate {
                    Ok(candidate) => {
                        c.world = candidate;
                        c.active_background = choice;
                        os::println!(
                            "world: workspace={} restored={choice}",
                            d.workspace + 1
                        );
                    }
                    Err(error) => {
                        c.world = None;
                        c.active_background = 0;
                        c.settings.status.set("").expect("empty");
                        let _ = write!(
                            c.settings.status,
                            "Workspace {} background failed: {error}; temporary Aurora; saved choice retained",
                            d.workspace + 1
                        );
                        os::eprintln!("world: {}", c.settings.status.as_str());
                    }
                }
                c.world_motion = world::Motion::default();
            }
            dirty = Some(Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            });
            only_cursor = false;
            world_input = true;
        }
        if c.settings.need_thumbnails {
            c.settings.need_thumbnails = false;
            match world::Thumbnails::load() {
                Ok(thumbs) => c.settings.thumbnails = Some(thumbs),
                Err(error) => {
                    c.settings.status.set("").expect("empty");
                    let _ = write!(c.settings.status, "Thumbnail load failed: {error}");
                    os::eprintln!("world: {}", c.settings.status.as_str());
                }
            }
            dirty = Some(Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            });
            only_cursor = false;
        }
        if let Some((workspace, choice)) = c.settings.background_request.take() {
            if let Some(old) = c.world.as_mut() {
                old.suspend_cache();
            }
            let candidate = if choice < 3 {
                Ok(None)
            } else {
                world::CachedPicture::load(
                    choice,
                    Size {
                        width: display.info.width as u32,
                        height: display.info.height as u32,
                    },
                )
                .map(Some)
            };
            if trace {
                report_memory("world-candidate")?;
            }
            match candidate {
                Ok(candidate) => {
                    let previous = c.settings.prefs;
                    c.settings.prefs.backgrounds[workspace as usize] = choice;
                    if c.settings.save(previous) {
                        if workspace == d.workspace {
                            c.world = candidate;
                            c.active_background = choice;
                            c.wallpaper = &[];
                            c.wallpaper_dimensions = (0, 0);
                            c.world_motion = world::Motion::default();
                        }
                        os::println!(
                            "world: workspace={} selected={choice} source={}; motion={}",
                            workspace + 1,
                            if choice < 3 {
                                "original"
                            } else {
                                "native JPEG decoded/cached"
                            },
                            c.settings.prefs.motion
                        );
                        if trace {
                            report_memory("world-selected")?;
                        }
                    } else {
                        drop(candidate);
                        if trace {
                            report_memory("world-save-rollback")?;
                        }
                    }
                }
                Err(error) => {
                    c.settings.status.set("").expect("empty");
                    let _ = write!(
                        c.settings.status,
                        "Photograph load failed: {error}; previous background retained"
                    );
                    os::eprintln!("world: {}", c.settings.status.as_str());
                }
            }
            dirty = Some(Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            });
            only_cursor = false;
            world_input = true;
            if let Some(old) = c.world.as_mut() {
                if let Err(error) = old.restore_cache() {
                    c.settings.status.set("").expect("empty");
                    let _ = write!(
                        c.settings.status,
                        "Cache restore failed: {error}; previous source retained; motion paused"
                    );
                    os::eprintln!("world: {}", c.settings.status.as_str());
                }
            }
            if trace {
                report_memory("world-commit-or-rollback")?;
            }
        }
        let busy = world_input
            || world_activity
            || d.drag.is_some()
            || d.buttons != 0
            || dirty.is_some();
        let motion_enabled = c.settings.prefs.motion;
        let animate = c.world.as_ref().is_some_and(world::CachedPicture::cached)
            && c.world_motion
                .tick(os::monotonic_ms()?, motion_enabled, busy);
        let motion_started = if animate { os::monotonic_ms()? } else { 0 };
        if animate {
            let phase = c.world_motion.phase();
            c.world.as_mut().expect("world photo").refresh(phase);
            dirty = Some(Rect {
                x: 0,
                y: 0,
                w: width,
                h: height,
            });
            only_cursor = false;
            if trace {
                os::println!(
                    "world: animated phase={phase} cached JPEG; input/drag pause enforced"
                );
            }
        }
        if display.recorder.borrow_mut().take_full_repaint() {
            dirty = Some(Rect { x: 0, y: 0, w: width, h: height });
            only_cursor = false;
        }
        if let Some(dirty) = dirty {
            if only_cursor && pointer_event {
                render(&display, &d, &c, cursor_start, PaintReason::CursorOld)?;
                render(&display, &d, &c, d.cursor(), PaintReason::CursorNew)?;
            } else {
                render(&display, &d, &c, dirty, PaintReason::Dirty)?;
            }
            if animate {
                c.world_motion
                    .rendered(os::monotonic_ms()?.saturating_sub(motion_started));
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
            render(&display, &d, &c, widget_area, PaintReason::Widget)?;
            performance.compose_ms += os::monotonic_ms()?.saturating_sub(start);
        }
        let external_damage = c.external.damage(width, &d);
        let external_active = d.active();
        if c.external.begin_credit(os::monotonic_ms()?, &mut d) {
            external_pending_damage = Some(if external_active != d.active() {
                Rect { x: 0, y: 0, w: width, h: height }
            } else {
                external_damage.union(c.external.damage(width, &d))
            });
        }
        let recorder_changed = display.recorder.borrow_mut().tick();
        if recorder_changed {
            render(&display, &d, &c, recorder_view::Recorder::bounds(), PaintReason::Widget)?;
        }
        let now = os::monotonic_ms()?;
        let mut fds = [os::PollFd::default(); 16];
        let (count, external_deadline) = c.external.wait_sources(&mut fds, now);
        let mut deadline = (now / 1000 + 1).saturating_mul(1000).min(external_deadline);
        if let Some(notes) = &c.notes {
            deadline = deadline.min(notes.wake_deadline());
        }
        if let Some(camera) = &c.photo_booth {
            deadline = deadline.min(camera.wake_deadline(d.visible_app(App::PhotoBooth)));
        }
        if c.store.as_ref().is_some_and(|store| store.background_job()) {
            // Store's existing child-completion API has no descriptor.
            deadline = deadline.min(now.saturating_add(50));
        }
        if c.music.as_ref().is_some_and(|music| music.playback().playing) {
            deadline = deadline.min(now.saturating_add(10));
        }
        if c.video.as_ref().is_some_and(|video| video.playing()) {
            deadline = deadline.min(now.saturating_add(4));
        }
        if c.mines.as_ref().is_some_and(|game| !game.paused)
            || c.tetris.as_ref().is_some_and(|game| !game.paused)
            || c.arcade.as_deref().is_some_and(arcade_client::Games::needs_tick)
            || display.recorder.borrow().needs_scene()
            || c.voice_memos.is_some()
        {
            // Preserve the existing active simulation/capture servicing cadence.
            deadline = deadline.min(now.saturating_add(4));
        }
        if let Some(browser) = &c.browser {
            deadline = deadline.min(browser.wake_deadline(now));
        }
        if c.world.as_ref().is_some_and(world::CachedPicture::cached) && c.settings.prefs.motion {
            // Motion's elapsed-time accumulator clips deltas at 250 ms.
            deadline = deadline.min(now.saturating_add(100));
        }
        let input_ready = c.external.input_ready();
        if external_pending_damage.is_some()
            || input_ready && display.pending.borrow().len != 0
        {
            continue;
        }
        let events = os::DESKTOP_READY_COMPLETION | os::DESKTOP_READY_FDS | os::DESKTOP_READY_DEADLINE
            | if input_ready { os::DESKTOP_READY_INPUT } else { 0 };
        let wait_started = if trace { os::monotonic_ms()? } else { 0 };
        let ready = display.lease.wait_events(
            deadline,
            Some((os::display::completion_word(), completion_epoch)),
            &mut fds[..count], events,
        )?;
        if trace {
            let finished = os::monotonic_ms()?;
            wait_calls += 1;
            waited_ms += finished.saturating_sub(wait_started);
            if finished >= wait_report_at {
                os::println!("wm: wait-summary calls={} parked-ms={} last-ready={} sources={} fds={}",
                    wait_calls, waited_ms, ready, events, count);
                wait_report_at = finished.saturating_add(1000);
            }
        }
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
