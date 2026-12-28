//! TrueType/variable glyf outlines and metrics in caller-owned bounded storage.
//! No shaping, hinting, synthesis or CFF; container decoding is separate.
use ttf_parser::{Face, GlyphId, OutlineBuilder, RawFace, RawFaceTables, Tag};
pub mod container;
pub mod web;

pub const FONT_BYTES: usize = 512 * 1024;
pub const EDGES: usize = 512;
pub const GLYPH_PIXELS: usize = 256 * 256;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    Format,
    Malformed,
    FontLimit,
    UnsupportedOutlines,
    Variable,
    MissingGlyph,
    GlyphLimit,
    EdgeLimit,
    RasterLimit,
    CompositeLimit,
    UnsupportedComposite,
    Features,
    Storage,
    Dictionary,
    DecoderLimit,
    Disabled,
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Format => "unsupported font container or SFNT flavor",
            Self::Malformed => "malformed font container or TrueType font",
            Self::FontLimit => "font byte/table/glyph limit exceeded",
            Self::UnsupportedOutlines => "unsupported font outlines (need glyf/loca)",
            Self::Variable => "unsupported or malformed font variation",
            Self::MissingGlyph => "font does not contain requested Unicode glyph",
            Self::GlyphLimit => "glyph dimensions or pixel size exceed 256",
            Self::EdgeLimit => "glyph flattened edge limit exceeded",
            Self::RasterLimit => "glyph raster operation limit exceeded",
            Self::CompositeLimit => "composite glyph depth/component limit exceeded",
            Self::UnsupportedComposite => {
                "point-attached/scaled-offset composite glyph unsupported"
            }
            Self::Features => "unsupported font-face descriptor, local source, style or escape",
            Self::Storage => "caller font/glyph storage exhausted",
            Self::Dictionary => "Brotli decoder dictionary missing or invalid",
            Self::DecoderLimit => "font decoder allocation/work invariant or limit exceeded",
            Self::Disabled => "native web fonts disabled: build with --features web-fonts and launch with --desktop-profile",
        })
    }
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct GlyphMetrics {
    pub advance: f32,
    pub left: i16,
    /// Offset from the baseline; negative is above it.
    pub top: i16,
    pub width: u16,
    pub height: u16,
}

