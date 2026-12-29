use super::{Rect, Row};
use minik_apps::{
    desktop::{child_path, parent_path, Text},
    image::{self, Size},
    photos::{Bitmap, Error, INPUT_LIMIT},
};
use minik_user as os;

const PAGE: usize = 6;
const TW: usize = 192;
const TH: usize = 128;
const CACHE_PAGES: usize = PAGE * TW * TH * 4 / 4096;

fn available(limit: u64) -> os::Result<usize> {
    let pid = unsafe { os::raw_syscall(os::SELF_PID, 0, 0, 0, 0) };
    if pid <= 0 {
        return Err(pid);
    }
    for index in 0..16 {
        if let Some(info) = os::runtime::process_info(index)? {
            if info.pid == pid as u64 {
                return Ok(limit.saturating_sub(info.owned_frames).saturating_sub(16) as usize);
            }
        }
    }
    Err(os::UNAVAILABLE)
}
struct Memory {
    address: u64,
    pages: usize,
}
impl Memory {
    fn new(pages: usize, limit: u64) -> os::Result<Self> {
        let headroom = available(limit)?;
        if headroom < pages || os::memory_info()?.free_pages < pages as u64 + 32 {
            return Err(os::NO_MEMORY);
        }
        os::println!(
            "photos-memory: reserve={} headroom={} limit={} protected=16",
            pages,
            headroom,
            limit
        );
        Ok(Self {
            address: os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?,
            pages,
        })
    }
    fn bytes(&self, length: usize) -> &[u8] {
        assert!(length <= self.pages * 4096);
        unsafe { core::slice::from_raw_parts(self.address as *const u8, length) }
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.address as *mut u8, self.pages * 4096) }
    }
    fn pixels(&self) -> &[u32] {
        unsafe { core::slice::from_raw_parts(self.address as *const u32, self.pages * 1024) }
    }
    fn pixels_mut(&mut self) -> &mut [u32] {
        unsafe { core::slice::from_raw_parts_mut(self.address as *mut u32, self.pages * 1024) }
    }
}
impl Drop for Memory {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.address, self.pages) {
            os::eprintln!("photos: release: {}", os::error_message(error));
        }
    }
}
struct Image {
    memory: Memory,
    length: usize,
    bitmap: Option<Bitmap>,
    width: usize,
    height: usize,
    natural: Size,
}
impl Image {
    fn load(path: &str, limit: u64) -> Result<Self, Failure> {
        let stat = os::control::stat(path)?;
        if stat.size > INPUT_LIMIT as u64 {
            return Err(Failure::Image(Error::Oversize));
        }
        let mut memory = Memory::new(INPUT_LIMIT / 4096, limit)?;
        let input = os::text::Input::open(Some(path))?;
        let mut length = 0;
        loop {
            let count = input.read(&mut memory.bytes_mut()[length..])?;
            if count == 0 {
                break;
            }
            length += count;
            if length == INPUT_LIMIT {
                let mut extra = [0];
                if input.read(&mut extra)? != 0 {
                    return Err(Failure::Image(Error::Oversize));
                }
                break;
            }
        }
        let data = memory.bytes(length);
        if data.starts_with(b"BM") {
            let bitmap = Bitmap::parse(data).map_err(Failure::Image)?;
            return Ok(Self {
                memory,
                length,
                bitmap: Some(bitmap),
                width: bitmap.width,
                height: bitmap.height,
                natural: Size {
                    width: bitmap.width as u32,
                    height: bitmap.height as u32,
                },
            });
        }
        if !data.starts_with(b"\x89PNG\r\n\x1a\n") && !data.starts_with(b"\xff\xd8") {
            return Err(Failure::Image(Error::Unsupported));
        }
        if length > image::INPUT {
            return Err(Failure::Codec(image::Error::Capacity));
        }
        let scratch_pages = available(limit)?.min(image::SCRATCH / 4096);
        if scratch_pages < 16 {
            return Err(Failure::System(os::NO_MEMORY));
        }
        let mut scratch = Memory::new(scratch_pages, limit)?;
        let mut probe = [0; 4];
        let natural = image::decode(
            data,
            scratch.bytes_mut(),
            &mut probe,
            Size {
                width: 1,
                height: 1,
            },
        )
        .map_err(Failure::Codec)?
        .natural;
        drop(scratch);
        let size = natural.bounded().map_err(Failure::Codec)?;
        let length = size.pixels().map_err(Failure::Codec)? * 4;
        let mut output = Memory::new(length.div_ceil(4096), limit)?;
        let scratch_pages = available(limit)?.min(image::SCRATCH / 4096);
        if scratch_pages < 16 {
            return Err(Failure::System(os::NO_MEMORY));
        }
        let mut scratch = Memory::new(scratch_pages, limit)?;
        image::decode(data, scratch.bytes_mut(), output.bytes_mut(), size)
            .map_err(Failure::Codec)?;
        Ok(Self {
            memory: output,
            length,
            bitmap: None,
            width: size.width as usize,
            height: size.height as usize,
            natural,
        })
    }
    fn pixel(&self, x: usize, y: usize) -> u32 {
        if let Some(bitmap) = self.bitmap {
            bitmap
                .pixel(self.memory.bytes(self.length), x, y)
                .expect("validated image coordinates")
        } else {
            let at = (y * self.width + x) * 4;
            let rgba = &self.memory.bytes(self.length)[at..at + 4];
            let rgb = (rgba[0] as u32) << 16 | (rgba[1] as u32) << 8 | rgba[2] as u32;
            minik_apps::ui::blend(0x15191f, rgb, rgba[3])
        }
    }
}
#[derive(Clone, Copy)]
enum Failure {
    System(i64),
    Image(Error),
    Codec(image::Error),
}
impl From<i64> for Failure {
    fn from(value: i64) -> Self {
        Self::System(value)
    }
}
impl Failure {
    fn label(self) -> &'static str {
        match self {
            Self::System(code) => os::error_message(code),
            Self::Image(Error::Unsupported) => {
                "Unsupported: PNG, JPEG or uncompressed 24/32-bit BMP required"
            }
            Self::Image(Error::Corrupt) => "Corrupt or truncated BMP",
            Self::Image(Error::Oversize) => "Too large: 512 KiB / 524288 pixels / 2048 per side",
            Self::Codec(image::Error::Capacity) => {
                "Too large: JPEG/PNG 256 KiB input / bounded decoder memory"
            }
            Self::Codec(image::Error::Busy) => "Image decoder busy; retry",
            Self::Codec(_) => "Corrupt or unsupported JPEG/PNG image",
        }
    }
}

