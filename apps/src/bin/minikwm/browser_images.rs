use super::{engine, os, Buffer, Rect, Row, URL};
use core::fmt::Write;
use minik_apps::image::{self, Decoded, Fit, Size};

pub enum Error {
    Host(os::http::Error),
    Source(image::Error),
    Decode(image::Error),
    Svg(image::Error),
    SvgFit,
    Mime,
    Budget,
    Digest,
}
impl From<os::http::Error> for Error {
    fn from(error: os::http::Error) -> Self {
        Self::Host(error)
    }
}
impl From<core::fmt::Error> for Error {
    fn from(error: core::fmt::Error) -> Self {
        Self::Host(error.into())
    }
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Host(error) => write!(f, "resource host: {}", error),
            Self::Source(error) => write!(f, "responsive source: {}", error),
            Self::Decode(error) => write!(f, "image decoder: {}", error),
            Self::Svg(image::Error::Format) => f.write_str("invalid or unsupported SVG"),
            Self::Svg(image::Error::Capacity) => {
                f.write_str("SVG input, geometry, raster or work budget exceeded")
            }
            Self::Svg(error) => write!(f, "SVG decoder: {}", error),
            Self::SvgFit => f.write_str("SVG object-fit subset requires fill"),
            Self::Mime => f.write_str("image MIME type does not match a supported format"),
            Self::Budget => f.write_str("image mapping, scratch or cache budget exceeded"),
            Self::Digest => f.write_str("image source digest failed"),
        }
    }
}