pub struct Font<'a> {
    face: Face<'a>,
    raw: RawFace<'a>,
}
struct Bounds;
impl OutlineBuilder for Bounds {
    fn move_to(&mut self, _x: f32, _y: f32) {}
    fn line_to(&mut self, _x: f32, _y: f32) {}
    fn quad_to(&mut self, _x1: f32, _y1: f32, _x: f32, _y: f32) {}
    fn curve_to(&mut self, _x1: f32, _y1: f32, _x2: f32, _y2: f32, _x: f32, _y: f32) {}
    fn close(&mut self) {}
}
impl<'a> Font<'a> {
    fn outline(
        &self,
        glyph: GlyphId,
        builder: &mut dyn OutlineBuilder,
    ) -> Option<ttf_parser::Rect> {
        let glyf = self.face.tables().glyf?;
        if let Some(gvar) = &self.face.tables().gvar {
            gvar.outline(glyf, self.face.variation_coordinates(), glyph, builder)
        } else {
            glyf.outline(glyph, builder)
        }
    }
    pub fn parse(bytes: &'a [u8]) -> Result<Self, Error> {
        Self::parse_inner(bytes, false)
    }
    pub fn parse_web(bytes: &'a [u8]) -> Result<Self, Error> {
        Self::parse_inner(bytes, true)
    }
    fn parse_inner(bytes: &'a [u8], variable: bool) -> Result<Self, Error> {
        if bytes.len() > FONT_BYTES {
            return Err(Error::FontLimit);
        }
        if bytes.get(..4) != Some(&b"\0\x01\0\0"[..]) && bytes.get(..4) != Some(&b"true"[..]) {
            return Err(Error::Format);
        }
        let count = bytes.get(4..6).ok_or(Error::Malformed)?;
        let count = u16::from_be_bytes([count[0], count[1]]) as usize;
        if count == 0 || count > 64 {
            return Err(Error::FontLimit);
        }
        let directory = bytes.get(12..12 + count * 16).ok_or(Error::Malformed)?;
        for (index, table) in directory.chunks_exact(16).enumerate() {
            let offset =
                u32::from_be_bytes(table[8..12].try_into().map_err(|_| Error::Malformed)?) as usize;
            let length = u32::from_be_bytes(table[12..16].try_into().map_err(|_| Error::Malformed)?)
                as usize;
            if length > 0 && offset < 12 + count * 16
                || offset
                    .checked_add(length)
                    .is_none_or(|end| end > bytes.len())
            {
                return Err(Error::Malformed);
            }
            if index > 0 && directory[(index - 1) * 16..(index - 1) * 16 + 4] >= table[..4] {
                return Err(Error::Malformed);
            }
            for other in directory[..index * 16].chunks_exact(16) {
                let start =
                    u32::from_be_bytes(other[8..12].try_into().map_err(|_| Error::Malformed)?)
                        as usize;
                let size =
                    u32::from_be_bytes(other[12..16].try_into().map_err(|_| Error::Malformed)?)
                        as usize;
                if length != 0 && size != 0 && offset < start + size && start < offset + length {
                    return Err(Error::Malformed);
                }
            }
        }
        let raw = RawFace::parse(bytes, 0).map_err(|_| Error::Malformed)?;
        let table = |name| raw.table(Tag::from_bytes(name));
        let face = Face::from_raw_tables(RawFaceTables {
            head: table(b"head").ok_or(Error::Malformed)?,
            hhea: table(b"hhea").ok_or(Error::Malformed)?,
            maxp: table(b"maxp").ok_or(Error::Malformed)?,
            glyf: table(b"glyf"),
            loca: table(b"loca"),
            cmap: table(b"cmap"),
            hmtx: table(b"hmtx"),
            os2: table(b"OS/2"),
            fvar: table(b"fvar"),
            gvar: table(b"gvar"),
            avar: table(b"avar"),
            hvar: table(b"HVAR"),
            mvar: table(b"MVAR"),
            ..RawFaceTables::default()
        })
        .map_err(|_| Error::Malformed)?;
        if !variable && raw.table(Tag::from_bytes(b"fvar")).is_some() {
            return Err(Error::Variable);
        }
        if variable && raw.table(Tag::from_bytes(b"fvar")).is_some() && !face.is_variable() {
            return Err(Error::Malformed);
        }
        if face.tables().glyf.is_none() {
            return Err(Error::UnsupportedOutlines);
        }
        if face.number_of_glyphs() > 8192 {
            return Err(Error::FontLimit);
        }
        for tag in [b"cmap", b"hmtx", b"loca"] {
            if raw.table(Tag::from_bytes(tag)).is_none() {
                return Err(Error::Malformed);
            }
        }
        let font = Self { face, raw };
        let mut previous = 0;
        let glyf = font
            .raw
            .table(Tag::from_bytes(b"glyf"))
            .ok_or(Error::Malformed)?;
        for index in 0..=font.face.number_of_glyphs() {
            let offset = font.glyph_offset(index)?;
            if offset < previous || offset > glyf.len() {
                return Err(Error::Malformed);
            }
            previous = offset;
        }
        Ok(font)
    }
    pub fn design(&self, weight: u16, size: u16) -> Result<Self, Error> {
        self.design_at(weight, f32::from(size))
    }
    pub fn design_at(&self, weight: u16, size: f32) -> Result<Self, Error> {
        let mut font = Self {
            face: self.face.clone(),
            raw: self.raw.clone(),
        };
        font.set_design_at(weight, size)?;
        Ok(font)
    }
    pub fn set_design_at(&mut self, weight: u16, size: f32) -> Result<(), Error> {
        if !(1..=1000).contains(&weight) || !(1.0..=256.0).contains(&size) {
            return Err(Error::Features);
        }
        // ttf-parser rejects 64 or more axes before setting any coordinate.
        if self.face.variation_axes().len() >= 64
            && self.face.variation_axes().into_iter().any(|axis| {
                axis.tag == Tag::from_bytes(b"wght") || axis.tag == Tag::from_bytes(b"opsz")
            })
        {
            return Err(Error::Variable);
        }
        for (tag, value) in [
            (Tag::from_bytes(b"wght"), f32::from(weight)),
            (Tag::from_bytes(b"opsz"), size),
        ] {
            if self
                .face
                .variation_axes()
                .into_iter()
                .any(|axis| axis.tag == tag)
                && self.face.set_variation(tag, value).is_none()
            {
                return Err(Error::Variable);
            }
        }
        Ok(())
    }

