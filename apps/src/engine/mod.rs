//! Allocation-free native document engine. All page-controlled storage is bounded.
mod css;
mod dimension;
mod flex;
pub mod fonts;
mod formatting;
mod grid;
pub mod js;
mod layout;
pub mod media;
mod parser;
mod position;
mod transform;
pub use layout::{Metrics, TextMetrics};
pub use parser::attributes;
pub use css::screen_media_matches;
#[cfg(test)]
mod tests;

pub const NODES: usize = 512;
pub const RULES: usize = 128;
pub const PAINTS: usize = 2048;
pub const STRINGS: usize = 98304;
pub const NONE: u16 = u16::MAX;

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Span {
    pub start: u32,
    pub len: u32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    Nodes,
    Strings,
    Rules,
    Attributes,
    Paint,
    Depth,
    Html,
    Encoding,
    Stylesheet,
    StylesheetDepth,
    LayoutOperations,
    Interrupted,
    LayoutSize,
    LayoutMeasurements,
    FlexSizing,
    GridSizing,
    SelectorOperations,
    PositionSizing,
    LayoutStack,
    IntrinsicCache,
    OverflowSizing,
    TransformSizing,
    Font(crate::font::Error),
    JavaScript(js::Error),
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Nodes => f.write_str("DOM node budget exceeded"),
            Self::Strings => f.write_str("page string budget exceeded"),
            Self::Rules => f.write_str("CSS rule budget exceeded"),
            Self::Attributes => f.write_str("HTML attribute budget exceeded"),
            Self::Paint => f.write_str("paint budget exceeded"),
            Self::Depth => f.write_str("DOM nesting budget exceeded"),
            Self::Html => f.write_str("malformed HTML"),
            Self::Encoding => f.write_str("invalid UTF-8"),
            Self::Stylesheet => f.write_str("malformed stylesheet"),
            Self::StylesheetDepth => f.write_str("CSS nesting budget exceeded"),
            Self::LayoutOperations => f.write_str("layout operation budget exceeded"),
            Self::Interrupted => f.write_str("document work cancelled or deadline exceeded"),
            Self::LayoutSize => f.write_str("layout extent budget exceeded"),
            Self::LayoutMeasurements => f.write_str("layout measurement budget exceeded"),
            Self::FlexSizing => f.write_str("unsupported intrinsic flex sizing"),
            Self::GridSizing => f.write_str("unsupported grid sizing or placement"),
            Self::SelectorOperations => f.write_str("CSS selector operation budget exceeded"),
            Self::PositionSizing => f.write_str("unsupported positioned sizing or stacking"),
            Self::LayoutStack => f.write_str("layout stack budget exceeded"),
            Self::IntrinsicCache => f.write_str("intrinsic measurement cache budget exceeded"),
            Self::OverflowSizing => f.write_str("unsupported nested scrolling overflow"),
            Self::TransformSizing => f.write_str("unsupported translation or transform extent"),
            Self::Font(error) => write!(f, "font: {}", error),
            Self::JavaScript(e) => write!(f, "JavaScript: {}", e),
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct Style {
    pub color: u32,
    pub background: Option<u32>,
    pub background_alpha: Option<u8>,
    pub border_radius: u16,
    pub border_color: u32,
    pub font: i32,
    pub font_delta: i16,
    pub font_family: Span,
    pub font_weight: u16,
    pub letter_spacing: fonts::LetterSpacing,
    pub line_height: fonts::LineHeight,
    pub margin: [i32; 4],
    pub padding: [i32; 4],
    pub border: i32,
    pub width: Option<i32>,
    pub height: Option<i32>,
    pub display: u8, // hidden, inline, block, flex, grid, contents, inline-block
    pub flex: Flex,
    pub grid: Grid,
    pub object_fit: u8,
    pub width_value: Span,
    pub height_value: Span,
    pub inset: [Span; 4],
    pub position: u8,   // static, relative, absolute, fixed
    pub text_align: u8, // left, center, right
    pub z_index: Option<u16>,
    pub min_height: Option<i32>,
    pub max_width: Option<i32>,
    pub max_height: Option<i32>,
    pub clip: [u16; 4], // zero top disables; px + 4097, u16::MAX means auto
    pub visibility: u8,
    pub white_space: u8,   // normal, nowrap; whitespace still collapses
    pub overflow: [u8; 2], // x/y: visible, hidden, clip, auto, scroll
    pub transform: Span,
}
impl Style {
    pub fn font_size_fixed(self) -> u16 {
        (self.font * 64 + i32::from(self.font_delta)) as u16
    }
}

/// Row-major auto-placement in explicit px/fr/min-content columns.
#[derive(Clone, Copy)]
pub struct Grid {
    pub columns: [i32; 8], // positive px, negative fr, i32::MIN min-content
    pub track_min: [i16; 8],
    pub auto_repeat: u8, // high bit auto-fit; low bits one-based insertion track
    pub justify: u8,
    pub count: u8,
    pub unsupported: u8,
    pub placement: [u8; 4], // row/column start/end: auto0, lines1/2, unsupported255
}
impl Default for Grid {
    fn default() -> Self {
        Self {
            columns: [-1, 0, 0, 0, 0, 0, 0, 0],
            track_min: [-1; 8],
            auto_repeat: 0,
            justify: 0,
            count: 1,
            unsupported: 0,
            placement: [0; 4],
        }
    }
}

#[derive(Clone, Copy, Default)]
pub struct ImageAttrs {
    pub srcset: Span,
    pub sizes: Span,
    pub media: Span,
    pub mime: Span,
    pub vector: Span,
    pub natural: [u32; 2],
    pub hints: [u16; 2],
}
impl ImageAttrs {
    pub const EMPTY: Self = Self {
        srcset: Span { start: 0, len: 0 },
        sizes: Span { start: 0, len: 0 },
        media: Span { start: 0, len: 0 },
        mime: Span { start: 0, len: 0 },
        vector: Span { start: 0, len: 0 },
        natural: [0; 2],
        hints: [0; 2],
    };
}

#[derive(Clone, Copy)]
pub struct Flex {
    pub direction: u8,
    pub justify: u8,
    pub align: u8,
    pub grow: u16,
    pub shrink: u16,
    pub basis: Option<i32>,
    pub basis_percent: bool,
    pub gap: [i32; 2],
    pub margin_auto: u8,
    pub min_zero: u8,
    pub unsupported: u8,
}
impl Flex {
    pub const DEFAULT: Self = Self {
        direction: 0,
        justify: 0,
        align: 0,
        grow: 0,
        shrink: 1,
        basis: None,
        basis_percent: false,
        gap: [0; 2],
        margin_auto: 0,
        min_zero: 0,
        unsupported: 0,
    };
}
impl Default for Flex {
    fn default() -> Self {
        Self::DEFAULT
    }
}

#[derive(Clone, Copy)]
pub struct Node {
    pub tag: Span,
    pub text: Span,
    pub id: Span,
    pub class: Span,
    pub inline: Span,
    pub href: Span,
    pub handler: Span,
    pub callback: u16,
    pub controls: bool,
    pub muted: bool,
    pub stylesheet: bool,
    pub script: js::Script,
    pub parent: u16,
    pub first: u16,
    pub next: u16,
    pub style: Style,
    pub bounds: BoxRect,
    pub attributes: Span, // arena indices, or tagged packed bytes in the string pool
    pub image: ImageAttrs,
    pub tree_order: u16,
    pub bounds_ready: u8, // known width/height; absolute ancestry; viewport-fixed box
    pub visual_offset: [i32; 2],
    aligned_line: u32,
    paint_stacking: [u32; 4],
}
impl Node {
    pub const EMPTY: Self = Self {
        tag: Span { start: 0, len: 0 },
        text: Span { start: 0, len: 0 },
        id: Span { start: 0, len: 0 },
        class: Span { start: 0, len: 0 },
        inline: Span { start: 0, len: 0 },
        href: Span { start: 0, len: 0 },
        handler: Span { start: 0, len: 0 },
        callback: NONE,
        controls: false,
        muted: false,
        stylesheet: false,
        script: js::Script::EMPTY,
        parent: NONE,
        first: NONE,
        next: NONE,
        style: Style {
            color: 0x153448,
            background: None,
            background_alpha: None,
            border_radius: 0,
            border_color: 0,
            font: 7,
            font_delta: 0,
            font_family: Span { start: 0, len: 0 },
            font_weight: 400,
            letter_spacing: fonts::LetterSpacing::Normal,
            line_height: fonts::LineHeight::Normal,
            margin: [0; 4],
            padding: [0; 4],
            border: 0,
            width: None,
            height: None,
            display: 1,
            flex: Flex::DEFAULT,
            grid: Grid {
                columns: [-1, 0, 0, 0, 0, 0, 0, 0],
                track_min: [-1; 8],
                auto_repeat: 0,
                justify: 0,
                count: 1,
                unsupported: 0,
                placement: [0; 4],
            },
            object_fit: 0,
            width_value: Span { start: 0, len: 0 },
            height_value: Span { start: 0, len: 0 },
            inset: [Span { start: 0, len: 0 }; 4],
            position: 0,
            text_align: 0,
            z_index: None,
            min_height: None,
            max_width: None,
            max_height: None,
            clip: [0; 4],
            visibility: 0,
            white_space: 0,
            overflow: [0; 2],
            transform: Span { start: 0, len: 0 },
        },
        bounds: BoxRect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        },
        attributes: Span { start: 0, len: 0 },
        image: ImageAttrs::EMPTY,
        tree_order: 0,
        bounds_ready: 0,
        visual_offset: [0; 2],
        aligned_line: 0,
        paint_stacking: [0; 4],
    };
}
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct BoxRect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}
impl BoxRect {
    pub fn contains(self, x: i32, y: i32) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }
}

