use super::*;

pub trait TextMetrics {
    /// Advance in 1/64 CSS pixel. None selects the unchanged bitmap fallback.
    fn advance(
        &self,
        family: &str,
        weight: u16,
        size: u16,
        character: char,
    ) -> Result<Option<i32>, crate::font::Error>;
    fn height(
        &self,
        family: &str,
        weight: u16,
        size: u16,
    ) -> Result<Option<i32>, crate::font::Error>;
    fn advance_fixed(
        &self,
        family: &str,
        weight: u16,
        size: u16,
        character: char,
    ) -> Result<Option<i32>, crate::font::Error> {
        if size % 64 != 0 {
            return Err(crate::font::Error::Features);
        }
        self.advance(family, weight, size / 64, character)
    }
    fn height_fixed(
        &self,
        family: &str,
        weight: u16,
        size: u16,
    ) -> Result<Option<i32>, crate::font::Error> {
        if size % 64 != 0 {
            return Err(crate::font::Error::Features);
        }
        self.height(family, weight, size / 64)
    }
}
#[derive(Clone, Copy)]
pub struct Metrics<'a> {
    pub advance: fn(u16) -> i32,
    pub height: fn(u16) -> i32,
    pub fonts: Option<&'a dyn TextMetrics>,
}
impl Metrics<'_> {
    pub const fn fixed(advance: fn(u16) -> i32, height: fn(u16) -> i32) -> Self {
        Self {
            advance,
            height,
            fonts: None,
        }
    }
    pub fn scalar(self, style: Style, family: &str, character: char) -> Result<i32, Error> {
        let advance = match self.fonts {
            Some(fonts) => fonts
                .advance_fixed(
                    family,
                    style.font_weight,
                    style.font_size_fixed(),
                    character,
                )
                .map_err(Error::Font)?,
            None => None,
        }
        .unwrap_or_else(|| (self.advance)(style.font as u16) * 64);
        Ok((advance + style.letter_spacing.fixed_size(style.font_size_fixed())).max(0))
    }
    pub fn line_height(self, style: Style, family: &str) -> Result<i32, Error> {
        let normal = match self.fonts {
            Some(fonts) => fonts
                .height_fixed(family, style.font_weight, style.font_size_fixed())
                .map_err(Error::Font)?,
            None => None,
        }
        .unwrap_or_else(|| (self.height)(style.font as u16));
        Ok(style
            .line_height
            .pixels_fixed(style.font_size_fixed(), normal)
            .max(0))
    }
    pub fn width(self, style: Style, family: &str, text: &str) -> Result<i32, Error> {
        let mut width = 0i64;
        for character in text.chars() {
            width += i64::from(self.scalar(style, family, character)?);
        }
        if width > 64 * 1_000_000 {
            return Err(Error::LayoutSize);
        }
        Ok(((width + 32) / 64) as i32)
    }
}
#[derive(Clone, Copy)]
pub(super) struct Flow {
    pub(super) x: i32,
    pub(super) y: i32,
    pub(super) left: i32,
    pub(super) right: i32,
    pub(super) line: i32,
    pub(super) space: bool,
    pub(super) used_right: i32,
    pub(super) align: u8,
    pub(super) paint_start: usize,
}
impl Flow {
    pub(super) fn newline(&mut self) {
        self.y += self.line;
        self.x = self.left;
        self.line = 0;
        self.space = false;
    }
}
impl Engine<'_> {
    pub(super) fn align_line(&mut self, flow: &mut Flow) {
        if self.measuring != 0 || flow.align == 0 || flow.line == 0 {
            return;
        }
        let free = flow.right - flow.x;
        let offset = if flow.align == 1 { free / 2 } else { free };
        self.align_serial += 1;
        for i in flow.paint_start..self.paint_count {
            if self.paints[i].rect.y < flow.y || self.paints[i].rect.y >= flow.y + flow.line {
                continue;
            }
            self.paints[i].rect.x += offset;
            let mut owner = self.paints[i].owner;
            while owner != NONE {
                let n = &mut self.nodes[owner as usize];
                if n.style.display != 1 {
                    break;
                }
                if n.bounds.y == flow.y && n.aligned_line != self.align_serial {
                    n.bounds.x += offset;
                    n.aligned_line = self.align_serial;
                }
                owner = n.parent;
            }
        }
        flow.paint_start = self.paint_count;
    }
    pub(super) fn newline(&mut self, flow: &mut Flow) {
        self.align_line(flow);
        flow.newline();
        flow.paint_start = self.paint_count;
    }
    pub fn layout_work(&self) -> (usize, usize) {
        (self.layout_operations, self.measured_bytes)
    }
    pub(super) fn layout_step(&mut self) -> Result<(), Error> {
        self.layout_operations += 1;
        if self.layout_operations > 20_000 {
            return Err(Error::LayoutOperations);
        }
        Ok(())
    }
    pub(super) fn paint(&mut self, mut p: Paint) -> Result<usize, Error> {
        if self.measuring != 0
            || self.nodes[self.paint_owner as usize].style.visibility != 0
            || p.color == super::css::TRANSPARENT_COLOR && p.text.len == 0
        {
            return Ok(0);
        }
        if p.color == super::css::TRANSPARENT_COLOR {
            p.alpha = 0;
        }
        if self.paint_count == self.paints.len() {
            return Err(Error::Paint);
        }
        let i = self.paint_count;
        p.fixed = self.fixed_paint;
        if p.owner == NONE {
            p.owner = self.paint_owner;
        }
        self.nodes[p.owner as usize].paint_stacking = [
            (self.paint_stacking >> 96) as u32,
            (self.paint_stacking >> 64) as u32,
            (self.paint_stacking >> 32) as u32,
            self.paint_stacking as u32,
        ];
        p.order = i as u16;
        self.paints[i] = p;
        self.paint_count += 1;
        Ok(i)
    }
    pub(super) fn paint_border(
        &mut self,
        rect: BoxRect,
        style: &Style,
        node: u16,
    ) -> Result<(), Error> {
        let border = style.border.min(64);
        if border <= 0 {
            return Ok(());
        }
        if style.border_radius > 0 {
            self.paint(Paint {
                rect,
                color: style.border_color,
                node,
                radius: style.border_radius,
                stroke: u16::try_from(border).map_err(|_| Error::LayoutSize)?,
                ..Paint::EMPTY
            })?;
        } else {
            for edge in [
                BoxRect { h: border, ..rect },
                BoxRect {
                    y: rect.y + rect.h - border,
                    h: border,
                    ..rect
                },
                BoxRect { w: border, ..rect },
                BoxRect {
                    x: rect.x + rect.w - border,
                    w: border,
                    ..rect
                },
            ] {
                self.paint(Paint {
                    rect: edge,
                    color: style.border_color,
                    node,
                    ..Paint::EMPTY
                })?;
            }
        }
        Ok(())
    }
    pub fn layout(&mut self, width: i32, metrics: Metrics) -> Result<(), Error> {
        self.paint_count = 0;
        self.layout_operations = 0;
        self.measured_bytes = 0;
        self.measuring = 0;
        self.fixed_paint = false;
        self.paint_stacking = 0;
        self.context_stacking = 0;
        self.stacking_depth = 0;
        self.deep_stacking = false;
        self.align_serial = 0;
        self.layout_stack = 0;
        self.layout_error_node = NONE;
        self.intrinsic_cache_hits = 0;
        if !self.intrinsic_cache.is_empty() && self.intrinsic_cache.len() < self.count {
            return Err(Error::IntrinsicCache);
        }
        for cache in self.intrinsic_cache.iter_mut().take(self.count) {
            *cache = IntrinsicCache::EMPTY;
        }
        for node in self.nodes.iter_mut().take(self.count) {
            node.bounds_ready = 0;
            node.visual_offset = [0; 2];
        }
        self.viewport_width = width.clamp(16, 16384);
        self.compute();
        if self.selector_exhausted.get() {
            return Err(Error::SelectorOperations);
        }
        let mut flow = Flow {
            x: 0,
            y: 0,
            left: 0,
            right: width.clamp(16, 16384),
            line: 0,
            space: false,
            used_right: 0,
            align: 0,
            paint_start: 0,
        };
        let result = self.layout_node(0, &mut flow, metrics, NONE, 0);
        self.height = (flow.y + flow.line).min(1_000_000);
        for node in self.nodes.iter_mut().take(self.count) {
            node.bounds_ready &= 3;
        }
        for id in 0..self.count {
            if self.nodes[id].style.position < 2 || self.nodes[id].style.display == 5 {
                continue;
            }
            let mut ancestor = id as u16;
            for _ in 0..32 {
                if ancestor == NONE {
                    break;
                }
                let n = &mut self.nodes[ancestor as usize];
                n.bounds_ready |= 4;
                ancestor = n.parent;
            }
        }
        let result = match result {
            Ok(()) => self.layout_positioned_tree(
                0,
                BoxRect {
                    x: 0,
                    y: 0,
                    w: self.viewport_width,
                    h: self.viewport_height,
                },
                None,
                metrics,
                0,
            ),
            Err(error) => Err(error),
        };
        let result = result.and_then(|()| {
            if let Some(id) = self.scrolling_overflow() {
                self.layout_error_node = id;
                Err(Error::OverflowSizing)
            } else {
                Ok(())
            }
        });
        let nodes = &*self.nodes;
        let strings = &*self.strings;
        let deep = self.deep_stacking;
        self.paints[..self.paint_count].sort_unstable_by(|a, b| {
            nodes[a.owner as usize]
                .paint_stacking
                .cmp(&nodes[b.owner as usize].paint_stacking)
                .then_with(|| {
                    if deep {
                        super::position::compare_deep_paints(nodes, strings, a, b)
                    } else {
                        a.order.cmp(&b.order)
                    }
                })
        });
        self.height = self.paints[..self.paint_count]
            .iter()
            .filter(|p| !p.fixed)
            .filter_map(|p| self.paint_bottom(p))
            .max()
            .unwrap_or(0)
            .max(self.height)
            .min(1_000_000);
        self.content_width = self.horizontal_extent();
        self.set_scroll_x(self.scroll_x);
        result
    }
    pub(super) fn layout_node_contents(
        &mut self,
        id: u16,
        flow: &mut Flow,
        m: Metrics,
        interactive: u16,
        depth: usize,
    ) -> Result<(), Error> {
        self.layout_step()?;
        if depth >= 32 {
            return Err(Error::Depth);
        }
        let s = self.nodes[id as usize].style;
        let tag = self.nodes[id as usize].tag;
        let text = self.nodes[id as usize].text;
        let first = self.nodes[id as usize].first;
        if s.display == 0 {
            return Ok(());
        }
        let interactive = if self.nodes[id as usize].href.len > 0
            || self.nodes[id as usize].handler.len > 0
            || self.nodes[id as usize].callback != NONE
            || self.text(tag) == "button"
        {
            id
        } else {
            self.contents_interactive(id, interactive)?
        };
        if s.display == 5 {
            self.nodes[id as usize].bounds = BoxRect::default();
            if !matches!(self.text(tag), "img" | "svg" | "video") {
                let mut child = first;
                while child != NONE {
                    self.layout_node(child, flow, m, interactive, depth + 1)?;
                    child = self.nodes[child as usize].next;
                }
            }
            return Ok(());
        }
        let image = matches!(self.text(tag), "img" | "svg");
        if self.measuring != 0 && matches!(s.display, 2..=4) && !image && self.text(tag) != "video"
        {
            if let (Some(w), Some(h)) = (s.width, s.height) {
                // Definite border-box extents do not depend on the children's formatting.
                // The final non-measuring pass still lays out and validates those children.
                if flow.line > 0 {
                    self.newline(flow);
                }
                let border = s.border.min(64);
                let x = flow.left + s.margin[3];
                let y = flow.y + s.margin[0];
                let width = if s.display == 2 {
                    w.min((flow.right - x - s.margin[1]).max(1))
                        .max(if w == 0 { 0 } else { 1 })
                } else {
                    w.max(2 * border + s.padding[1] + s.padding[3])
                };
                let height = h
                    .min(s.max_height.unwrap_or(1_000_000))
                    .max(s.min_height.unwrap_or(0))
                    .max(2 * border + s.padding[0] + s.padding[2]);
                self.nodes[id as usize].bounds = BoxRect {
                    x,
                    y,
                    w: width,
                    h: height,
                };
                flow.used_right = flow.used_right.max(x + width);
                flow.y = y + height + s.margin[2];
                flow.x = flow.left;
                flow.line = 0;
                flow.space = false;
                return Ok(());
            }
        }
        if s.display == 3 && !image {
            return self.layout_flex(id, flow, m, interactive, depth);
        }
        if s.display == 4 && !image {
            return self.layout_grid(id, flow, m, interactive, depth);
        }
        if self.text(tag) == "video" || image {
            let block = !image || matches!(s.display, 2..=4);
            if block && flow.line > 0 {
                self.newline(flow);
            }
            let natural = self.nodes[id as usize].image.natural;
            let natural_width = if natural[0] > 0 {
                natural[0] as i32
            } else {
                300
            };
            let natural_height = if natural[1] > 0 {
                natural[1] as i32
            } else {
                150
            };
            let mut width = s
                .width
                .unwrap_or_else(|| {
                    if image && s.height.is_some() && natural[0] > 0 && natural[1] > 0 {
                        (s.height.unwrap() as i64 * natural_width as i64 / natural_height as i64)
                            .clamp(1, 16384) as i32
                    } else if image {
                        natural_width
                    } else {
                        320
                    }
                })
                .clamp(
                    1,
                    if image {
                        16384
                    } else {
                        (flow.right - flow.left).max(1)
                    },
                );
            let mut height = s
                .height
                .unwrap_or_else(|| {
                    if image {
                        (width as i64 * natural_height as i64 / natural_width as i64)
                            .clamp(1, 16384) as i32
                    } else {
                        240
                    }
                })
                .clamp(1, 16384);
            if image {
                if let Some(maximum) = s.max_width {
                    if width > maximum.max(1) {
                        if s.height.is_none() {
                            height = (i64::from(height) * i64::from(maximum.max(1))
                                / i64::from(width))
                            .max(1) as i32;
                        }
                        width = maximum.max(1);
                    }
                }
                if let Some(maximum) = s.max_height {
                    if height > maximum.max(1) {
                        if s.width.is_none() {
                            width = (i64::from(width) * i64::from(maximum.max(1))
                                / i64::from(height))
                            .max(1) as i32;
                        }
                        height = maximum.max(1);
                    }
                }
            }
            if !block && flow.x > flow.left && flow.x + width > flow.right {
                flow.newline();
            }
            if !block && flow.space && flow.x > flow.left {
                flow.x += (m.scalar(s, self.text(s.font_family), ' ')? + 32) / 64;
            }
            let rect = BoxRect {
                x: if block { flow.left } else { flow.x } + s.margin[3],
                y: flow.y + s.margin[0],
                w: width,
                h: height,
            };
            self.nodes[id as usize].bounds = rect;
            if image {
                if let Some(color) = s.background {
                    self.paint(Paint {
                        rect,
                        color,
                        node: id,
                        alpha: s.background_alpha.unwrap_or(255),
                        radius: s.border_radius,
                        ..Paint::EMPTY
                    })?;
                }
            }
            self.paint(Paint {
                rect,
                color: s.background.unwrap_or(0),
                node: id,
                image,
                alpha: if image {
                    255
                } else {
                    s.background_alpha.unwrap_or(255)
                },
                radius: s.border_radius,
                ..Paint::EMPTY
            })?;
            if block {
                flow.y = rect.y + rect.h + s.margin[2];
                flow.x = flow.left;
                flow.line = 0;
            } else {
                flow.x = rect.x + rect.w + s.margin[1];
                flow.used_right = flow.used_right.max(flow.x);
                flow.line = flow.line.max(rect.h + s.margin[0] + s.margin[2]);
            }
            flow.space = false;
            return Ok(());
        }
        if tag.len == 0 {
            self.layout_text(id, text, flow, m, interactive)?;
            return Ok(());
        }
        if self.text(tag) == "br" {
            flow.line = flow.line.max(m.line_height(s, self.text(s.font_family))?);
            self.newline(flow);
            return Ok(());
        }
        let block = s.display == 2;
        let atomic = s.display == 6;
        if !block
            && !atomic
            && s.border == 0
            && s.padding == [0; 4]
            && s.margin == [0; 4]
            && s.width.is_none()
            && s.height.is_none()
            && s.background.is_none()
            && s.position == 0
        {
            let start_x = flow.x;
            let start_y = flow.y;
            let mut child = first;
            while child != NONE {
                self.layout_node(child, flow, m, interactive, depth + 1)?;
                child = self.nodes[child as usize].next;
            }
            self.nodes[id as usize].bounds = BoxRect {
                x: if flow.y == start_y {
                    start_x
                } else {
                    flow.left
                },
                y: start_y,
                w: if self.measuring == 1 || self.measuring == 2 {
                    flow.used_right - start_x
                } else if flow.y == start_y {
                    flow.x - start_x
                } else {
                    flow.right - flow.left
                },
                h: flow.y + flow.line - start_y,
            };
            return Ok(());
        }
        if block && flow.line > 0 {
            self.newline(flow);
        }
        let atomic_width = if atomic {
            let available = (flow.right - flow.left - s.margin[1] - s.margin[3]).max(1);
            let width = if let Some(width) = s.width {
                width
            } else if self.measuring == 0 || self.measuring == 3 {
                self.inline_block_width(id, available, m, depth)?
            } else {
                available
            };
            Some(width.min(s.max_width.unwrap_or(1_000_000)).max(0))
        } else {
            None
        };
        if let Some(width) = atomic_width {
            let space = if flow.space && flow.x > flow.left {
                (m.scalar(s, self.text(s.font_family), ' ')? + 32) / 64
            } else {
                0
            };
            if flow.x > flow.left && flow.x + space + s.margin[3] + width + s.margin[1] > flow.right
            {
                self.newline(flow);
            }
        }
        if !block && flow.space && flow.x > flow.left {
            flow.x += (m.scalar(s, self.text(s.font_family), ' ')? + 32) / 64;
            flow.space = false;
        }
        let start_x = if block { flow.left } else { flow.x };
        let mut x = start_x + s.margin[3];
        let y = flow.y + s.margin[0];
        let border = s.border.min(64);
        let natural = (flow.right - x - s.margin[1]).max(1);
        let width = atomic_width.unwrap_or_else(|| {
            s.width
                .unwrap_or(natural)
                .min(natural)
                .max(if s.width == Some(0) { 0 } else { 1 })
        });
        let outer_width = if atomic { width } else { width.min(natural) };
        if block && s.flex.margin_auto & 8 != 0 {
            x += (natural - outer_width).max(0) / if s.flex.margin_auto & 2 != 0 { 2 } else { 1 };
        }
        let content_left = x + border + s.padding[3];
        let content_right = (x + outer_width - border - s.padding[1]).max(content_left + 1);
        if self.measuring == 0 {
            self.nodes[id as usize].bounds = BoxRect {
                x,
                y,
                w: outer_width,
                h: s.height
                    .unwrap_or(0)
                    .max(border * 2 + s.padding[0] + s.padding[2]),
            };
            self.nodes[id as usize].bounds_ready |= 1 | u8::from(s.height.is_some()) << 1;
        }
        let bg = if let Some(color) = s
            .background
            .filter(|_| self.measuring == 0 && s.visibility == 0)
        {
            Some(self.paint(Paint {
                rect: BoxRect {
                    x,
                    y,
                    w: outer_width,
                    h: 0,
                },
                color,
                node: interactive,
                alpha: s.background_alpha.unwrap_or(255),
                radius: s.border_radius,
                owner: id,
                ..Paint::EMPTY
            })?)
        } else {
            None
        };
        let mut inside = Flow {
            x: content_left,
            y: y + border + s.padding[0],
            left: content_left,
            right: content_right,
            line: 0,
            space: flow.space,
            used_right: content_left,
            align: s.text_align,
            paint_start: self.paint_count,
        };
        let mut child = first;
        while child != NONE {
            self.layout_node(child, &mut inside, m, interactive, depth + 1)?;
            child = self.nodes[child as usize].next;
        }
        let s = self.nodes[id as usize].style;
        if block || atomic {
            self.align_line(&mut inside);
        }
        let height = s
            .height
            .unwrap_or(inside.y + inside.line - y + border + s.padding[2])
            .min(s.max_height.unwrap_or(1_000_000))
            .max(s.min_height.unwrap_or(0))
            .max(border * 2 + s.padding[0] + s.padding[2]);
        let used_width = if (self.measuring == 1 || self.measuring == 2) && s.width.is_none() {
            (inside.used_right - x + border + s.padding[1]).max(1)
        } else if block || atomic || s.width.is_some() {
            outer_width
        } else {
            (inside.x - x + border + s.padding[1])
                .max(1)
                .min(outer_width)
        };
        let rect = BoxRect {
            x,
            y,
            w: used_width,
            h: height,
        };
        self.nodes[id as usize].bounds = rect;
        flow.used_right = flow.used_right.max(x + used_width);
        if let Some(bg) = bg {
            self.paints[bg].rect = rect;
        }
        self.paint_border(rect, &s, interactive)?;
        if block {
            flow.x = flow.left;
            flow.y = y + height + s.margin[2];
            flow.line = 0;
            flow.space = false;
        } else {
            flow.x = x + used_width + s.margin[1];
            flow.line = flow.line.max(height + s.margin[0] + s.margin[2]);
            flow.space = if atomic { false } else { inside.space };
        }
        Ok(())
    }
    #[inline(never)]
    fn inline_block_width(
        &mut self,
        id: u16,
        available: i32,
        metrics: Metrics,
        depth: usize,
    ) -> Result<i32, Error> {
        let old = self.nodes[id as usize].style;
        self.nodes[id as usize].style.display = 2;
        self.nodes[id as usize].style.margin = [0; 4];
        let maximum = self.flex_measure(id, 16_384, 1, metrics, depth + 1);
        self.nodes[id as usize].style = old;
        let maximum = maximum?.w;
        if maximum <= available {
            return Ok(maximum);
        }
        self.nodes[id as usize].style.display = 2;
        self.nodes[id as usize].style.margin = [0; 4];
        let minimum = self.flex_measure(id, 1, 2, metrics, depth + 1);
        self.nodes[id as usize].style = old;
        Ok(maximum.min(available.max(minimum?.w)))
    }
    fn layout_text(
        &mut self,
        id: u16,
        span: Span,
        flow: &mut Flow,
        m: Metrics,
        interactive: u16,
    ) -> Result<(), Error> {
        if self.measuring != 0 {
            self.measured_bytes += span.len as usize;
            if self.measured_bytes > 4 * STRINGS {
                return Err(Error::LayoutMeasurements);
            }
        }
        let style = self.nodes[id as usize].style;
        let font = style.font as u16;
        let family = self.text(style.font_family);
        let advance = (m.scalar(style, family, ' ')? + 32) / 64;
        let height = m.line_height(style, family)?;
        let mut ancestor = self.nodes[id as usize].parent;
        let mut pre = false;
        while ancestor != NONE {
            if self.text(self.nodes[ancestor as usize].tag) == "pre" {
                pre = true;
                break;
            }
            ancestor = self.nodes[ancestor as usize].parent;
        }
        let mut at = 0usize;
        while at < span.len as usize {
            let b = self.strings[span.start as usize + at];
            if b.is_ascii_whitespace() {
                if pre {
                    flow.line = flow.line.max(height);
                    if b == b'\n' {
                        self.newline(flow);
                    } else if b != b'\r' {
                        flow.x += advance * if b == b'\t' { 4 } else { 1 };
                        if flow.x >= flow.right {
                            self.newline(flow);
                        }
                    }
                    at += 1;
                    continue;
                }
                flow.space = flow.x > flow.left;
                at += 1;
                continue;
            }
            let start = at;
            while at < span.len as usize
                && !self.strings[span.start as usize + at].is_ascii_whitespace()
            {
                at += 1;
            }
            let mut start = start;
            let word_width = m.width(
                style,
                self.text(style.font_family),
                self.text(Span {
                    start: span.start + start as u32,
                    len: (at - start) as u32,
                }),
            )?;
            let gap = if flow.space { advance } else { 0 };
            if style.white_space == 0
                && flow.x > flow.left
                && flow.x + gap + word_width > flow.right
                && (self.measuring != 2 || flow.space)
            {
                self.newline(flow);
            }
            if flow.space {
                flow.x += advance;
                flow.space = false;
            }
            while start < at {
                let remaining = self.text(Span {
                    start: span.start + start as u32,
                    len: (at - start) as u32,
                });
                let mut count = 0;
                let mut width = 0i64;
                for (offset, character) in remaining.char_indices() {
                    let next = width
                        + i64::from(m.scalar(style, self.text(style.font_family), character)?);
                    if self.measuring != 2
                        && style.white_space == 0
                        && count != 0
                        && (next + 32) / 64 > i64::from((flow.right - flow.x).max(0))
                    {
                        break;
                    }
                    width = next;
                    count = offset + character.len_utf8();
                }
                let text = Span {
                    start: span.start + start as u32,
                    len: count as u32,
                };
                let rect = BoxRect {
                    x: flow.x,
                    y: flow.y,
                    w: ((width + 32) / 64) as i32,
                    h: height,
                };
                let paint = Paint {
                    rect,
                    color: self.nodes[id as usize].style.color,
                    text,
                    font: font as i32,
                    node: interactive,
                    text_node: id,
                    owner: id,
                    ..Paint::EMPTY
                };
                let mut merged = false;
                if self.measuring == 0 && self.paint_count > 0 {
                    let previous = self.paints[self.paint_count - 1];
                    let end = previous.text.start + previous.text.len;
                    let gap = rect.x - previous.rect.x - previous.rect.w;
                    let separator = text.start.checked_sub(end);
                    // Only contiguous source runs with an actual single space can share a paint.
                    if previous.font == paint.font
                        && self.nodes[previous.text_node as usize].style.font_family
                            == style.font_family
                        && self.nodes[previous.text_node as usize].style.font_delta
                            == style.font_delta
                        && self.nodes[previous.text_node as usize].style.font_weight
                            == style.font_weight
                        && self.nodes[previous.text_node as usize].style.letter_spacing
                            == style.letter_spacing
                        && previous.color == paint.color
                        && previous.node == paint.node
                        && previous.owner == paint.owner
                        && previous.rect.y == rect.y
                        && previous.rect.h == rect.h
                        && previous.text.len > 0
                        && ((gap == 0 && separator == Some(0))
                            || (gap == advance
                                && separator == Some(1)
                                && self.strings[end as usize] == b' '))
                    {
                        let previous = &mut self.paints[self.paint_count - 1];
                        previous.text.len = text.start + text.len - previous.text.start;
                        previous.rect.w = rect.x + rect.w - previous.rect.x;
                        merged = true;
                    }
                }
                if !merged {
                    self.paint(paint)?;
                }
                flow.x += rect.w;
                flow.used_right = flow.used_right.max(flow.x);
                flow.line = flow.line.max(height);
                start += count;
                if start < at {
                    self.newline(flow);
                }
            }
        }
        Ok(())
    }
}