    pub fn line_metrics(&self, size: u16) -> Result<(f32, f32, f32), Error> {
        self.line_metrics_at(f32::from(size))
    }
    pub fn line_metrics_at(&self, size: f32) -> Result<(f32, f32, f32), Error> {
        let scale = self.scale(size)?;
        Ok((
            f32::from(self.face.ascender()) * scale,
            f32::from(self.face.descender()) * scale,
            f32::from(self.face.line_gap()) * scale,
        ))
    }
    pub fn advance(&self, character: char, size: u16) -> Result<f32, Error> {
        self.advance_at(character, f32::from(size))
    }
    pub fn advance_at(&self, character: char, size: f32) -> Result<f32, Error> {
        let glyph = self.glyph(character)?;
        Ok(
            f32::from(self.face.glyph_hor_advance(glyph).ok_or(Error::Malformed)?)
                * self.scale(size)?,
        )
    }
    fn scale(&self, size: f32) -> Result<f32, Error> {
        if !(1.0..=256.0).contains(&size) {
            return Err(Error::GlyphLimit);
        }
        Ok(size / f32::from(self.face.units_per_em()))
    }
    fn glyph(&self, character: char) -> Result<GlyphId, Error> {
        self.face
            .glyph_index(character)
            .filter(|id| id.0 != 0)
            .ok_or(Error::MissingGlyph)
    }
    pub fn has_glyph(&self, character: char) -> bool {
        self.face.glyph_index(character).is_some_and(|id| id.0 != 0)
    }
    fn glyph_offset(&self, index: u16) -> Result<usize, Error> {
        let raw = &self.raw;
        let head = raw
            .table(Tag::from_bytes(b"head"))
            .ok_or(Error::Malformed)?;
        let loca = raw
            .table(Tag::from_bytes(b"loca"))
            .ok_or(Error::Malformed)?;
        match head.get(50..52) {
            Some([0, 0]) => {
                let at = usize::from(index) * 2;
                let bytes = loca.get(at..at + 2).ok_or(Error::Malformed)?;
                Ok(usize::from(u16::from_be_bytes([bytes[0], bytes[1]])) * 2)
            }
            Some([0, 1]) => {
                let at = usize::from(index) * 4;
                let bytes = loca.get(at..at + 4).ok_or(Error::Malformed)?;
                Ok(u32::from_be_bytes(bytes.try_into().map_err(|_| Error::Malformed)?) as usize)
            }
            _ => Err(Error::Malformed),
        }
    }
    fn glyph_data(&self, glyph: GlyphId) -> Result<&[u8], Error> {
        if glyph.0 >= self.face.number_of_glyphs() {
            return Err(Error::Malformed);
        }
        let glyf = self
            .raw
            .table(Tag::from_bytes(b"glyf"))
            .ok_or(Error::Malformed)?;
        glyf.get(self.glyph_offset(glyph.0)?..self.glyph_offset(glyph.0 + 1)?)
            .ok_or(Error::Malformed)
    }
    fn validate_outline(
        &self,
        glyph: GlyphId,
        depth: usize,
        budget: &mut usize,
    ) -> Result<(), Error> {
        if depth >= 8 || *budget == 0 {
            return Err(Error::CompositeLimit);
        }
        *budget -= 1;
        let data = self.glyph_data(glyph)?;
        if data.is_empty() {
            return Ok(());
        }
        if data.len() < 10 {
            return Err(Error::Malformed);
        }
        let contours = i16::from_be_bytes([data[0], data[1]]);
        if contours >= 0 {
            return Ok(());
        }
        if contours != -1 {
            return Err(Error::Malformed);
        }
        let mut at = 10;
        loop {
            let component = data.get(at..at + 4).ok_or(Error::Malformed)?;
            let flags = u16::from_be_bytes([component[0], component[1]]);
            if flags & 2 == 0 || flags & 0x800 != 0 {
                return Err(Error::UnsupportedComposite);
            }
            let transforms = flags & (8 | 0x40 | 0x80);
            if transforms.count_ones() > 1 {
                return Err(Error::Malformed);
            }
            let argument_bytes = if flags & 1 != 0 { 4 } else { 2 };
            let transform_bytes = match transforms {
                8 => 2,
                0x40 => 4,
                0x80 => 8,
                _ => 0,
            };
            at += 4 + argument_bytes + transform_bytes;
            if at > data.len() {
                return Err(Error::Malformed);
            }
            self.validate_outline(
                GlyphId(u16::from_be_bytes([component[2], component[3]])),
                depth + 1,
                budget,
            )?;
            if flags & 0x20 == 0 {
                if flags & 0x100 != 0 {
                    let length = data.get(at..at + 2).ok_or(Error::Malformed)?;
                    let length = usize::from(u16::from_be_bytes([length[0], length[1]]));
                    if at + 2 + length > data.len() {
                        return Err(Error::Malformed);
                    }
                }
                return Ok(());
            }
        }
    }
    pub fn metrics(&self, character: char, size: u16) -> Result<GlyphMetrics, Error> {
        self.metrics_at(character, f32::from(size))
    }
    pub fn metrics_at(&self, character: char, size: f32) -> Result<GlyphMetrics, Error> {
        let glyph = self.glyph(character)?;
        self.validate_outline(glyph, 0, &mut 64)?;
        let scale = self.scale(size)?;
        let advance =
            f32::from(self.face.glyph_hor_advance(glyph).ok_or(Error::Malformed)?) * scale;
        let Some(bounds) = self.outline(glyph, &mut Bounds) else {
            let data = self.glyph_data(glyph)?;
            if !data.is_empty() && data.get(..2) != Some(&[0, 0][..]) {
                return Err(Error::Malformed);
            }
            return Ok(GlyphMetrics {
                advance,
                ..GlyphMetrics::default()
            });
        };
        let floor = |x: f32| {
            let n = x as i32;
            if (n as f32) > x {
                n - 1
            } else {
                n
            }
        };
        let ceil = |x: f32| {
            let n = x as i32;
            if (n as f32) < x {
                n + 1
            } else {
                n
            }
        };
        let left = floor(f32::from(bounds.x_min) * scale);
        let top = floor(-f32::from(bounds.y_max) * scale);
        let width = ceil(f32::from(bounds.x_max) * scale) - left;
        let height = ceil(-f32::from(bounds.y_min) * scale) - top;
        if !(0..=256).contains(&width)
            || !(0..=256).contains(&height)
            || !(i32::from(i16::MIN)..=i32::from(i16::MAX)).contains(&left)
            || !(i32::from(i16::MIN)..=i32::from(i16::MAX)).contains(&top)
        {
            return Err(Error::GlyphLimit);
        }
        Ok(GlyphMetrics {
            advance,
            left: left as i16,
            top: top as i16,
            width: width as u16,
            height: height as u16,
        })
    }