#[derive(Clone, Copy)]
pub struct Rule {
    selector: Span,
    declarations: Span,
    media: Media,
    subject_masks: [u64; 4],
    custom_properties: u64,
}
#[derive(Clone, Copy)]
struct Media {
    min_width: i32,
    max_width: i32,
    min_height: i32,
    max_height: i32,
}
impl Media {
    const ALL: Self = Self {
        min_width: 0,
        max_width: i32::MAX,
        min_height: 0,
        max_height: i32::MAX,
    };
    fn matches(self, width: i32, height: i32) -> bool {
        width >= self.min_width
            && width <= self.max_width
            && height >= self.min_height
            && height <= self.max_height
    }
}
impl Rule {
    pub const EMPTY: Self = Self {
        selector: Span { start: 0, len: 0 },
        declarations: Span { start: 0, len: 0 },
        media: Media::ALL,
        subject_masks: [0; 4],
        custom_properties: 0,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct Paint {
    pub rect: BoxRect,
    pub color: u32,
    pub text: Span,
    pub font: i32,
    pub node: u16,
    pub text_node: u16,
    pub image: bool,
    pub alpha: u8,
    pub radius: u16,
    pub stroke: u16,
    pub fixed: bool,
    pub order: u16,
    pub owner: u16,
}
impl Paint {
    pub const EMPTY: Self = Self {
        rect: BoxRect {
            x: 0,
            y: 0,
            w: 0,
            h: 0,
        },
        color: 0,
        text: Span { start: 0, len: 0 },
        font: 0,
        node: NONE,
        text_node: NONE,
        image: false,
        alpha: 255,
        radius: 0,
        stroke: 0,
        fixed: false,
        order: 0,
        owner: NONE,
    };
}

#[derive(Clone, Copy)]
pub struct Attribute {
    pub node: u16,
    pub name: Span,
    pub value: Span,
}
const PACKED_ATTRIBUTES: u32 = 1 << 31;
impl Attribute {
    pub const EMPTY: Self = Self {
        node: NONE,
        name: Span { start: 0, len: 0 },
        value: Span { start: 0, len: 0 },
    };
}

#[derive(Clone, Copy, Default)]
struct IntrinsicMeasure {
    available: i32,
    width: i32,
    height: i32,
    maximum: i32,
    w: i32,
    h: i32,
    display: u8,
    flags: u8,
}

/// Optional exact-key min/max/natural extents. No default arena allocation.
#[derive(Clone, Copy)]
pub struct IntrinsicCache {
    entries: [IntrinsicMeasure; 3],
}
impl IntrinsicCache {
    pub const EMPTY: Self = Self {
        entries: [IntrinsicMeasure {
            available: 0,
            width: 0,
            height: 0,
            maximum: 0,
            w: 0,
            h: 0,
            display: 0,
            flags: 0,
        }; 3],
    };
}

#[derive(Clone, Copy)]
pub struct FontFace {
    pub family: Span,
    pub sources: Span,
    pub ranges: Span,
    pub base: Span,
    pub weight: u16,
    pub weight_end: u16,
    media: Media,
}
impl FontFace {
    pub const EMPTY: Self = Self {
        family: Span { start: 0, len: 0 },
        sources: Span { start: 0, len: 0 },
        ranges: Span { start: 0, len: 0 },
        base: Span { start: 0, len: 0 },
        weight: 400,
        weight_end: 400,
        media: Media::ALL,
    };
    pub fn active(self, width: i32, height: i32) -> bool {
        self.media.matches(width, height)
    }
}
pub struct Engine<'a> {
    pub nodes: &'a mut [Node],
    pub rules: &'a mut [Rule],
    pub paints: &'a mut [Paint],
    pub strings: &'a mut [u8],
    pub attributes: &'a mut [Attribute],
    pub attribute_count: usize,
    intrinsic_cache: &'a mut [IntrinsicCache],
    pub intrinsic_cache_hits: usize,
    pub count: usize,
    pub rule_count: usize,
    pub font_faces: [FontFace; crate::font::web::DESCRIPTORS],
    pub font_face_count: usize,
    pub font_face_error: Option<crate::font::Error>,
    pub paint_count: usize,
    pub used: usize,
    pub height: i32,
    pub content_width: i32,
    pub scroll_x: i32,
    pub css_ignored: usize,
    pub external_omitted: usize,
    pub script_error: Option<js::Error>,
    scripting: bool,
    pub layout_error_node: u16,
    measuring: u8,
    layout_operations: usize,
    measured_bytes: usize,
    viewport_width: i32,
    viewport_height: i32,
    selector_exhausted: core::cell::Cell<bool>,
    work_check: Option<fn() -> bool>,
    work_interrupted: core::cell::Cell<bool>,
    scoped_properties: [core::cell::Cell<css::ScopedProperty>; 128],
    scoped_properties_active: bool,
    #[cfg(test)]
    scoped_properties_disabled: bool,
    fixed_paint: bool,
    paint_stacking: u128,
    context_stacking: u128,
    paint_owner: u16,
    stacking_depth: u8,
    deep_stacking: bool,
    root_font_fixed: u16,
    compute_order: u16,
    align_serial: u32,
    layout_stack: usize,
}
impl<'a> Engine<'a> {
    pub fn new(
        nodes: &'a mut [Node],
        rules: &'a mut [Rule],
        paints: &'a mut [Paint],
        strings: &'a mut [u8],
    ) -> Self {
        Self {
            nodes,
            rules,
            paints,
            strings,
            attributes: &mut [],
            attribute_count: 0,
            intrinsic_cache: &mut [],
            intrinsic_cache_hits: 0,
            count: 0,
            rule_count: 0,
            font_faces: [FontFace::EMPTY; crate::font::web::DESCRIPTORS],
            font_face_count: 0,
            font_face_error: None,
            paint_count: 0,
            used: 0,
            height: 0,
            content_width: 0,
            scroll_x: 0,
            css_ignored: 0,
            external_omitted: 0,
            script_error: None,
            scripting: false,
            layout_error_node: NONE,
            measuring: 0,
            layout_operations: 0,
            measured_bytes: 0,
            viewport_width: 1024,
            viewport_height: 768,
            selector_exhausted: core::cell::Cell::new(false),
            work_check: None,
            work_interrupted: core::cell::Cell::new(false),
            scoped_properties: [const { core::cell::Cell::new(css::ScopedProperty::EMPTY) }; 128],
            scoped_properties_active: false,
            #[cfg(test)]
            scoped_properties_disabled: false,
            fixed_paint: false,
            paint_stacking: 0,
            context_stacking: 0,
            paint_owner: 0,
            stacking_depth: 0,
            deep_stacking: false,
            root_font_fixed: 14 * 64,
            compute_order: 0,
            align_serial: 0,
            layout_stack: 0,
        }
    }
    /// Optional cooperative admission check for expensive document work.
    pub fn set_work_check(&mut self, check: Option<fn() -> bool>) {
        self.work_check = check;
    }
    fn check_work(&self) -> Result<(), Error> {
        if self.work_check.is_some_and(|check| !check()) {
            self.work_interrupted.set(true);
            Err(Error::Interrupted)
        } else {
            Ok(())
        }
    }