pub struct Photos {
    path: Text<127>,
    entries: [os::DirectoryEntry; PAGE],
    errors: [Option<Failure>; PAGE],
    ready: [bool; PAGE],
    count: usize,
    offset: usize,
    selected: usize,
    more: bool,
    cache: Option<Memory>,
    image: Option<Image>,
    zoom: i32,
    status: Text<192>,
    frame_limit: u64,
}
impl Photos {
    pub fn new(profile: bool) -> Self {
        let mut app = Self {
            path: Text::default(),
            entries: [os::DirectoryEntry::EMPTY; PAGE],
            errors: [None; PAGE],
            ready: [false; PAGE],
            count: 0,
            offset: 0,
            selected: 0,
            more: false,
            cache: None,
            image: None,
            zoom: 1,
            status: Text::default(),
            frame_limit: if profile { 2048 } else { 512 },
        };
        app.path.set("/data/photos").expect("constant path");
        app.refresh();
        app
    }
    fn fail(&mut self, error: Failure) {
        self.status.set(error.label()).expect("bounded error");
        os::eprintln!("photos: {}", self.status.as_str());
    }
    fn refresh_result(&mut self) -> Result<(), Failure> {
        self.image = None;
        self.cache = None;
        self.count = 0;
        self.more = false;
        self.ready = [false; PAGE];
        self.errors = [None; PAGE];
        for index in 0..PAGE {
            let Some(entry) = os::read_dir(self.path.as_str(), self.offset + index)? else {
                break;
            };
            self.entries[index] = entry;
            self.count += 1;
        }
        self.more = os::read_dir(self.path.as_str(), self.offset + PAGE)?.is_some();
        self.selected = self.selected.min(self.count.saturating_sub(1));
        if self.count == 0 {
            self.status
                .set(
                    "Empty library. Add PNG/JPEG/BMP files externally; Photos never writes images.",
                )
                .expect("bounded");
            return Ok(());
        }
        self.cache = Some(Memory::new(CACHE_PAGES, self.frame_limit)?);
        for index in 0..self.count {
            if self.entries[index].kind == 1 {
                continue;
            }
            let loaded = os::name(&self.entries[index].name)
                .map_err(Failure::from)
                .and_then(|name| {
                    child_path(self.path.as_str(), name).map_err(|_| Failure::System(os::TOO_LARGE))
                })
                .and_then(|path| Image::load(path.as_str(), self.frame_limit));
            match loaded {
                Ok(image) => {
                    let pixels = &mut self.cache.as_mut().expect("cache").pixels_mut()
                        [index * TW * TH..(index + 1) * TW * TH];
                    pixels.fill(0x15191f);
                    let (bw, bh) = (image.width, image.height);
                    let (w, h) = fit(
                        image.natural.width as i32,
                        image.natural.height as i32,
                        TW as i32,
                        TH as i32,
                    );
                    let ox = (TW - w as usize) / 2;
                    let oy = (TH - h as usize) / 2;
                    for y in 0..h as usize {
                        for x in 0..w as usize {
                            pixels[(y + oy) * TW + ox + x] =
                                image.pixel(x * bw / w as usize, y * bh / h as usize);
                        }
                    }
                    self.ready[index] = true;
                }
                Err(error) => {
                    self.errors[index] = Some(error);
                    os::eprintln!(
                        "photos: thumbnail {}: {}",
                        os::name(&self.entries[index].name).unwrap_or("?"),
                        error.label()
                    );
                }
            }
        }
        self.status
            .set("Read-only | Enter opens | arrows select | N/P page | U parent | R refresh")
            .expect("bounded");
        Ok(())
    }
    fn refresh(&mut self) {
        if let Err(error) = self.refresh_result() {
            self.fail(error);
        }
        self.trace();
    }
    fn navigate(&mut self, path: Text<127>) {
        self.path = path;
        self.offset = 0;
        self.selected = 0;
        self.refresh();
    }
    fn open_result(&mut self) -> Result<(), Failure> {
        if self.count == 0 {
            return Err(Failure::System(os::NOT_FOUND));
        }
        let name = os::name(&self.entries[self.selected].name)?;
        let path =
            child_path(self.path.as_str(), name).map_err(|_| Failure::System(os::TOO_LARGE))?;
        if self.entries[self.selected].kind == 1 {
            self.navigate(path);
            return Ok(());
        }
        self.image = None;
        self.image = Some(Image::load(path.as_str(), self.frame_limit)?);
        self.zoom = 1;
        self.status
            .set(
                "Read-only image | B library | +/- bounded zoom | F fit | left/right previous/next",
            )
            .expect("bounded");
        Ok(())
    }
    fn open(&mut self) {
        if let Err(error) = self.open_result() {
            self.fail(error);
        }
        self.trace();
    }
    pub fn trace(&self) {
        let (w, h) = self
            .image
            .as_ref()
            .map_or((0, 0), |image| (image.natural.width, image.natural.height));
        os::println!(
            "photos-ui: path={} offset={} count={} selected={} image={} width={} height={} zoom={}",
            self.path.as_str(),
            self.offset,
            self.count,
            self.selected,
            self.image.is_some(),
            w,
            h,
            self.zoom
        );
    }
    pub fn key(&mut self, key: u16, bytes: &[u8]) {
        if key & 128 != 0 && key < 256 {
            return;
        }
        match key {
            0x14b | 0x14d | 0x148 | 0x150 if self.count != 0 => {
                let viewing = self.image.is_some();
                let step = if matches!(key, 0x148 | 0x150) { 3 } else { 1 };
                self.selected = if matches!(key, 0x14b | 0x148) {
                    self.selected.saturating_sub(step)
                } else {
                    (self.selected + step).min(self.count - 1)
                };
                if viewing {
                    self.open();
                } else {
                    self.trace();
                }
            }
            _ => match bytes {
                b"\r" => self.open(),
                b"b" | b"B" => {
                    self.image = None;
                    self.zoom = 1;
                    self.status
                        .set("Library | Enter opens | N/P page | U parent | R refresh")
                        .expect("bounded");
                    self.trace();
                }
                b"f" | b"F" => {
                    self.zoom = 1;
                    self.trace();
                }
                b"+" | b"=" => {
                    self.zoom = (self.zoom + 1).min(3);
                    self.trace();
                }
                b"-" => {
                    self.zoom = (self.zoom - 1).max(1);
                    self.trace();
                }
                b"r" | b"R" => self.refresh(),
                b"n" | b"N" if self.more => {
                    self.offset += PAGE;
                    self.selected = 0;
                    self.refresh();
                }
                b"p" | b"P" => {
                    self.offset = self.offset.saturating_sub(PAGE);
                    self.selected = 0;
                    self.refresh();
                }
                b"u" | b"U" => {
                    let mut path = Text::default();
                    path.set(parent_path(self.path.as_str()))
                        .expect("shorter parent");
                    self.navigate(path);
                }
                _ => {}
            },
        }
    }
    fn tile(r: Rect, index: usize) -> Rect {
        let area = Self::area(r);
        let width = (area.w - 32) / 3;
        let height = ((area.h - 66) / 2).min(194);
        Rect {
            x: area.x + 8 + index as i32 % 3 * (width + 8),
            y: area.y + 50 + index as i32 / 3 * (height + 8),
            w: width,
            h: height,
        }
    }
    fn area(r: Rect) -> Rect {
        Rect {
            x: r.x + 150,
            y: r.y + 40,
            w: r.w - 151,
            h: r.h - 82,
        }
    }
    pub fn click(&mut self, x: i32, y: i32, r: Rect) {
        if x < r.x + 150 {
            if (r.y + 92..r.y + 128).contains(&y) {
                let mut path = Text::default();
                path.set("/data/photos").expect("constant");
                self.navigate(path);
            } else if (r.y + 136..r.y + 172).contains(&y) {
                let mut path = Text::default();
                path.set("/data").expect("constant");
                self.navigate(path);
            }
            return;
        }
        if self.image.is_some() {
            if y < r.y + 84 {
                if x < r.x + 240 {
                    self.key(0, b"b");
                } else if x > r.x + r.w - 70 {
                    self.key(0, b"+");
                } else if x > r.x + r.w - 118 {
                    self.key(0, b"-");
                } else if x > r.x + r.w - 176 {
                    self.key(0, b"f");
                }
            }
        } else {
            for index in 0..self.count {
                if Self::tile(r, index).contains(x, y) {
                    self.selected = index;
                    self.open();
                    break;
                }
            }
        }
    }
    pub fn draw(&self, row: &mut Row<'_>, r: Rect, light: bool) {
        let (background, sidebar, text, muted) = if light {
            (0xf5f6f8, 0xe9edf2, 0x172536, 0x536277)
        } else {
            (0x171b22, 0x20252d, 0xf1f4fa, 0x9ba7b8)
        };
        row.rect(
            Rect {
                y: r.y + 40,
                h: r.h - 40,
                ..r
            },
            background,
        );
        row.rect(
            Rect {
                x: r.x + 1,
                y: r.y + 40,
                w: 149,
                h: r.h - 41,
            },
            sidebar,
        );
        row.text(r.x + 18, r.y + 57, "Photos", text);
        row.rounded(
            Rect {
                x: r.x + 10,
                y: r.y + 92,
                w: 130,
                h: 36,
            },
            7,
            0x277abd,
            100,
        );
        row.text(r.x + 23, r.y + 101, "Library", text);
        row.text(r.x + 23, r.y + 145, "Local files", text);
        row.sized_text(r.x + 18, r.y + 202, "ON THIS DEVICE", muted, 10);
        row.sized_text(r.x + 18, r.y + 225, "PNG / JPEG / BMP", muted, 11);
        row.sized_text(r.x + 18, r.y + 245, "No uploads", muted, 10);
        row.sized_text(r.x + 18, r.y + 265, "Files unchanged", muted, 10);
        let area = Self::area(r);
        if let Some(image) = &self.image {
            row.text(area.x + 12, area.y + 12, "< Library", text);
            if let Ok(name) = os::name(&self.entries[self.selected].name) {
                let mut label = Text::<127>::default();
                for byte in name.bytes().take(((area.w - 306) / 7).max(0) as usize) {
                    label.push(if byte.is_ascii() { byte } else { b'?' });
                }
                row.sized_text(area.x + 120, area.y + 14, label.as_str(), text, 12);
            }
            row.sized_text(r.x + r.w - 166, area.y + 12, "Fit     -     +", text, 14);
            let viewport = Rect {
                x: area.x + 12,
                y: area.y + 52,
                w: area.w - 24,
                h: area.h - 64,
            };
            row.rect(viewport, 0x0b0f14);
            let (w, h) = fit(
                image.natural.width as i32,
                image.natural.height as i32,
                viewport.w,
                viewport.h,
            );
            let target = Rect {
                x: viewport.x + (viewport.w - w * self.zoom) / 2,
                y: viewport.y + (viewport.h - h * self.zoom) / 2,
                w: w * self.zoom,
                h: h * self.zoom,
            };
            raster(row, target, viewport, |x, y, w, h| {
                image.pixel(x * image.width / w, y * image.height / h)
            });
        } else {
            row.text(area.x + 12, area.y + 12, self.path.as_str(), text);
            if self.count == 0 {
                row.sized_text(
                    area.x + 22,
                    area.y + 112,
                    "No local photos to display",
                    text,
                    20,
                );
                row.sized_text(
                    area.x + 22,
                    area.y + 150,
                    "Open Local files or add images to /data/photos.",
                    muted,
                    12,
                );
            }
            for index in 0..self.count {
                let tile = Self::tile(r, index);
                row.rounded(
                    tile,
                    8,
                    if index == self.selected {
                        0x4187c4
                    } else {
                        sidebar
                    },
                    255,
                );
                let thumb = Rect {
                    x: tile.x + 3,
                    y: tile.y + 3,
                    w: tile.w - 6,
                    h: tile.h - 37,
                };
                if self.ready[index] {
                    if let Some(cache) = &self.cache {
                        let pixels = &cache.pixels()[index * TW * TH..(index + 1) * TW * TH];
                        raster(row, thumb, thumb, |x, y, w, h| {
                            pixels[y * TH / h * TW + x * TW / w]
                        });
                    }
                } else {
                    row.rect(thumb, 0x15191f);
                    row.sized_text(
                        thumb.x + 8,
                        thumb.y + 16,
                        if self.entries[index].kind == 1 {
                            "Folder"
                        } else {
                            "Cannot preview"
                        },
                        0xd1d9e5,
                        12,
                    );
                    if let Some(error) = self.errors[index] {
                        let label = match error {
                            Failure::Image(Error::Unsupported) => "Unsupported format",
                            Failure::Image(Error::Oversize) => "Image too large",
                            Failure::Image(Error::Corrupt) => "Corrupt image",
                            Failure::System(_) => "Read / memory error",
                            Failure::Codec(image::Error::Capacity) => "Decoder memory limit",
                            Failure::Codec(_) => "Corrupt JPEG / PNG",
                        };
                        row.sized_text(thumb.x + 8, thumb.y + 40, label, 0xaeb9cb, 10);
                    }
                }
                let name = os::name(&self.entries[index].name).unwrap_or("Invalid filename");
                let mut label = Text::<127>::default();
                for byte in name.bytes().take(((tile.w - 14) / 7).max(0) as usize) {
                    label.push(if byte.is_ascii() { byte } else { b'?' });
                }
                row.sized_text(tile.x + 7, tile.y + tile.h - 26, label.as_str(), text, 12);
            }
        }
        for (line, chunk) in self
            .status
            .as_str()
            .as_bytes()
            .chunks(((r.w - 170) / 6).max(1) as usize)
            .take(2)
            .enumerate()
        {
            row.sized_text(
                area.x + 10,
                r.y + r.h - 37 + line as i32 * 14,
                core::str::from_utf8(chunk).expect("ASCII status"),
                muted,
                10,
            );
        }
    }
}
fn fit(w: i32, h: i32, max_w: i32, max_h: i32) -> (i32, i32) {
    if w * max_h > h * max_w {
        (max_w, (h * max_w / w).max(1))
    } else {
        ((w * max_h / h).max(1), max_h)
    }
}
fn raster(
    row: &mut Row<'_>,
    target: Rect,
    clip: Rect,
    mut pixel: impl FnMut(usize, usize, usize, usize) -> u32,
) {
    let s = row.scale;
    if row.physical_y < target.y * s
        || row.physical_y >= (target.y + target.h) * s
        || row.physical_y < clip.y * s
        || row.physical_y >= (clip.y + clip.h) * s
    {
        return;
    }
    let left = (target.x * s).max(clip.x * s).max(row.x);
    let right = ((target.x + target.w) * s)
        .min((clip.x + clip.w) * s)
        .min(row.x + row.pixels.len() as i32);
    for x in left..right {
        row.pixels[(x - row.x) as usize] = pixel(
            (x - target.x * s) as usize,
            (row.physical_y - target.y * s) as usize,
            (target.w * s) as usize,
            (target.h * s) as usize,
        ) | 0xff000000;
    }
}