    pub fn ink_bounds_at(
        &self,
        character: char,
        size: f32,
        line_height: i32,
    ) -> Result<(i32, i32), Error> {
        let metrics = self.metrics_at(character, size)?;
        let (asc, desc, gap) = self.line_metrics_at(size)?;
        let baseline = (line_height as f32 - (asc - desc + gap)) * 0.5 + asc;
        let top = (baseline + 0.5) as i32 + i32::from(metrics.top);
        // Cover rounding differences when the absolute baseline is scaled later.
        Ok((top - 2, top + i32::from(metrics.height) + 2))
    }

    /// Fill grayscale pixels with 4x4 subpixel nonzero-winding coverage.
    /// Outlines (including composites) are decoded by ttf-parser without allocation.
    pub fn rasterize(
        &self,
        character: char,
        size: u16,
        pixels: &mut [u8],
        edges: &mut [Edge],
    ) -> Result<GlyphMetrics, Error> {
        self.rasterize_at(character, f32::from(size), pixels, edges)
    }
    pub fn rasterize_at(
        &self,
        character: char,
        size: f32,
        pixels: &mut [u8],
        edges: &mut [Edge],
    ) -> Result<GlyphMetrics, Error> {
        let metrics = self.metrics_at(character, size)?;
        let length = usize::from(metrics.width) * usize::from(metrics.height);
        if length > GLYPH_PIXELS || length > pixels.len() {
            return Err(Error::Storage);
        }
        pixels[..length].fill(0);
        if length == 0 {
            return Ok(metrics);
        }
        let edge_capacity = edges.len().min(EDGES);
        let mut outline = Outline {
            edges: &mut edges[..edge_capacity],
            used: 0,
            overflow: false,
            current: (0.0, 0.0),
            first: (0.0, 0.0),
            scale: self.scale(size)?,
            left: f32::from(metrics.left),
            top: f32::from(metrics.top),
        };
        let bounds = self.outline(self.glyph(character)?, &mut outline);
        if outline.overflow {
            return Err(Error::EdgeLimit);
        }
        if bounds.is_none() {
            return Err(Error::Malformed);
        }
        if length * outline.used * 16 > 64 * 1024 * 1024 {
            return Err(Error::RasterLimit);
        }
        let width = usize::from(metrics.width);
        for y in 0..usize::from(metrics.height) {
            for sy in 0..4 {
                let sample_y = y as f32 + (sy as f32 + 0.5) * 0.25;
                raster_sample(
                    &outline.edges[..outline.used],
                    sample_y,
                    &mut pixels[y * width..(y + 1) * width],
                );
            }
        }
        for pixel in &mut pixels[..length] {
            *pixel = ((u16::from(*pixel) * 255 + 8) / 16) as u8;
        }
        Ok(metrics)
    }
}