    /// CSS viewport dimensions, not scroll extent. Layout supplies the current width.
    pub fn set_viewport(&mut self, width: i32, height: i32) {
        self.viewport_width = width.clamp(16, 16384);
        self.viewport_height = height.clamp(16, 16384);
    }
    pub fn set_scroll_x(&mut self, offset: i32) {
        self.scroll_x = offset.clamp(0, (self.content_width - self.viewport_width).max(0));
    }
    pub fn with_attributes(mut self, attributes: &'a mut [Attribute]) -> Self {
        self.attributes = attributes;
        self
    }
    pub fn with_intrinsic_cache(mut self, cache: &'a mut [IntrinsicCache]) -> Self {
        self.set_intrinsic_cache(cache);
        self
    }
    pub fn set_intrinsic_cache(&mut self, cache: &'a mut [IntrinsicCache]) {
        self.intrinsic_cache = cache;
    }
    pub fn attribute(&self, node: u16, name: &str) -> Option<&str> {
        self.attribute_span(node, name).map(|span| self.text(span))
    }
    pub fn attribute_span(&self, node: u16, name: &str) -> Option<Span> {
        let n = self.nodes[node as usize];
        let attribute = self
            .attribute_records(node)
            .find(|a| self.text(a.name).eq_ignore_ascii_case(name));
        // These fields are also changed directly by the existing DOM mutation API.
        let span = match name {
            _ if name.eq_ignore_ascii_case("id") => Some(n.id),
            _ if name.eq_ignore_ascii_case("class") => Some(n.class),
            _ if name.eq_ignore_ascii_case("style") => Some(n.inline),
            _ if name.eq_ignore_ascii_case("href")
                && (self.text(n.tag) == "a" || attribute.is_some()) =>
            {
                Some(n.href)
            }
            _ if name.eq_ignore_ascii_case("src")
                && matches!(self.text(n.tag), "img" | "video" | "script" | "source") =>
            {
                Some(n.href)
            }
            _ => None,
        };
        if let Some(span) = span.filter(|s| s.len != 0 || attribute.is_some()) {
            return Some(span);
        }
        attribute.map(|a| a.value)
    }
    fn attribute_records(&self, node: u16) -> impl Iterator<Item = Attribute> + '_ {
        let span = self.nodes[node as usize].attributes;
        let packed = span.start & PACKED_ATTRIBUTES != 0;
        let arena = if packed { Span::default() } else { span };
        let mut cursor = (span.start & !PACKED_ATTRIBUTES) as usize;
        let end = if packed {
            cursor + span.len as usize
        } else {
            cursor
        };
        self.attributes[arena.start as usize..(arena.start + arena.len) as usize]
            .iter()
            .copied()
            .chain(core::iter::from_fn(move || {
                self.next_packed_attribute(node, &mut cursor, end)
            }))
    }
    fn next_packed_attribute(
        &self,
        node: u16,
        cursor: &mut usize,
        end: usize,
    ) -> Option<Attribute> {
        if *cursor == end {
            return None;
        }
        let header = &self.strings[*cursor..*cursor + 8];
        let name_len = u32::from_le_bytes(header[..4].try_into().expect("stored attribute header"));
        let value_len =
            u32::from_le_bytes(header[4..].try_into().expect("stored attribute header"));
        let name = Span {
            start: (*cursor + 8) as u32,
            len: name_len,
        };
        let value = Span {
            start: name.start + name.len,
            len: value_len,
        };
        *cursor = (value.start + value.len) as usize;
        Some(Attribute { node, name, value })
    }
    fn materialize_attributes(&mut self, node: u16) -> Result<(), Error> {
        let span = self.nodes[node as usize].attributes;
        if span.start & PACKED_ATTRIBUTES == 0 {
            return Ok(());
        }
        let count = self.attribute_records(node).count();
        if count > self.attributes.len() - self.attribute_count {
            return Err(Error::Attributes);
        }
        let start = self.attribute_count;
        let mut cursor = (span.start & !PACKED_ATTRIBUTES) as usize;
        let end = cursor + span.len as usize;
        while let Some(attribute) = self.next_packed_attribute(node, &mut cursor, end) {
            self.attributes[self.attribute_count] = attribute;
            self.attribute_count += 1;
        }
        self.nodes[node as usize].attributes = Span {
            start: start as u32,
            len: count as u32,
        };
        Ok(())
    }
    pub fn set_attribute(&mut self, node: u16, name: &str, value: &str) -> Result<(), Error> {
        if node as usize >= self.count
            || name.is_empty()
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return Err(Error::Html);
        }
        self.materialize_attributes(node)?;
        let old = self.nodes[node as usize].attributes;
        let existing = (old.start as usize..(old.start + old.len) as usize).find(|&i| {
            self.text(self.attributes[i].name)
                .eq_ignore_ascii_case(name)
        });
        let builtin = ["id", "class", "style", "href", "src"]
            .iter()
            .any(|v| name.eq_ignore_ascii_case(v));
        if self.attributes.is_empty() && !builtin {
            return Err(Error::Attributes);
        }
        if !self.attributes.is_empty()
            && existing.is_none()
            && self.attribute_count + old.len as usize + 1 > self.attributes.len()
        {
            return Err(Error::Attributes);
        }
        let value = self.store(value.as_bytes())?;
        if let Some(i) = existing {
            self.attributes[i].value = value;
        } else if !self.attributes.is_empty() {
            let name = self.store(name.as_bytes())?;
            self.strings[name.start as usize..(name.start + name.len) as usize]
                .make_ascii_lowercase();
            let start = self.attribute_count;
            for i in 0..old.len as usize {
                self.attributes[start + i] = self.attributes[old.start as usize + i];
            }
            self.attributes[start + old.len as usize] = Attribute { node, name, value };
            self.attribute_count += old.len as usize + 1;
            self.nodes[node as usize].attributes = Span {
                start: start as u32,
                len: old.len + 1,
            };
        }
        let n = &mut self.nodes[node as usize];
        if name.eq_ignore_ascii_case("id") {
            n.id = value;
        } else if name.eq_ignore_ascii_case("class") {
            n.class = value;
        } else if name.eq_ignore_ascii_case("style") {
            n.inline = value;
        } else if name.eq_ignore_ascii_case("href") || name.eq_ignore_ascii_case("src") {
            n.href = value;
        }
        Ok(())
    }
    pub fn remove_attribute(&mut self, node: u16, name: &str) -> Result<(), Error> {
        if node as usize >= self.count {
            return Err(Error::Html);
        }
        self.materialize_attributes(node)?;
        let old = self.nodes[node as usize].attributes;
        if let Some(index) = (0..old.len as usize).find(|&i| {
            self.text(self.attributes[old.start as usize + i].name)
                .eq_ignore_ascii_case(name)
        }) {
            for i in index..old.len as usize - 1 {
                self.attributes[old.start as usize + i] =
                    self.attributes[old.start as usize + i + 1];
            }
            self.nodes[node as usize].attributes.len -= 1;
        }
        let n = &mut self.nodes[node as usize];
        if name.eq_ignore_ascii_case("id") {
            n.id = Span::default();
        }
        if name.eq_ignore_ascii_case("class") {
            n.class = Span::default();
        }
        if name.eq_ignore_ascii_case("style") {
            n.inline = Span::default();
        }
        if name.eq_ignore_ascii_case("href") || name.eq_ignore_ascii_case("src") {
            n.href = Span::default();
        }
        Ok(())
    }
    pub fn text(&self, s: Span) -> &str {
        core::str::from_utf8(&self.strings[s.start as usize..(s.start + s.len) as usize])
            .expect("engine stores UTF-8")
    }
    pub fn store(&mut self, bytes: &[u8]) -> Result<Span, Error> {
        let text = core::str::from_utf8(bytes).map_err(|_| Error::Encoding)?;
        if self.used + bytes.len() > self.strings.len() {
            return Err(Error::Strings);
        }
        let s = Span {
            start: self.used as u32,
            len: bytes.len() as u32,
        };
        for character in text.chars() {
            if character.is_control() && !character.is_ascii_whitespace() {
                self.strings[self.used] = b'?';
                self.used += 1;
            } else {
                self.used += character.encode_utf8(&mut self.strings[self.used..]).len();
            }
        }
        let s = Span {
            len: (self.used - s.start as usize) as u32,
            ..s
        };
        Ok(s)
    }
    /// Executable source must not use the display text's control-character replacement.
    pub fn store_script(&mut self, bytes: &[u8]) -> Result<Span, Error> {
        core::str::from_utf8(bytes).map_err(|_| Error::Encoding)?;
        if bytes.len() > self.strings.len() - self.used {
            return Err(Error::Strings);
        }
        let source = Span {
            start: self.used as u32,
            len: bytes.len() as u32,
        };
        self.strings[self.used..self.used + bytes.len()].copy_from_slice(bytes);
        self.used += bytes.len();
        Ok(source)
    }
    pub fn element(&mut self, tag: Span) -> Result<u16, Error> {
        if self.count == self.nodes.len() {
            return Err(Error::Nodes);
        }
        let id = self.count as u16;
        self.nodes[self.count] = Node { tag, ..Node::EMPTY };
        self.count += 1;
        Ok(id)
    }
    pub fn append(&mut self, parent: u16, child: u16) -> Result<(), Error> {
        if parent as usize >= self.count || child as usize >= self.count || child == 0 {
            return Err(Error::Html);
        }
        let mut ancestor = parent;
        for _ in 0..self.count {
            if ancestor == child {
                return Err(Error::Html);
            }
            if ancestor == NONE {
                break;
            }
            ancestor = self.nodes[ancestor as usize].parent;
        }
        if self.nodes[child as usize].parent != NONE {
            return Err(Error::Html);
        }
        self.nodes[child as usize].parent = parent;
        let first = self.nodes[parent as usize].first;
        if first == NONE {
            self.nodes[parent as usize].first = child;
        } else {
            let mut n = first;
            while self.nodes[n as usize].next != NONE {
                n = self.nodes[n as usize].next;
            }
            self.nodes[n as usize].next = child;
        }
        Ok(())
    }
    pub fn set_text(&mut self, node: u16, text: Span) -> Result<(), Error> {
        if node as usize >= self.count {
            return Err(Error::Html);
        }
        let first = self.nodes[node as usize].first;
        if first != NONE
            && self.nodes[first as usize].tag.len == 0
            && self.nodes[first as usize].next == NONE
        {
            self.nodes[first as usize].text = text;
            return Ok(());
        }
        let child = self.element(Span::default())?;
        self.nodes[child as usize].text = text;
        let mut old = self.nodes[node as usize].first;
        while old != NONE {
            let next = self.nodes[old as usize].next;
            self.nodes[old as usize].parent = NONE;
            self.nodes[old as usize].next = NONE;
            old = next;
        }
        self.nodes[node as usize].first = NONE;
        self.append(node, child)
    }
    pub fn connected(&self, id: u16) -> bool {
        let mut n = id;
        for _ in 0..self.count {
            if n == 0 {
                return true;
            }
            if n == NONE {
                return false;
            }
            n = self.nodes[n as usize].parent;
        }
        false
    }
    pub fn find_id(&self, name: &str) -> Option<u16> {
        (1..self.count)
            .find(|&i| self.text(self.nodes[i].id) == name && self.connected(i as u16))
            .map(|i| i as u16)
    }
    pub fn hit(&self, x: i32, y: i32) -> Option<u16> {
        self.hit_scrolled(x, y, 0)
    }
    pub fn hit_scrolled(&self, x: i32, y: i32, scroll: i32) -> Option<u16> {
        self.paints[..self.paint_count]
            .iter()
            .rev()
            .filter(|p| {
                p.node != NONE
                    && p.rect
                        .contains(if p.fixed { x } else { x.saturating_add(self.scroll_x) },
                            if p.fixed { y } else { y.saturating_add(scroll) })
                    && self
                        .paint_clip(p, scroll)
                        .is_none_or(|clip| clip.contains(x, y))
            })
            .find_map(|p| {
                if !p.image {
                    return Some(p.node);
                }
                let mut node = p.node;
                for _ in 0..32 {
                    if node == NONE {
                        return None;
                    }
                    let n = self.nodes[node as usize];
                    if self.text(n.tag) == "a"
                        || self.text(n.tag) == "button"
                        || n.handler.len > 0
                        || n.callback != NONE
                    {
                        return Some(node);
                    }
                    node = n.parent;
                }
                None
            })
    }
}
