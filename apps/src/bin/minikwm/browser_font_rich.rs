use super::{engine, os, ui, Buffer, Rect, Row, URL};
use core::{cell::Cell, fmt::Write};
use minik_apps::font::{self, container, web, Edge, Font, GlyphMetrics};

#[derive(Clone, Copy)]
pub enum Error {
    Http(os::http::Error),
    Font(font::Error),
    Mime,
    Budget,
    Resource(i64),
}
impl From<os::http::Error> for Error {
    fn from(value: os::http::Error) -> Self {
        Self::Http(value)
    }
}
impl From<i64> for Error {
    fn from(value: i64) -> Self {
        Self::Http(os::http::Error::System(value))
    }
}
impl From<core::fmt::Error> for Error {
    fn from(value: core::fmt::Error) -> Self {
        Self::Http(value.into())
    }
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Http(e) => write!(f, "font transport: {}", e),
            Self::Font(e) => write!(f, "{}", e),
            Self::Mime => f.write_str("font MIME does not match a supported font container"),
            Self::Budget => f.write_str("font mapping/work budget exceeded"),
            Self::Resource(e) => write!(
                f,
                "Brotli decoder resource: {} ({})",
                os::error_message(*e),
                e
            ),
        }
    }
}
struct Mapping {
    address: u64,
    pages: usize,
    length: usize,
}
impl Mapping {
    fn resource(path: &str, expected: usize, span: usize) -> Result<Self, Error> {
        let mut mapping = Self::new(span.max(expected + 1))?;
        let file =
            minik_apps::runtime::File(os::open(path, os::OPEN_READ).map_err(Error::Resource)?);
        let mut length = 0;
        while length < expected + 1 {
            let end = (length + os::PAGE_SIZE).min(expected + 1);
            let count =
                os::read(file.0, &mut mapping.bytes_mut()[length..end]).map_err(Error::Resource)?;
            if count == 0 {
                break;
            }
            length += count;
        }
        let closed = os::close(file.0);
        core::mem::forget(file);
        closed.map_err(Error::Resource)?;
        if length != expected {
            os::eprintln!(
                "browser: codec resource={} length={} expected={}",
                path,
                length,
                expected
            );
            return Err(Error::Resource(os::INVALID));
        }
        Ok(mapping)
    }
    fn dictionary() -> Result<Self, Error> {
        let mapping = Self::resource(
            "/data/brotli-dictionary.bin",
            container::DICTIONARY_BYTES,
            container::DICTIONARY_BYTES + 1,
        )?;
        let length = container::DICTIONARY_BYTES;
        let digest =
            os::crypto::sha256(&mapping.bytes()[..length]).map_err(|e| Error::Http(e.into()))?;
        if digest
            != [
                0x20, 0xe4, 0x2e, 0xb1, 0xb5, 0x11, 0xc2, 0x18, 0x06, 0xd4, 0xd2, 0x27, 0xd0, 0x7e,
                0x5d, 0xd0, 0x68, 0x77, 0xd8, 0xce, 0x7b, 0x3a, 0x81, 0x7f, 0x37, 0x8f, 0x31, 0x36,
                0x53, 0xf3, 0x5c, 0x70,
            ]
        {
            os::eprintln!("browser: Brotli decoder resource SHA256={:02x?}", digest);
            return Err(Error::Font(font::Error::Dictionary));
        }
        Ok(mapping)
    }
    fn new(length: usize) -> Result<Self, Error> {
        Ok(Self {
            address: os::memory::reserve(
                length.div_ceil(os::PAGE_SIZE),
                os::VM_READ | os::VM_WRITE,
            )?,
            pages: length.div_ceil(os::PAGE_SIZE),
            length,
        })
    }
    fn bytes(&self) -> &[u8] {
        unsafe { core::slice::from_raw_parts(self.address as *const u8, self.length) }
    }
    fn bytes_mut(&mut self) -> &mut [u8] {
        unsafe { core::slice::from_raw_parts_mut(self.address as *mut u8, self.length) }
    }
}
impl Drop for Mapping {
    fn drop(&mut self) {
        if let Err(error) = os::memory::unmap(self.address, self.pages) {
            os::eprintln!(
                "browser: font unmap: {} ({})",
                os::error_message(error),
                error
            );
        }
    }
}
struct Entry {
    font: Font<'static>, // Never exported; discarded before its exclusive mapping.
    _bytes: Mapping,
    family: Buffer<128>,
    ranges: Buffer<256>,
    weight: u16,
    weight_end: u16,
    descriptor: usize,
    active: bool,
}
struct Slot(Mapping);
impl Slot {
    fn new(entry: Entry) -> Result<Self, Error> {
        let mapping = Mapping::new(core::mem::size_of::<Entry>())?;
        unsafe {
            (mapping.address as *mut Entry).write(entry);
        }
        Ok(Self(mapping))
    }
    fn entry(&self) -> &Entry {
        unsafe { &*(self.0.address as *const Entry) }
    }
    fn entry_mut(&mut self) -> &mut Entry {
        unsafe { &mut *(self.0.address as *mut Entry) }
    }
}
impl Drop for Slot {
    fn drop(&mut self) {
        unsafe {
            core::ptr::drop_in_place(self.0.address as *mut Entry);
        }
    }
}
#[derive(Clone, Copy)]
struct Glyph {
    face: usize,
    character: char,
    weight: u16,
    size: u16,
    scale: u16,
    start: usize,
    length: usize,
    metrics: GlyphMetrics,
    valid: bool,
}
impl Glyph {
    const EMPTY: Self = Self {
        face: 0,
        character: '\0',
        weight: 0,
        size: 0,
        scale: 0,
        start: 0,
        length: 0,
        metrics: GlyphMetrics {
            advance: 0.,
            left: 0,
            top: 0,
            width: 0,
            height: 0,
        },
        valid: false,
    };
}
struct Records(Mapping);
impl Records {
    fn new() -> Result<Self, Error> {
        let mapping = Mapping::new(128 * core::mem::size_of::<Glyph>())?;
        unsafe {
            for index in 0..128 {
                (mapping.address as *mut Glyph)
                    .add(index)
                    .write(Glyph::EMPTY);
            }
        }
        Ok(Self(mapping))
    }
    fn items(&self) -> &[Glyph] {
        unsafe { core::slice::from_raw_parts(self.0.address as *const Glyph, 128) }
    }
    fn items_mut(&mut self) -> &mut [Glyph] {
        unsafe { core::slice::from_raw_parts_mut(self.0.address as *mut Glyph, 128) }
    }
}
pub struct Cache {
    entries: [Option<Slot>; web::FACES],
    attempted: [bool; web::DESCRIPTORS],
    glyphs: Option<Records>,
    pixels: Option<Mapping>,
    edges: Option<Mapping>,
    used: usize,
    profile: bool,
    scale: u16,
    generation: u64,
    pub loaded: usize,
    pub failed: usize,
    pub error: Option<Error>,
    pub peak_scratch: usize,
    pub fallback: Cell<usize>,
    raster_error: Cell<Option<font::Error>>,
    generic_notice: Cell<bool>,
}
impl Cache {
    pub fn new(profile: bool, scale: i32) -> Result<&'static mut Self, os::http::Error> {
        let bytes = core::mem::size_of::<Self>();
        let address =
            os::memory::reserve(bytes.div_ceil(os::PAGE_SIZE), os::VM_READ | os::VM_WRITE)?;
        let pointer = address as *mut Self;
        unsafe {
            for index in 0..web::FACES {
                core::ptr::addr_of_mut!((*pointer).entries)
                    .cast::<Option<Slot>>()
                    .add(index)
                    .write(None);
            }
            core::ptr::addr_of_mut!((*pointer).attempted).write([false; web::DESCRIPTORS]);
            core::ptr::addr_of_mut!((*pointer).glyphs).write(None);
            core::ptr::addr_of_mut!((*pointer).pixels).write(None);
            core::ptr::addr_of_mut!((*pointer).edges).write(None);
            core::ptr::addr_of_mut!((*pointer).used).write(0);
            core::ptr::addr_of_mut!((*pointer).profile).write(profile);
            core::ptr::addr_of_mut!((*pointer).scale).write(scale.clamp(1, 4) as u16);
            core::ptr::addr_of_mut!((*pointer).generation).write(0);
            core::ptr::addr_of_mut!((*pointer).loaded).write(0);
            core::ptr::addr_of_mut!((*pointer).failed).write(0);
            core::ptr::addr_of_mut!((*pointer).error).write(None);
            core::ptr::addr_of_mut!((*pointer).peak_scratch).write(0);
            core::ptr::addr_of_mut!((*pointer).fallback).write(Cell::new(0));
            core::ptr::addr_of_mut!((*pointer).raster_error).write(Cell::new(None));
            core::ptr::addr_of_mut!((*pointer).generic_notice).write(Cell::new(false));
            Ok(&mut *pointer)
        }
    }
    pub fn reset(&mut self) {
        self.glyphs = None;
        self.used = 0;
        self.pixels = None;
        self.edges = None;
        for entry in &mut self.entries {
            *entry = None;
        }
        self.attempted.fill(false);
        self.loaded = 0;
        self.failed = 0;
        self.error = None;
        self.fallback.set(0);
        self.raster_error.set(None);
        self.generic_notice.set(false);
        self.generation = self.generation.wrapping_add(1);
    }
    pub fn scale(&mut self, scale: i32) {
        self.scale = scale.clamp(1, 4) as u16;
    }
    fn available(&self) -> Result<usize, Error> {
        let pid = unsafe { os::raw_syscall(os::SELF_PID, 0, 0, 0, 0) };
        if pid <= 0 {
            return Err(os::http::Error::System(pid).into());
        }
        for index in 0..16 {
            if let Some(info) = os::runtime::process_info(index)? {
                if info.pid == pid as u64 {
                    return Ok((if self.profile { 2048u64 } else { 512u64 })
                        .saturating_sub(info.owned_frames)
                        .saturating_sub(if self.profile { 208 } else { 168 })
                        as usize
                        * os::PAGE_SIZE);
                }
            }
        }
        Err(os::http::Error::System(os::UNAVAILABLE).into())
    }
    #[inline(never)]
    pub fn load(
        &mut self,
        engine: &engine::Engine<'_>,
        client: &mut os::http::Client,
        current: &str,
        width: i32,
        height: i32,
        referrer: Option<&str>,
    ) {
        for entry in self.entries.iter_mut().flatten() {
            let entry = entry.entry_mut();
            entry.active = engine.font_faces.get(entry.descriptor).is_some_and(|face| {
                entry.descriptor < engine.font_face_count && face.active(width, height)
            });
        }
        for _ in 0..web::DESCRIPTORS {
            let before = self.attempted;
            for (index, descriptor) in engine.font_faces[..engine.font_face_count]
                .iter()
                .enumerate()
            {
                if self.attempted[index] {
                    continue;
                }
                if !descriptor.active(width, height) {
                    continue;
                }
                let family = engine.text(descriptor.family);
                if !engine.nodes[..engine.count].iter().any(|node| {
                    node.style.display != 0
                        && node.text.len != 0
                        && web::family_matches(engine.text(node.style.font_family), family)
                        && engine.text(node.text).chars().any(|character| {
                            if !web::in_ranges(engine.text(descriptor.ranges), character) {
                                return false;
                            }
                            let weight = node.style.font_weight;
                            let rank = web::weight_rank(
                                weight,
                                weight.clamp(descriptor.weight, descriptor.weight_end),
                            );
                            !engine.font_faces[..engine.font_face_count]
                                .iter()
                                .enumerate()
                                .any(|(other, candidate)| {
                                    if other == index
                                        || self.attempted[other]
                                            && !self.entries.iter().flatten().any(|slot| {
                                                let entry = slot.entry();
                                                entry.descriptor == other
                                                    && entry.font.has_glyph(character)
                                            })
                                        || !candidate.active(width, height)
                                        || !engine
                                            .text(candidate.family)
                                            .eq_ignore_ascii_case(family)
                                        || !web::in_ranges(engine.text(candidate.ranges), character)
                                    {
                                        return false;
                                    }
                                    let other_rank = web::weight_rank(
                                        weight,
                                        weight.clamp(candidate.weight, candidate.weight_end),
                                    );
                                    other_rank < rank || other_rank == rank && other > index
                                })
                        })
                }) {
                    continue;
                }
                self.attempted[index] = true;
                let mut failure = Error::Font(font::Error::Features);
                let mut loaded = false;
                let sources = engine.text(descriptor.sources);
                for (attempt, value) in web::List::new(sources).enumerate() {
                    if attempt == 8 {
                        failure = Error::Budget;
                        break;
                    }
                    let result = (|| -> Result<Entry, Error> {
                        let source = web::source(value).map_err(Error::Font)?;
                        let base = if descriptor.base.len == 0 {
                            current
                        } else {
                            engine.text(descriptor.base)
                        };
                        let target = os::http::Url::parse(base)?.resolve(source.url)?;
                        let mut address = Buffer::<URL>::default();
                        write!(address, "{}", target)?;
                        if current.starts_with("https:") && !address.text().starts_with("https:") {
                            return Err(os::http::Error::Downgrade.into());
                        }
                        let response =
                            client.get_resource(address.text(), referrer.map(|_| base))?;
                        if !(200..300).contains(&response.status) {
                            return Err(os::http::Error::Status(response.status).into());
                        }
                        let mime = response.headers().split(|b| *b == b'\n').any(|h| {
                            h.iter()
                                .position(|b| *b == b':')
                                .map(|at| (&h[..at], &h[at + 1..]))
                                .is_some_and(|(key, value)| {
                                    key.eq_ignore_ascii_case(b"content-type")
                                        && value.split(|b| *b == b';').next().is_some_and(|mime| {
                                            [
                                                b"font/ttf".as_slice(),
                                                b"font/woff",
                                                b"font/woff2",
                                                b"application/font-woff",
                                                b"application/x-font-ttf",
                                                b"application/octet-stream",
                                            ]
                                            .iter()
                                            .any(
                                                |accepted| {
                                                    mime.trim_ascii().eq_ignore_ascii_case(accepted)
                                                },
                                            )
                                        })
                                })
                        });
                        if !mime {
                            return Err(Error::Mime);
                        }
                        let bytes = response.body();
                        let format = match source.format {
                            web::Format::Unspecified => true,
                            web::Format::TrueType => {
                                bytes.starts_with(b"\0\x01\0\0") || bytes.starts_with(b"true")
                            }
                            web::Format::Woff => bytes.starts_with(b"wOFF"),
                            web::Format::Woff2 => bytes.starts_with(b"wOF2"),
                        };
                        if !format {
                            return Err(Error::Font(font::Error::Format));
                        }
                        let size = container::decoded_size(bytes).map_err(Error::Font)?;
                        let pixel_size = if self.profile { 256 * 1024 } else { 64 * 1024 };
                        let auxiliary = if self.pixels.is_none() {
                            pixel_size
                                + font::EDGES * core::mem::size_of::<Edge>()
                                + 128 * core::mem::size_of::<Glyph>()
                                + core::mem::size_of::<Entry>()
                        } else {
                            0
                        };
                        let available = self.available()?;
                        let decoder_data = if bytes.starts_with(b"wOF2") {
                            (container::DICTIONARY_BYTES + 1).div_ceil(os::PAGE_SIZE)
                                * os::PAGE_SIZE
                        } else {
                            0
                        };
                        if size + auxiliary + decoder_data > available {
                            return Err(Error::Budget);
                        }
                        let mut mapping = Mapping::new(size)?;
                        let (length, peak) = if bytes.starts_with(b"wOF2") {
                            let maximum = (available - size - auxiliary - decoder_data)
                                .min(container::WOFF2_SCRATCH)
                                / os::PAGE_SIZE
                                * os::PAGE_SIZE;
                            if maximum < 256 * 1024 {
                                return Err(Error::Budget);
                            }
                            let dictionary = Mapping::dictionary()?;
                            let mut capacity = maximum.min(512 * 1024);
                            loop {
                                let mut scratch = Mapping::new(capacity)?;
                                let result = container::decode_with_dictionary(
                                    bytes,
                                    mapping.bytes_mut(),
                                    scratch.bytes_mut(),
                                    &dictionary.bytes()[..container::DICTIONARY_BYTES],
                                );
                                drop(scratch);
                                match result {
                                    Ok(value) => break value,
                                    Err(font::Error::Storage) if capacity < maximum => {
                                        capacity = (capacity + capacity / 2).min(maximum)
                                            / os::PAGE_SIZE
                                            * os::PAGE_SIZE;
                                    }
                                    Err(error) => return Err(Error::Font(error)),
                                }
                            }
                        } else {
                            (
                                container::decode(bytes, mapping.bytes_mut())
                                    .map_err(Error::Font)?,
                                0,
                            )
                        };
                        self.peak_scratch = self.peak_scratch.max(peak);
                        // The parser reference never escapes the catalog. reset() retires
                        // all parser handles before dropping their backing mappings.
                        let data = unsafe {
                            core::slice::from_raw_parts(mapping.address as *const u8, length)
                        };
                        let font = Font::parse_web(data).map_err(Error::Font)?;
                        let mut name = Buffer::<128>::default();
                        name.write_str(family)?;
                        let mut ranges = Buffer::<256>::default();
                        ranges.write_str(engine.text(descriptor.ranges))?;
                        if self.pixels.is_none() {
                            let pixels = Mapping::new(pixel_size)?;
                            let edges = Mapping::new(font::EDGES * core::mem::size_of::<Edge>())?;
                            let records = Records::new()?;
                            self.pixels = Some(pixels);
                            self.edges = Some(edges);
                            self.glyphs = Some(records);
                        }
                        os::println!("browser: font loaded family={} weight={}-{} bytes={} decoded={} arena_peak={}",
                        family,descriptor.weight,descriptor.weight_end,bytes.len(),length,peak);
                        Ok(Entry {
                            font,
                            _bytes: mapping,
                            family: name,
                            ranges,
                            weight: descriptor.weight,
                            weight_end: descriptor.weight_end,
                            descriptor: index,
                            active: true,
                        })
                    })();
                    match result {
                        Ok(entry) => {
                            if let Some(slot) = self.entries.iter_mut().find(|e| e.is_none()) {
                                match Slot::new(entry) {
                                    Ok(entry) => *slot = Some(entry),
                                    Err(error) => {
                                        failure = error;
                                        break;
                                    }
                                }
                                self.loaded += 1;
                                loaded = true;
                                break;
                            }
                            failure = Error::Budget;
                            break;
                        }
                        Err(error) => {
                            failure = error;
                            os::eprintln!("browser: font source family={}: {}", family, error);
                        }
                    }
                }
                if !loaded {
                    self.failed += 1;
                    self.error.get_or_insert(failure);
                }
            }
            if self.attempted == before {
                break;
            }
        }
    }
    fn select(
        &self,
        family: &str,
        weight: u16,
        character: Option<char>,
    ) -> Option<(usize, &Entry, u16)> {
        for raw in web::List::new(family) {
            let Some(name) = web::families(raw).next() else {
                continue;
            };
            let mut best = None;
            let mut rank = u32::MAX;
            for (index, entry) in self.entries.iter().enumerate() {
                let Some(entry) = entry else {
                    continue;
                };
                let entry = entry.entry();
                if !entry.active
                    || !entry.family.text().eq_ignore_ascii_case(name)
                    || character.is_some_and(|c| !web::in_ranges(entry.ranges.text(), c))
                {
                    continue;
                }
                let matched = weight.clamp(entry.weight, entry.weight_end);
                let candidate = web::weight_rank(weight, matched);
                if candidate <= rank && character.is_none_or(|c| entry.font.has_glyph(c)) {
                    rank = candidate;
                    best = Some((index, entry, matched));
                }
            }
            if best.is_some() {
                return best;
            }
            if web::generic_fallback(raw).is_some() {
                return None;
            }
        }
        None
    }
    fn note(&self, error: font::Error) {
        if self.raster_error.replace(Some(error)) != Some(error) {
            os::eprintln!("browser: font glyph fallback: {}", error);
        }
    }
    fn generic_advance(&self, family: &str, size: u16, character: char) -> Option<i32> {
        super::generic_advance(&self.generic_notice, family, size, character)
    }
    pub fn has_text_metrics(&self) -> bool {
        self.loaded != 0 || self.generic_notice.get()
    }
    #[inline(never)]
    pub fn draw(
        &mut self,
        row: &mut Row<'_>,
        rect: Rect,
        text: &str,
        style: engine::Style,
        family: &str,
        color: u32,
    ) {
        let mut x = 0i64;
        for character in text.chars() {
            let css_x = rect.x + ((x + 32) / 64) as i32;
            let selected = self
                .select(family, style.font_weight, Some(character))
                .map(|(index, _, weight)| (index, weight));
            let mut advance = ui::web_text_advance(style.font as u16) * 64;
            let result = (|| -> Result<bool, font::Error> {
                let Some((index, weight)) = selected else {
                    return Ok(false);
                };
                let entry = self.entries[index]
                    .as_ref()
                    .ok_or(font::Error::MissingGlyph)?
                    .entry();
                let logical_size = f32::from(style.font_size_fixed()) / 64.;
                let font = entry.font.design_at(weight, logical_size)?;
                advance = (font.advance_at(character, logical_size)? * 64.0 + 0.5) as i32;
                let (asc, desc, gap) = font.line_metrics_at(logical_size)?;
                let normal = asc - desc + gap;
                let baseline =
                    (rect.y as f32 + (rect.h as f32 - normal) * 0.5 + asc) * f32::from(self.scale);
                let size = logical_size * f32::from(self.scale);
                let key = (
                    index,
                    character,
                    weight,
                    style.font_size_fixed(),
                    self.scale,
                );
                let records = self.glyphs.as_mut().ok_or(font::Error::Storage)?;
                let mut cached = records
                    .items()
                    .iter()
                    .find(|g| g.valid && (g.face, g.character, g.weight, g.size, g.scale) == key)
                    .copied();
                if cached.is_none() {
                    let metrics = font.metrics_at(character, size)?;
                    let top = (baseline + 0.5) as i32 + i32::from(metrics.top);
                    if row.physical_y < top || row.physical_y >= top + i32::from(metrics.height) {
                        return Ok(true);
                    }
                    let length = usize::from(metrics.width) * usize::from(metrics.height);
                    let pixels = self.pixels.as_mut().ok_or(font::Error::Storage)?;
                    if length > pixels.length {
                        return Err(font::Error::Storage);
                    }
                    if self.used + length > pixels.length || records.items().iter().all(|g| g.valid)
                    {
                        records.items_mut().fill(Glyph::EMPTY);
                        self.used = 0;
                    }
                    let edges = self.edges.as_mut().ok_or(font::Error::Storage)?;
                    let edge_slice = unsafe {
                        core::slice::from_raw_parts_mut(edges.address as *mut Edge, font::EDGES)
                    };
                    let metrics = font.rasterize_at(
                        character,
                        size,
                        &mut pixels.bytes_mut()[self.used..],
                        edge_slice,
                    )?;
                    let glyph = Glyph {
                        face: index,
                        character,
                        weight,
                        size: style.font_size_fixed(),
                        scale: self.scale,
                        start: self.used,
                        length,
                        metrics,
                        valid: true,
                    };
                    self.used += length;
                    *records
                        .items_mut()
                        .iter_mut()
                        .find(|g| !g.valid)
                        .ok_or(font::Error::Storage)? = glyph;
                    cached = Some(glyph);
                }
                let glyph = cached.ok_or(font::Error::Storage)?;
                let y = row.physical_y - (baseline + 0.5) as i32 - i32::from(glyph.metrics.top);
                if y >= 0 && y < i32::from(glyph.metrics.height) {
                    let pixels = self
                        .pixels
                        .as_ref()
                        .ok_or(font::Error::Storage)?
                        .bytes()
                        .get(glyph.start..glyph.start + glyph.length)
                        .ok_or(font::Error::Storage)?;
                    let left = rect.x * row.scale
                        + ((x * i64::from(row.scale) + 32) / 64) as i32
                        + i32::from(glyph.metrics.left);
                    for column in 0..usize::from(glyph.metrics.width) {
                        row.physical_alpha(
                            left + column as i32,
                            color,
                            pixels[y as usize * usize::from(glyph.metrics.width) + column],
                        );
                    }
                }
                Ok(true)
            })();
            if !matches!(result, Ok(true)) {
                if let Err(error) = result {
                    self.note(error);
                }
                self.fallback.set(self.fallback.get().saturating_add(1));
                if let Some(generic) =
                    self.generic_advance(family, style.font_size_fixed(), character)
                {
                    if selected.is_none() {
                        advance = generic;
                    }
                    super::draw_generic(row, rect, character, style.font_size_fixed(), x, color);
                    x += i64::from(
                        (advance + style.letter_spacing.fixed_size(style.font_size_fixed())).max(0),
                    );
                    continue;
                }
                let mut encoded = [0; 4];
                let text = character.encode_utf8(&mut encoded);
                row.web_text(
                    css_x,
                    rect.y + (rect.h - ui::web_text_height(style.font as u16)) / 2,
                    text,
                    color,
                    style.font as u16,
                );
            }
            x += i64::from(
                (advance + style.letter_spacing.fixed_size(style.font_size_fixed())).max(0),
            );
        }
    }
}
impl engine::TextMetrics for Cache {
    fn advance(
        &self,
        family: &str,
        weight: u16,
        size: u16,
        character: char,
    ) -> Result<Option<i32>, font::Error> {
        self.advance_fixed(family, weight, size * 64, character)
    }
    fn advance_fixed(
        &self,
        family: &str,
        weight: u16,
        size: u16,
        character: char,
    ) -> Result<Option<i32>, font::Error> {
        let Some((_, entry, matched)) = self.select(family, weight, Some(character)) else {
            self.fallback.set(self.fallback.get().saturating_add(1));
            return Ok(self.generic_advance(family, size, character));
        };
        let size = f32::from(size) / 64.;
        Ok(Some(
            (entry
                .font
                .design_at(matched, size)?
                .advance_at(character, size)?
                * 64.0
                + 0.5) as i32,
        ))
    }
    fn height(&self, family: &str, weight: u16, size: u16) -> Result<Option<i32>, font::Error> {
        self.height_fixed(family, weight, size * 64)
    }
    fn height_fixed(
        &self,
        family: &str,
        weight: u16,
        size: u16,
    ) -> Result<Option<i32>, font::Error> {
        let Some((_, entry, matched)) = self.select(family, weight, None) else {
            return Ok(web::proportional_fallback(family).then(|| ui::proportional_height(size)));
        };
        let size = f32::from(size) / 64.;
        let (asc, desc, gap) = entry.font.design_at(matched, size)?.line_metrics_at(size)?;
        Ok(Some(libm::ceilf(asc - desc + gap) as i32))
    }
}