#[derive(Clone, Copy)]
struct Crossing {
    x: f32,
    winding: i32,
}

#[inline(never)]
fn raster_sample(edges: &[Edge], sample_y: f32, row: &mut [u8]) {
    // The same 4x4 samples, with each intersection computed once per scanline.
    let mut crossings = [Crossing { x: 0., winding: 0 }; EDGES];
    let mut count = 0;
    let mut winding = 0;
    for edge in edges {
        if edge.y0 <= sample_y && edge.y1 > sample_y || edge.y1 <= sample_y && edge.y0 > sample_y {
            let direction = if edge.y1 > edge.y0 { 1 } else { -1 };
            crossings[count] = Crossing {
                x: edge.x0 + (sample_y - edge.y0) * (edge.x1 - edge.x0) / (edge.y1 - edge.y0),
                winding: direction,
            };
            winding += direction;
            count += 1;
        }
    }
    crossings[..count].sort_unstable_by(|a, b| a.x.total_cmp(&b.x));
    let mut at = 0;
    for (x, pixel) in row.iter_mut().enumerate() {
        for sx in 0..4 {
            let sample_x = x as f32 + (sx as f32 + 0.5) * 0.25;
            while at < count && crossings[at].x <= sample_x {
                winding -= crossings[at].winding;
                at += 1;
            }
            *pixel += u8::from(winding != 0);
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Edge {
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
}
impl Edge {
    pub const EMPTY: Self = Self {
        x0: 0.0,
        y0: 0.0,
        x1: 0.0,
        y1: 0.0,
    };
}
struct Outline<'a> {
    edges: &'a mut [Edge],
    used: usize,
    overflow: bool,
    current: (f32, f32),
    first: (f32, f32),
    scale: f32,
    left: f32,
    top: f32,
}
impl Outline<'_> {
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.scale - self.left, -y * self.scale - self.top)
    }
    fn segment(&mut self, next: (f32, f32)) {
        if self.used >= self.edges.len().min(EDGES) {
            self.overflow = true;
            return;
        }
        self.edges[self.used] = Edge {
            x0: self.current.0,
            y0: self.current.1,
            x1: next.0,
            y1: next.1,
        };
        self.used += 1;
        self.current = next;
    }
}
impl OutlineBuilder for Outline<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.current = self.point(x, y);
        self.first = self.current;
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.segment(self.point(x, y));
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let start = self.current;
        let control = self.point(x1, y1);
        let end = self.point(x, y);
        for step in 1..=16 {
            let t = step as f32 / 16.0;
            let u = 1.0 - t;
            self.segment((
                u * u * start.0 + 2.0 * u * t * control.0 + t * t * end.0,
                u * u * start.1 + 2.0 * u * t * control.1 + t * t * end.1,
            ));
        }
    }
    fn curve_to(&mut self, _: f32, _: f32, _: f32, _: f32, _: f32, _: f32) {
        // glyf outlines never call cubic paths.
        self.overflow = true;
    }
    fn close(&mut self) {
        self.segment(self.first);
    }
}