struct Mapping {
    address: u64,
    pages: usize,
    length: usize,
}
impl Mapping {
    fn new(length: usize) -> Result<Self, os::http::Error> {
        let pages = length.div_ceil(os::PAGE_SIZE);
        Ok(Self {
            address: os::memory::reserve(pages, os::VM_READ | os::VM_WRITE)?,
            pages,
            length,
        })
    }
    fn bytes(&self) -> &[u8] {
        // Each mapping is exclusive to this cache and lives until its Drop.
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
                "browser: image cache unmap: {} ({})",
                os::error_message(error),
                error
            );
        }
    }
}
struct Entry {
    node: u16,
    generation: u64,
    source_digest: [u8; 32],
    size: Size,
    pixels: Option<Mapping>,
    decoded: Option<Decoded>,
    stamp: u64,
    density: f32,
    color: u32,
    fit: u8,
}
pub const ENTRIES: usize = 32;
pub struct Cache {
    entries: [Option<Entry>; ENTRIES],
    generation: u64,
    clock: u64,
    pub loaded: usize,
    pub failed: usize,
    scratch: usize,
    frame_limit: u64,
}
impl Cache {
    pub fn new(profile: bool) -> Result<&'static mut Self, os::http::Error> {
        let bytes = core::mem::size_of::<Self>();
        let address =
            os::memory::reserve(bytes.div_ceil(os::PAGE_SIZE), os::VM_READ | os::VM_WRITE)?;
        let pointer = address as *mut Self;
        // Initialize in place without copying the cache through the 64 KiB WM stack.
        unsafe {
            for i in 0..ENTRIES {
                core::ptr::addr_of_mut!((*pointer).entries)
                    .cast::<Option<Entry>>()
                    .add(i)
                    .write(None);
            }
            core::ptr::addr_of_mut!((*pointer).generation).write(0);
            core::ptr::addr_of_mut!((*pointer).clock).write(0);
            core::ptr::addr_of_mut!((*pointer).loaded).write(0);
            core::ptr::addr_of_mut!((*pointer).failed).write(0);
            core::ptr::addr_of_mut!((*pointer).scratch).write(if profile {
                image::SCRATCH
            } else {
                256 * 1024
            });
            core::ptr::addr_of_mut!((*pointer).frame_limit).write(if profile { 2048 } else { 512 });
            Ok(&mut *pointer)
        }
    }
    pub fn reset(&mut self) {
        for entry in &mut self.entries {
            *entry = None;
        }
        self.generation = self.generation.wrapping_add(1);
        self.loaded = 0;
        self.failed = 0;
    }
    fn available(&self) -> Result<usize, os::http::Error> {
        let pid = unsafe { os::raw_syscall(os::SELF_PID, 0, 0, 0, 0) };
        if pid <= 0 {
            return Err(os::http::Error::System(pid));
        }
        for i in 0..16 {
            if let Some(info) = os::runtime::process_info(i)? {
                if info.pid == pid as u64 {
                    return Ok(self
                        .frame_limit
                        .saturating_sub(info.owned_frames)
                        .min(
                            self.frame_limit
                                .saturating_sub(os::memory::reserved_pages() as u64),
                        )
                        .saturating_sub(16) as usize
                        * os::PAGE_SIZE);
                }
            }
        }
        Err(os::http::Error::System(os::UNAVAILABLE))
    }
    pub fn raster_pages(&self) -> Result<usize, Error> {
        let reclaimable: usize = self
            .entries
            .iter()
            .flatten()
            .filter_map(|entry| entry.pixels.as_ref())
            .map(|mapping| mapping.pages * os::PAGE_SIZE)
            .sum();
        let available = self.available()?.saturating_add(reclaimable);
        let raster = if self.frame_limit > 512 {
            available
        } else {
            available.saturating_sub(64 * 1024) / 2
        };
        Ok((raster / os::PAGE_SIZE).min(image::PIXELS * 4 / os::PAGE_SIZE))
    }
    fn source<'a>(
        engine: &'a engine::Engine<'_>,
        node: u16,
        viewport: Size,
        dpr: u32,
    ) -> Result<image::Candidate<'a>, image::Error> {
        let n = engine.nodes[node as usize];
        let mut source = n;
        let mut picture_source = false;
        if n.parent != engine::NONE && engine.text(engine.nodes[n.parent as usize].tag) == "picture"
        {
            let mut child = engine.nodes[n.parent as usize].first;
            while child != engine::NONE && child != node {
                let candidate = engine.nodes[child as usize];
                if engine.text(candidate.tag) == "source" {
                    let mime = engine.text(candidate.image.mime);
                    if (mime.is_empty()
                        || matches!(
                            mime,
                            "image/jpeg" | "image/png" | "image/gif" | "image/svg+xml"
                        ))
                        && image::media_matches_size(
                            engine.text(candidate.image.media),
                            viewport.width,
                            viewport.height,
                        )?
                    {
                        source = candidate;
                        picture_source = true;
                        break;
                    }
                }
                child = candidate.next;
            }
        }
        let sizes = if source.image.sizes.len == 0 {
            n.image.sizes
        } else {
            source.image.sizes
        };
        let slot = image::slot_width(engine.text(sizes), viewport.width, viewport.width)?;
        image::select_candidate(
            engine.text(source.image.srcset),
            if picture_source {
                ""
            } else {
                engine.text(n.href)
            },
            slot,
            dpr,
        )
    }
    pub fn ensure(
        &mut self,
        engine: &mut engine::Engine<'_>,
        client: &mut os::http::Client,
        base: &str,
        node: u16,
        viewport: Size,
        dpr: u32,
        pixel_limit: usize,
    ) -> Result<bool, Error> {
        let n = engine.nodes[node as usize];
        let size = Size {
            width: (n.bounds.w.max(1) as u32).saturating_mul(dpr),
            height: (n.bounds.h.max(1) as u32).saturating_mul(dpr),
        }
        .bounded_to(pixel_limit)
        .map_err(Error::Decode)?;
        let mut url = Buffer::<URL>::default();
        let mut density = 1.;
        let identity = (|| -> Result<[u8; 32], Error> {
            if n.image.vector.len > 0 {
                write!(url, "inline:{}", node)?;
            } else {
                let source = Self::source(engine, node, viewport, dpr).map_err(Error::Source)?;
                density = source.density;
                let target = os::http::Url::parse(base)?.resolve(source.url)?;
                write!(url, "{}", target)?;
                if base.starts_with("https:") && !url.text().starts_with("https:") {
                    return Err(os::http::Error::Downgrade.into());
                }
            }
            os::crypto::sha256(url.text().as_bytes()).map_err(|error| {
                os::eprintln!("browser: image source digest: {}", error);
                Error::Digest
            })
        })();
        let source_digest = match identity {
            Ok(digest) => digest,
            Err(error) => {
                for entry in &mut self.entries {
                    if entry.as_ref().is_some_and(|e| e.node == node) {
                        *entry = None;
                    }
                }
                return Err(error);
            }
        };
        self.clock = self.clock.wrapping_add(1);
        if let Some(entry) = self.entries.iter_mut().flatten().find(|entry| {
            entry.node == node
                && entry.generation == self.generation
                && entry.source_digest == source_digest
                && entry.size == size
                && entry.density == density
                && entry.color == n.style.color
                && entry.fit == n.style.object_fit
        }) {
            entry.stamp = self.clock;
            return Ok(false);
        }
        // Keep a compatible raster charged to the budget until its replacement succeeds.
        let fallback = self.entries.iter().position(|entry| {
            entry.as_ref().is_some_and(|e| {
                e.node == node
                    && e.generation == self.generation
                    && e.source_digest == source_digest
                    && e.density == density
                    && e.color == n.style.color
                    && e.fit == n.style.object_fit
                    && e.pixels.is_some()
                    && e.decoded.is_some()
            })
        });
        for (index, entry) in self.entries.iter_mut().enumerate() {
            if Some(index) != fallback && entry.as_ref().is_some_and(|e| e.node == node) {
                *entry = None;
            }
        }
        let bytes = size.pixels().map_err(Error::Decode)? * 4;
        while self
            .entries
            .iter()
            .flatten()
            .filter_map(|e| e.pixels.as_ref())
            .map(|m| m.pages * os::PAGE_SIZE)
            .sum::<usize>()
            + bytes.div_ceil(os::PAGE_SIZE) * os::PAGE_SIZE
            > image::PIXELS * 4
            || self.entries.iter().all(Option::is_some)
        {
            let oldest = self
                .entries
                .iter()
                .enumerate()
                .filter(|(i, _)| Some(*i) != fallback)
                .filter_map(|(i, e)| e.as_ref().map(|e| (i, e.stamp)))
                .min_by_key(|&(_, stamp)| stamp)
                .map(|(i, _)| i)
                .ok_or(Error::Budget)?;
            self.entries[oldest] = None;
        }
        let index = self
            .entries
            .iter()
            .position(Option::is_none)
            .ok_or(Error::Budget)?;
        let mut entry = Entry {
            node,
            generation: self.generation,
            source_digest,
            size,
            pixels: None,
            decoded: None,
            stamp: self.clock,
            density,
            color: n.style.color,
            fit: n.style.object_fit,
        };
        let result = (|| -> Result<Decoded, Error> {
            // Finish TLS before borrowing its idle workspace for raster decoding.
            let response = if n.image.vector.len == 0 {
                let response = client.get(url.text())?;
                if !(200..300).contains(&response.status) {
                    return Err(os::http::Error::Status(response.status).into());
                }
                Some(response)
            } else {
                None
            };
            if bytes.div_ceil(os::PAGE_SIZE) * os::PAGE_SIZE > self.available()? {
                return Err(Error::Budget);
            }
            let mut output = Mapping::new(bytes)?;
            let decoded = if n.image.vector.len > 0 {
                if n.style.object_fit != 0 {
                    return Err(Error::SvgFit);
                }
                let natural = image::svg::rasterize(
                    engine.text(n.image.vector),
                    size,
                    output.bytes_mut(),
                    n.style.color,
                )
                .map_err(Error::Svg)?;
                Decoded {
                    natural,
                    raster: size,
                }
            } else {
                let response = response.ok_or(Error::Budget)?;
                let mut mime = "";
                for h in response.headers().split(|&b| b == b'\n') {
                    if let Some(colon) = h.iter().position(|&b| b == b':') {
                        if h[..colon].eq_ignore_ascii_case(b"content-type") {
                            mime = core::str::from_utf8(
                                h[colon + 1..]
                                    .split(|&b| b == b';')
                                    .next()
                                    .unwrap_or_default()
                                    .trim_ascii(),
                            )
                            .map_err(|_| Error::Mime)?;
                        }
                    }
                }
                if mime.eq_ignore_ascii_case("image/svg+xml") {
                    if n.style.object_fit != 0 {
                        return Err(Error::SvgFit);
                    }
                    let text = core::str::from_utf8(response.body())
                        .map_err(|_| Error::Svg(image::Error::Format))?;
                    let natural =
                        image::svg::rasterize(text, size, output.bytes_mut(), n.style.color)
                            .map_err(Error::Svg)?;
                    Decoded {
                        natural,
                        raster: size,
                    }
                } else {
                    let body = response.body();
                    let jpeg = body.starts_with(&[255, 216]);
                    let png = body.starts_with(b"\x89PNG\r\n\x1a\n");
                    let gif = body.starts_with(b"GIF87a") || body.starts_with(b"GIF89a");
                    if !((jpeg && mime.eq_ignore_ascii_case("image/jpeg"))
                        || (png && mime.eq_ignore_ascii_case("image/png"))
                        || (gif && mime.eq_ignore_ascii_case("image/gif")))
                    {
                        return Err(Error::Mime);
                    }
                    let available = self
                        .available()?
                        .saturating_sub(bytes.div_ceil(os::PAGE_SIZE) * os::PAGE_SIZE);
                    let reusable =
                        os::http::Client::with_idle_tls_workspace(0, |_| 512 * 1024)?.unwrap_or(0);
                    let capacity = self.scratch.min(available.max(reusable));
                    if capacity < 16 * 1024 {
                        return Err(Error::Budget);
                    }
                    let mut attempt = 16 * 1024;
                    loop {
                        let decoded = {
                            match os::http::Client::with_idle_tls_workspace(attempt, |scratch| {
                                image::decode(body, scratch, output.bytes_mut(), size)
                            })? {
                                Some(result) => result,
                                None => {
                                    let mut scratch = Mapping::new(attempt)?;
                                    image::decode(
                                        body,
                                        scratch.bytes_mut(),
                                        output.bytes_mut(),
                                        size,
                                    )
                                }
                            }
                        };
                        match decoded {
                            Err(image::Error::Capacity) if attempt < capacity => {
                                // Avoid a near-double reservation for a small JPEG plane deficit.
                                attempt = if attempt < 128 * 1024 {
                                    attempt * 2
                                } else {
                                    attempt + 64 * 1024
                                }
                                .min(capacity);
                            }
                            result => break result.map_err(Error::Decode)?,
                        }
                    }
                }
            };
            entry.pixels = Some(output);
            Ok(decoded)
        })();
        let changed = match result {
            Ok(decoded) => {
                self.loaded += 1;
                os::println!(
                    "browser: image node {} raster={}x{} natural={}x{} bytes={}",
                    node,
                    decoded.raster.width,
                    decoded.raster.height,
                    decoded.natural.width,
                    decoded.natural.height,
                    bytes
                );
                entry.decoded = Some(decoded);
                let previous = engine.nodes[node as usize].image.natural;
                engine.nodes[node as usize].image.natural = [
                    (decoded.natural.width as f32 / density).max(1.) as u32,
                    (decoded.natural.height as f32 / density).max(1.) as u32,
                ];
                previous != engine.nodes[node as usize].image.natural
            }
            Err(error) => {
                self.failed += 1;
                os::eprintln!(
                    "browser: image node {} generation {}: {} raster={}x{} bytes={}",
                    node,
                    self.generation,
                    error,
                    size.width,
                    size.height,
                    bytes
                );
                if let Some(index) = fallback {
                    let previous = self.entries[index].take().expect("retained raster");
                    entry.pixels = previous.pixels;
                    entry.decoded = previous.decoded;
                    os::eprintln!(
                        "browser: image node {} retained prior decoded raster after resize failure",
                        node
                    );
                }
                false
            }
        };
        if let Some(index) = fallback {
            self.entries[index] = None;
        }
        self.entries[index] = Some(entry);
        Ok(changed)
    }
    pub fn draw(&self, row: &mut Row<'_>, rect: Rect, node: u16, fit: u8) {
        let Some(entry) = self
            .entries
            .iter()
            .flatten()
            .find(|e| e.node == node && e.generation == self.generation)
        else {
            return;
        };
        let (Some(pixels), Some(decoded)) = (&entry.pixels, entry.decoded) else {
            return;
        };
        let raster = match image::Rgba::new(pixels.bytes(), decoded.raster) {
            Ok(raster) => raster,
            Err(error) => {
                os::eprintln!("browser: invalid cached image raster: {}", error);
                return;
            }
        };
        let scale = row.scale;
        let left = (rect.x * scale).max(row.x);
        let right = ((rect.x + rect.w) * scale).min(row.x + row.pixels.len() as i32);
        let y = row.physical_y - rect.y * scale;
        if left >= right || y < 0 || y >= rect.h * scale {
            return;
        }
        let box_size = Size {
            width: (rect.w * scale) as u32,
            height: (rect.h * scale) as u32,
        };
        let fit = match fit {
            1 => Fit::Contain,
            2 => Fit::Cover,
            3 => Fit::None,
            4 => Fit::ScaleDown,
            _ => Fit::Fill,
        };
        let intrinsic = Size {
            width: (decoded.natural.width as f32 / entry.density * scale as f32).max(1.) as u32,
            height: (decoded.natural.height as f32 / entry.density * scale as f32).max(1.) as u32,
        };
        for x in left..right {
            let Some(source) = raster.sample(
                intrinsic,
                box_size,
                (x - rect.x * scale) as u32,
                y as u32,
                fit,
            ) else {
                continue;
            };
            let target = &mut row.pixels[(x - row.x) as usize];
            let alpha = source[3] as u32;
            let mut value = 0;
            for (i, shift) in [16, 8, 0].into_iter().enumerate() {
                let channel =
                    (source[i] as u32 * alpha + (*target >> shift & 255) * (255 - alpha) + 127)
                        / 255;
                value |= channel << shift;
            }
            *target = value;
        }
    }
}
