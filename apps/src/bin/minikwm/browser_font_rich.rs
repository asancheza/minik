use super::{engine, os, ui, Buffer, Rect, Row, URL};
use core::{
    cell::{Cell, RefCell},
    fmt::Write,
};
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
    font: RefCell<Font<'static>>, // Never exported; discarded before its exclusive mapping.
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
    hits: u16,
    face: usize,
    character: char,
    weight: u16,
    size: u16,
    scale: u16,
    start: usize,
    length: usize,
    metrics: GlyphMetrics,
    valid: bool,
    error: Option<font::Error>,
}
impl Glyph {
    const EMPTY: Self = Self {
        hits: 0,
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
        error: None,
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
#[derive(Clone, Copy)]
struct Band {
    top: i32,
    bottom: i32,
}
impl Band {
    const EMPTY: Self = Self { top: 1, bottom: 0 };
}
struct Bands(Mapping);
impl Bands {
    fn new() -> Result<Self, os::http::Error> {
        let length = engine::PAINTS * core::mem::size_of::<Band>();
        let pages = length.div_ceil(os::PAGE_SIZE);
        let address = os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?;
        let mut bands = Self(Mapping {
            address,
            pages,
            length,
        });
        bands.clear();
        Ok(bands)
    }
    fn items(&self) -> &[Band] {
        unsafe { core::slice::from_raw_parts(self.0.address as *const Band, engine::PAINTS) }
    }
    fn items_mut(&mut self) -> &mut [Band] {
        unsafe { core::slice::from_raw_parts_mut(self.0.address as *mut Band, engine::PAINTS) }
    }
    fn clear(&mut self) {
        self.items_mut().fill(Band::EMPTY);
    }
}
pub struct Cache {
    entries: [Option<Slot>; web::FACES],
    attempted: [bool; web::DESCRIPTORS],
    glyphs: Option<Records>,
    bands: Bands,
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
    builtin_attempted: [bool; 4],
    builtin_loaded: usize,
}
impl Cache {
    pub fn new(profile: bool, scale: i32) -> Result<&'static mut Self, os::http::Error> {
        let bands = Bands::new()?;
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
            core::ptr::addr_of_mut!((*pointer).bands).write(bands);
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
            core::ptr::addr_of_mut!((*pointer).builtin_attempted).write([false; 4]);
            core::ptr::addr_of_mut!((*pointer).builtin_loaded).write(0);
            Ok(&mut *pointer)
        }
    }
    pub fn reset(&mut self) {
        self.invalidate_paints();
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
        self.builtin_attempted.fill(false);
        self.builtin_loaded = 0;
        self.generation = self.generation.wrapping_add(1);
    }
    pub fn scale(&mut self, scale: i32) {
        self.scale = scale.clamp(1, 4) as u16;
        self.invalidate_paints();
    }
    pub fn invalidate_paints(&mut self) {
        self.bands.clear();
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
                        .min(
                            (if self.profile { 2048u64 } else { 512u64 })
                                .saturating_sub(os::memory::reserved_pages() as u64),
                        )
                        .saturating_sub(if self.profile { 208 } else { 168 })
                        as usize
                        * os::PAGE_SIZE);
                }
            }
        }
        Err(os::http::Error::System(os::UNAVAILABLE).into())
    }
    #[inline(never)]
    fn decode_source(
        &mut self,
        engine: &engine::Engine<'_>,
        index: usize,
        bytes: &[u8],
    ) -> Result<Slot, Error> {
        let descriptor = &engine.font_faces[index];
        let family = engine.text(descriptor.family);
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
            (container::DICTIONARY_BYTES + 1).div_ceil(os::PAGE_SIZE) * os::PAGE_SIZE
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
                        capacity =
                            (capacity + capacity / 2).min(maximum) / os::PAGE_SIZE * os::PAGE_SIZE;
                    }
                    Err(error) => return Err(Error::Font(error)),
                }
            }
        } else {
            (
                container::decode(bytes, mapping.bytes_mut()).map_err(Error::Font)?,
                0,
            )
        };
        self.peak_scratch = self.peak_scratch.max(peak);
        let slot = self.face_slot(
            mapping,
            length,
            family,
            engine.text(descriptor.ranges),
            [descriptor.weight, descriptor.weight_end],
            index,
        )?;
        os::println!(
            "browser: font loaded family={} weight={}-{} bytes={} decoded={} arena_peak={}",
            family,
            descriptor.weight,
            descriptor.weight_end,
            bytes.len(),
            length,
            peak
        );
        Ok(slot)
    }
    #[inline(never)]
    fn face_slot(
        &mut self,
        mapping: Mapping,
        length: usize,
        family: &str,
        unicode_ranges: &str,
        weights: [u16; 2],
        descriptor: usize,
    ) -> Result<Slot, Error> {
        // Parser handles remain private and are retired before their backing mappings.
        let data = unsafe { core::slice::from_raw_parts(mapping.address as *const u8, length) };
        let font = Font::parse_web(data).map_err(Error::Font)?;
        let mut name = Buffer::<128>::default();
        name.write_str(family)?;
        let mut ranges = Buffer::<256>::default();
        ranges.write_str(unicode_ranges)?;
        if self.pixels.is_none() {
            let pixels = Mapping::new(if self.profile { 256 * 1024 } else { 64 * 1024 })?;
            let edges = Mapping::new(font::EDGES * core::mem::size_of::<Edge>())?;
            let records = Records::new()?;
            self.pixels = Some(pixels);
            self.edges = Some(edges);
            self.glyphs = Some(records);
        }
        let slot = Slot::new(Entry {
            font: RefCell::new(font),
            _bytes: mapping,
            family: name,
            ranges,
            weight: weights[0],
            weight_end: weights[1],
            descriptor,
            active: true,
        })?;
        Ok(slot)
    }
    #[inline(never)]
    fn load_builtin(&mut self, index: usize) -> Result<Slot, Error> {
        let path = [
            "/data/browser-sans.ttf",
            "/data/browser-sans-bold.ttf",
            "/data/browser-serif.ttf",
            "/data/browser-serif-bold.ttf",
        ][index];
        let length = usize::try_from(os::control::stat(path).map_err(Error::Resource)?.size)
            .map_err(|_| Error::Budget)?;
        if length == 0 || length > font::FONT_BYTES || length > self.available()? {
            return Err(Error::Budget);
        }
        let mapping = Mapping::resource(path, length, length + 1)?;
        let weight = if index % 2 == 0 { 400 } else { 700 };
        let slot = self.face_slot(
            mapping,
            length,
            if index < 2 {
                "Minik Sans"
            } else {
                "Minik Serif"
            },
            "",
            [weight, weight],
            usize::MAX,
        )?;
        os::println!(
            "browser: licensed DejaVu fallback loaded={} bytes={}",
            path,
            length
        );
        Ok(slot)
    }
    pub fn revision(&self) -> usize {
        self.loaded + self.builtin_loaded
    }
    #[inline(never)]
    fn source_address(
        address: &mut Buffer<URL>,
        current: &str,
        base: &str,
        source: &str,
    ) -> Result<(), Error> {
        let target = os::http::Url::parse(base)?.resolve(source)?;
        write!(address, "{}", target)?;
        if current.starts_with("https:") && !address.text().starts_with("https:") {
            return Err(os::http::Error::Downgrade.into());
        }
        Ok(())
    }
    #[inline(never)]
    fn load_source(
        &mut self,
        engine: &engine::Engine<'_>,
        index: usize,
        client: &mut os::http::Client,
        current: &str,
        value: &str,
        referrer: Option<&str>,
    ) -> Result<Slot, Error> {
        let descriptor = &engine.font_faces[index];
        let source = web::source(value).map_err(Error::Font)?;
        let base = if descriptor.base.len == 0 {
            current
        } else {
            engine.text(descriptor.base)
        };
        let mut address = Buffer::<URL>::default();
        Self::source_address(&mut address, current, base, source.url)?;
        let response = client.get_resource(address.text(), referrer.map(|_| base))?;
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
                            .any(|accepted| mime.trim_ascii().eq_ignore_ascii_case(accepted))
                        })
                })
        });
        if !mime {
            return Err(Error::Mime);
        }
        let bytes = response.body();
        let format = match source.format {
            web::Format::Unspecified => true,
            web::Format::TrueType => bytes.starts_with(b"\0\x01\0\0") || bytes.starts_with(b"true"),
            web::Format::Woff => bytes.starts_with(b"wOFF"),
            web::Format::Woff2 => bytes.starts_with(b"wOF2"),
        };
        if !format {
            return Err(Error::Font(font::Error::Format));
        }
        // Large parser temporaries must not remain on the stack during DNS/TLS.
        self.decode_source(engine, index, bytes)
    }
    #[inline(never)]
    pub fn load(
        &mut self,
        engine: &engine::Engine<'_>,
        client: &mut os::http::Client,
        current: &str,
        width: i32,
        height: i32,
        scroll: i32,
        referrer: Option<&str>,
    ) {
        for entry in self.entries.iter_mut().flatten() {
            let entry = entry.entry_mut();
            entry.active = entry.descriptor == usize::MAX
                || engine.font_faces.get(entry.descriptor).is_some_and(|face| {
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
                let needed_text = |text_node: u16, text: engine::Span| {
                    let node = &engine.nodes[usize::from(text_node)];
                    let Some(preformatted) = super::font_text_mode(engine, node) else {
                        return false;
                    };
                    web::family_matches(engine.text(node.style.font_family), family)
                        && engine.text(text).chars().any(|character| {
                            if !preformatted && character.is_ascii_whitespace()
                                || !web::in_ranges(engine.text(descriptor.ranges), character)
                            {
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
                                                    && (character.is_whitespace()
                                                        || entry.font.borrow().has_glyph(character))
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
                };
                let needed = engine.paints[..engine.paint_count].iter().any(|paint| {
                    super::visible_font_paint(engine, paint, width, height, scroll)
                        && needed_text(paint.text_node, paint.text)
                }) || engine.nodes[..engine.count].iter().enumerate().any(
                    |(index, node)| {
                        super::visible_preformatted_space(
                            engine,
                            index as u16,
                            width,
                            height,
                            scroll,
                        ) && needed_text(index as u16, node.text)
                    },
                );
                if !needed {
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
                    let Some(slot_index) = self.entries.iter().position(Option::is_none) else {
                        failure = Error::Budget;
                        break;
                    };
                    let result = self.load_source(engine, index, client, current, value, referrer);
                    match result {
                        Ok(entry) => {
                            self.entries[slot_index] = Some(entry);
                            self.loaded += 1;
                            loaded = true;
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
        self.load_builtins(engine, width, height, scroll);
    }
    #[inline(never)]
    fn load_builtins(&mut self, engine: &engine::Engine<'_>, width: i32, height: i32, scroll: i32) {
        for (index, node) in engine.nodes[..engine.count].iter().enumerate() {
            let text_node = index as u16;
            let visible =
                super::visible_preformatted_space(engine, text_node, width, height, scroll)
                    || engine.paints[..engine.paint_count].iter().any(|paint| {
                        paint.text_node == text_node
                            && super::visible_font_paint(engine, paint, width, height, scroll)
                    });
            if !visible {
                continue;
            }
            let family = engine.text(node.style.font_family);
            let generic = web::List::new(family)
                .find_map(web::generic_family)
                .unwrap_or(web::GenericFamily::Serif);
            if generic == web::GenericFamily::Mono
                || !engine.text(node.text).chars().any(|character| {
                    self.select(family, node.style.font_weight, Some(character))
                        .is_none()
                })
            {
                continue;
            }
            let index = usize::from(generic == web::GenericFamily::Serif) * 2
                + usize::from(node.style.font_weight >= 600);
            if self.builtin_attempted[index] {
                continue;
            }
            self.builtin_attempted[index] = true;
            let result = self
                .entries
                .iter()
                .position(Option::is_none)
                .ok_or(Error::Budget)
                .and_then(|slot| self.load_builtin(index).map(|entry| (slot, entry)));
            match result {
                Ok((slot, entry)) => {
                    self.entries[slot] = Some(entry);
                    self.builtin_loaded += 1;
                }
                Err(error) => os::eprintln!(
                    "browser: bundled font unavailable; atlas fallback: {}",
                    error
                ),
            }
        }
    }
    fn select(
        &self,
        family: &str,
        weight: u16,
        character: Option<char>,
    ) -> Option<(usize, &Entry, u16)> {
        if self.loaded == 0 && self.builtin_loaded == 0 {
            return None;
        }
        for raw in web::List::new(family) {
            let Some(name) = web::families(raw).next() else {
                continue;
            };
            let best = self.select_named(name, weight, character);
            if best.is_some() {
                return best;
            }
            if let Some(generic) = web::generic_family(raw) {
                return self.select_named(
                    match generic {
                        web::GenericFamily::Sans => "Minik Sans",
                        web::GenericFamily::Serif => "Minik Serif",
                        web::GenericFamily::Mono => return None,
                    },
                    weight,
                    character,
                );
            }
        }
        self.select_named("Minik Serif", weight, character)
    }
    fn select_named(
        &self,
        name: &str,
        weight: u16,
        character: Option<char>,
    ) -> Option<(usize, &Entry, u16)> {
        let mut best = None;
        let mut rank = u32::MAX;
        for (index, entry) in self.entries.iter().enumerate() {
            let Some(entry) = entry else { continue };
            let entry = entry.entry();
            if !entry.active
                || !entry.family.text().eq_ignore_ascii_case(name)
                || character.is_some_and(|c| !web::in_ranges(entry.ranges.text(), c))
            {
                continue;
            }
            let matched = weight.clamp(entry.weight, entry.weight_end);
            let candidate = web::weight_rank(weight, matched);
            if candidate <= rank && character.is_none_or(|c| entry.font.borrow().has_glyph(c)) {
                rank = candidate;
                best = Some((index, entry, matched));
            }
        }
        best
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
        self.revision() != 0 || self.generic_notice.get()
    }
    #[inline(never)]
    fn ink_band(&self, text: &str, style: engine::Style, family: &str, height: i32) -> Band {
        let fallback_height = ui::web_text_height(style.font as u16)
            .max(ui::proportional_height(style.font_size_fixed()));
        let fallback_top = (height - fallback_height) / 2;
        let scale = i32::from(self.scale);
        let mut band = Band {
            top: fallback_top * scale - 2,
            bottom: (fallback_top + fallback_height) * scale + 2,
        };
        let logical_size = f32::from(style.font_size_fixed()) / 64.;
        for character in text.chars() {
            let Some((_, entry, weight)) = self.select(family, style.font_weight, Some(character))
            else {
                continue;
            };
            let mut font = entry.font.borrow_mut();
            let bounds = font.set_design_at(weight, logical_size).and_then(|()| {
                font.ink_bounds_at(
                    character,
                    logical_size * f32::from(self.scale),
                    height * scale,
                )
            });
            match bounds {
                Ok((top, bottom)) => {
                    band.top = band.top.min(top);
                    band.bottom = band.bottom.max(bottom);
                }
                Err(error) => self.note(error),
            }
        }
        band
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
        paint_index: usize,
    ) {
        let mut band = self.bands.items()[paint_index];
        if band.top > band.bottom {
            band = self.ink_band(text, style, family, rect.h);
            self.bands.items_mut()[paint_index] = band;
        }
        let origin = rect.y * row.scale;
        if row.physical_y < origin + band.top || row.physical_y >= origin + band.bottom {
            return;
        }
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
                let mut font = entry.font.borrow_mut();
                font.set_design_at(weight, logical_size)?;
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
                    .items_mut()
                    .iter_mut()
                    .find(|g| g.valid && (g.face, g.character, g.weight, g.size, g.scale) == key)
                    .map(|glyph| {
                        glyph.hits = glyph.hits.saturating_add(1);
                        *glyph
                    });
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
                    let mut slot = records
                        .items()
                        .iter()
                        .position(|g| !g.valid)
                        .unwrap_or_else(|| {
                            records
                                .items()
                                .iter()
                                .enumerate()
                                .min_by_key(|(_, glyph)| {
                                    (
                                        usize::from(glyph.hits)
                                            * (usize::from(glyph.metrics.width)
                                                * usize::from(glyph.metrics.height))
                                            .max(1),
                                        usize::from(glyph.length < length),
                                    )
                                })
                                .expect("nonempty bounded glyph cache")
                                .0
                        });
                    let previous = records.items()[slot];
                    let reuse = previous.valid && previous.length >= length;
                    if !reuse && self.used + length > pixels.length {
                        records.items_mut().fill(Glyph::EMPTY);
                        self.used = 0;
                        slot = 0;
                    }
                    let start = if reuse { previous.start } else { self.used };
                    let edges = self.edges.as_mut().ok_or(font::Error::Storage)?;
                    let edge_slice = unsafe {
                        core::slice::from_raw_parts_mut(edges.address as *mut Edge, font::EDGES)
                    };
                    let rendered = font.rasterize_at(
                        character,
                        size,
                        &mut pixels.bytes_mut()[start..start + length],
                        edge_slice,
                    );
                    let (metrics, error, length) = match rendered {
                        Ok(metrics) => (metrics, None, length),
                        Err(error) => (metrics, Some(error), 0),
                    };
                    let glyph = Glyph {
                        hits: 1,
                        face: index,
                        character,
                        weight,
                        size: style.font_size_fixed(),
                        scale: self.scale,
                        start,
                        length,
                        metrics,
                        valid: true,
                        error,
                    };
                    if !reuse {
                        self.used += length;
                    }
                    records.items_mut()[slot] = glyph;
                    cached = Some(glyph);
                }
                let glyph = cached.ok_or(font::Error::Storage)?;
                if let Some(error) = glyph.error {
                    return Err(error);
                }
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
        let mut font = entry.font.borrow_mut();
        font.set_design_at(matched, size)?;
        Ok(Some(
            (font.advance_at(character, size)? * 64.0 + 0.5) as i32,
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
        let mut font = entry.font.borrow_mut();
        font.set_design_at(matched, size)?;
        let (asc, desc, gap) = font.line_metrics_at(size)?;
        Ok(Some(libm::ceilf(asc - desc + gap) as i32))
    }
}