#[derive(Clone, Copy)]
pub struct CacheEntry {
    character: char,
    size: u16,
    start: usize,
    length: usize,
    metrics: GlyphMetrics,
    valid: bool,
}
impl CacheEntry {
    pub const EMPTY: Self = Self {
        character: '\0',
        size: 0,
        start: 0,
        length: 0,
        metrics: GlyphMetrics {
            advance: 0.0,
            left: 0,
            top: 0,
            width: 0,
            height: 0,
        },
        valid: false,
    };
}
/// The borrow prevents changing/releasing font bytes while glyphs are cached.
/// A full cache resets at the next request; outstanding pixel slices borrow it.
pub struct GlyphCache<'font, 'storage> {
    font: Font<'font>,
    entries: &'storage mut [CacheEntry],
    pixels: &'storage mut [u8],
    edges: &'storage mut [Edge],
    used: usize,
}
impl<'font, 'storage> GlyphCache<'font, 'storage> {
    pub fn new(
        font: Font<'font>,
        entries: &'storage mut [CacheEntry],
        pixels: &'storage mut [u8],
        edges: &'storage mut [Edge],
    ) -> Result<Self, Error> {
        if entries.is_empty()
            || entries.len() > 64
            || pixels.len() > GLYPH_PIXELS
            || edges.len() > EDGES
        {
            return Err(Error::Storage);
        }
        entries.fill(CacheEntry::EMPTY);
        Ok(Self {
            font,
            entries,
            pixels,
            edges,
            used: 0,
        })
    }
    pub fn reset(&mut self) {
        self.entries.fill(CacheEntry::EMPTY);
        self.pixels[..self.used].fill(0);
        self.used = 0;
    }
    pub fn glyph(&mut self, character: char, size: u16) -> Result<(GlyphMetrics, &[u8]), Error> {
        if let Some(entry) = self
            .entries
            .iter()
            .find(|e| e.valid && e.character == character && e.size == size)
        {
            return Ok((
                entry.metrics,
                &self.pixels[entry.start..entry.start + entry.length],
            ));
        }
        let metrics = self.font.metrics(character, size)?;
        let length = usize::from(metrics.width) * usize::from(metrics.height);
        if length > self.pixels.len() {
            return Err(Error::Storage);
        }
        if self.used + length > self.pixels.len() || self.entries.iter().all(|e| e.valid) {
            self.reset();
        }
        let metrics =
            self.font
                .rasterize(character, size, &mut self.pixels[self.used..], self.edges)?;
        let slot = self
            .entries
            .iter_mut()
            .find(|e| !e.valid)
            .ok_or(Error::Storage)?;
        *slot = CacheEntry {
            character,
            size,
            start: self.used,
            length,
            metrics,
            valid: true,
        };
        let start = self.used;
        self.used += length;
        Ok((metrics, &self.pixels[start..self.used]))
    }
}

#[cfg(test)]
pub(crate) mod tests;
