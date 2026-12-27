use super::layout::Flow;
use super::*;

impl Engine<'_> {
    fn auto_column(&mut self, id: u16) -> Result<bool, Error> {
        let s = self.nodes[id as usize].style;
        if self.measuring == 1
            || self.measuring == 2
            || s.flex.direction != 1
            || s.flex.align != 0
            || s.height.is_some()
            || s.min_height.is_some()
            || s.max_height.is_some()
            || s.height_value.len != 0
        {
            return Ok(false);
        }
        let mut child = self.formatting_first(id)?;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.style.display != 0 && item.style.position < 2 {
                let s = item.style;
                if s.flex.margin_auto & 10 != 0
                    || (matches!(s.overflow[1], 1 | 3 | 4) && s.flex.basis.is_some())
                    || (s.flex.basis.is_some()
                        && !(s.flex.basis == Some(0)
                            && s.flex.min_zero & 2 == 0
                            && s.height.is_none()
                            && s.height_value.len == 0
                            && s.min_height.is_none()
                            && s.max_height.is_none()))
                {
                    return Ok(false);
                }
            }
            child = self.formatting_next(id, child)?;
        }
        Ok(true)
    }

    #[inline(never)]
    fn layout_auto_column(
        &mut self,
        id: u16,
        flow: &mut Flow,
        metrics: Metrics,
        interactive: u16,
        depth: usize,
    ) -> Result<(), Error> {
        // With no definite main size, zero/auto bases clamp to automatic content minima.
        // Stretch gives each item a definite cross size; no speculative subtree pass is needed.
        let node = self.nodes[id as usize];
        let s = node.style;
        let border = s.border.min(64);
        let horizontal = s.padding[1] + s.padding[3] + 2 * border;
        let x = flow.left + s.margin[3];
        let y = flow.y + s.margin[0];
        let width = s
            .width
            .unwrap_or(flow.right - x - s.margin[1])
            .max(horizontal);
        let mut rect = BoxRect {
            x,
            y,
            w: width,
            h: 0,
        };
        if self.measuring == 0 {
            self.nodes[id as usize].bounds = rect;
            self.nodes[id as usize].bounds_ready |= 1;
        }
        let background = if let Some(color) = s
            .background
            .filter(|_| self.measuring == 0 && s.visibility == 0)
        {
            let index = self.paint_count;
            self.paint(Paint {
                rect,
                color,
                alpha: s.background_alpha.unwrap_or(255),
                radius: s.border_radius,
                node: interactive,
                ..Paint::EMPTY
            })?;
            Some(index)
        } else {
            None
        };
        let mut top = y + border + s.padding[0];
        let mut count = 0;
        let mut child = self.formatting_first(id)?;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            let old = item.style;
            if old.display != 0
                && old.position < 2
                && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
            {
                if count > 0 {
                    top += s.flex.gap[0];
                }
                top += old.margin[0];
                let iw = old
                    .width
                    .or(self.resolve_size(old.width_value, child, (width - horizontal).max(0))?)
                    .unwrap_or((width - horizontal - old.margin[1] - old.margin[3]).max(0))
                    .min(old.max_width.unwrap_or(1_000_000));
                let ix = x + border + s.padding[3] + old.margin[3];
                self.nodes[child as usize].style.width = Some(iw);
                self.nodes[child as usize].style.margin = [0; 4];
                if old.display == 1 {
                    self.nodes[child as usize].style.display = 2;
                }
                let mut inside = Flow {
                    x: ix,
                    y: top,
                    left: ix,
                    right: ix + iw.max(1),
                    line: 0,
                    space: false,
                    used_right: ix,
                    align: old.text_align,
                    paint_start: self.paint_count,
                };
                let result = self.layout_node(child, &mut inside, metrics, interactive, depth + 1);
                self.nodes[child as usize].style = old;
                result?;
                if old.position != 1 && old.transform.len == 0 {
                    self.nodes[child as usize].bounds.x = ix;
                    self.nodes[child as usize].bounds.y = top;
                    self.nodes[child as usize].bounds.w = iw;
                }
                top = inside.y + inside.line + old.margin[2];
                count += 1;
            }
            child = self.formatting_next(id, child)?;
        }
        rect.h = (top + border + s.padding[2] - y).max(2 * border + s.padding[0] + s.padding[2]);
        if rect.h > 1_000_000 {
            return Err(Error::LayoutSize);
        }
        if let Some(index) = background {
            self.paints[index].rect = rect;
        }
        self.paint_border(rect, &s, interactive)?;
        self.nodes[id as usize].bounds = rect;
        flow.y = y + rect.h + s.margin[2];
        flow.x = flow.left;
        flow.line = 0;
        flow.space = false;
        flow.used_right = flow.used_right.max(x + width);
        Ok(())
    }
    pub(super) fn flex_measure(
        &mut self,
        id: u16,
        width: i32,
        mode: u8,
        metrics: Metrics,
        depth: usize,
    ) -> Result<BoxRect, Error> {
        #[cfg(test)]
        let started = self.layout_operations;
        let style = self.nodes[id as usize].style;
        let enabled = !self.intrinsic_cache.is_empty();
        let percentage_width = enabled && self.text(style.width_value).contains('%');
        let percentage_height =
            enabled && style.height.is_none() && self.text(style.height_value).contains('%');
        let reference_height = if percentage_height {
            self.containing_height(id)?
        } else {
            None
        };
        let key_height = style.height.or_else(|| {
            reference_height.and_then(|height| {
                self.length_value(self.text(style.height_value), id, height)
                    .map(|height| height.max(0))
            })
        });
        let cached = enabled
            && (1..=3).contains(&mode)
            && style.position < 2
            && style.margin == [0; 4]
            && (style.width_value.len == 0 || style.width.is_some() || percentage_width)
            && (style.height_value.len == 0 || style.height.is_some() || percentage_height)
            && (style.position == 0 || (style.inset[0].len == 0 && style.inset[2].len == 0));
        let mut key = IntrinsicMeasure::default();
        if cached {
            key = IntrinsicMeasure {
                available: width.max(1),
                width: style.width.unwrap_or(0),
                height: key_height.or(reference_height).unwrap_or(0),
                maximum: style.max_width.map(i32::from).unwrap_or(0),
                display: style.display,
                flags: 1
                    | u8::from(style.width.is_some()) << 1
                    | u8::from(key_height.is_some()) << 2
                    | u8::from(style.max_width.is_some()) << 3
                    | u8::from(style.position == 1) << 4
                    | u8::from(reference_height.is_some() && key_height.is_none()) << 5
                    | mode << 6,
                ..IntrinsicMeasure::default()
            };
            for index in 0..3 {
                let entry = self.intrinsic_cache[id as usize].entries[index];
                if entry.flags == key.flags
                    && entry.display == key.display
                    && entry.width == key.width
                    && entry.height == key.height
                    && entry.maximum == key.maximum
                    && entry.available == key.available
                {
                    self.layout_step()?;
                    self.intrinsic_cache_hits += 1;
                    let entries = &mut self.intrinsic_cache[id as usize].entries;
                    entries.copy_within(0..index, 1);
                    entries[0] = entry;
                    #[cfg(test)]
                    super::tests::trace_measurement((
                        id,
                        mode,
                        width,
                        style.width,
                        style.height,
                        cached,
                        true,
                        self.layout_operations - started,
                    ));
                    let rect = BoxRect {
                        x: 0,
                        y: 0,
                        w: entry.w,
                        h: entry.h,
                    };
                    self.nodes[id as usize].bounds = rect;
                    self.nodes[id as usize].bounds_ready &= 4;
                    return Ok(rect);
                }
            }
        }
        let previous = self.measuring;
        self.measuring = mode;
        let mut flow = Flow {
            x: 0,
            y: 0,
            left: 0,
            right: width.max(1),
            line: 0,
            space: false,
            used_right: 0,
            align: self.nodes[id as usize].style.text_align,
            paint_start: self.paint_count,
        };
        let result = self.layout_node(id, &mut flow, metrics, NONE, depth);
        self.measuring = previous;
        #[cfg(test)]
        super::tests::trace_measurement((
            id,
            mode,
            width,
            style.width,
            style.height,
            cached,
            false,
            self.layout_operations - started,
        ));
        result?;
        let mut rect = self.nodes[id as usize].bounds;
        if self.nodes[id as usize].tag.len == 0 {
            rect.w = flow.used_right;
            rect.h = flow.y + flow.line;
        }
        if cached {
            key.w = rect.w;
            key.h = rect.h;
            let entries = &mut self.intrinsic_cache[id as usize].entries;
            entries.copy_within(0..2, 1);
            entries[0] = key;
        }
        Ok(rect)
    }

    #[inline(never)]
    pub(super) fn layout_flex(
        &mut self,
        id: u16,
        flow: &mut Flow,
        metrics: Metrics,
        interactive: u16,
        depth: usize,
    ) -> Result<(), Error> {
        let node = self.nodes[id as usize];
        let s = node.style;
        if flow.line > 0 {
            self.newline(flow);
        }
        if self.auto_column(id)? {
            return self.layout_auto_column(id, flow, metrics, interactive, depth);
        }
        let row = s.flex.direction & 1 == 0;
        let reverse = s.flex.direction >= 2;
        let x = flow.left + s.margin[3];
        let y = flow.y + s.margin[0];
        let border = s.border.min(64);
        let horizontal = s.padding[1] + s.padding[3] + 2 * border;
        let vertical = s.padding[0] + s.padding[2] + 2 * border;
        let mut width = s
            .width
            .unwrap_or(flow.right - x - s.margin[1])
            .max(horizontal);
        let cross_width = (width - horizontal).max(1);
        if self.measuring == 0 {
            self.nodes[id as usize].bounds = BoxRect {
                x,
                y,
                w: width,
                h: s.height
                    .unwrap_or(0)
                    .min(s.max_height.unwrap_or(1_000_000))
                    .max(s.min_height.unwrap_or(0))
                    .max(vertical),
            };
            self.nodes[id as usize].bounds_ready |= 1 | u8::from(s.height.is_some()) << 1;
        }
        let mut prepared = self.formatting_first(id)?;
        while prepared != NONE {
            self.layout_step()?;
            let item = self.nodes[prepared as usize];
            if item.style.position < 2 {
                if item.style.width.is_none()
                    && item.style.width_value.len != 0
                    && !((self.measuring == 1 || self.measuring == 2)
                        && self.text(item.style.width_value).contains('%'))
                {
                    self.nodes[prepared as usize].style.width =
                        self.resolve_size(item.style.width_value, prepared, cross_width)?;
                }
                if item.style.height.is_none() && item.style.height_value.len != 0 {
                    if s.height.is_some() || !self.text(item.style.height_value).contains('%') {
                        self.nodes[prepared as usize].style.height = self.resolve_size(
                            item.style.height_value,
                            prepared,
                            s.height.map_or(0, |height| (height - vertical).max(0)),
                        )?;
                    }
                }
            }
            prepared = self.formatting_next(id, prepared)?;
        }
        let gap = s.flex.gap[usize::from(row)];
        let intrinsic_row =
            row && (self.measuring == 1 || self.measuring == 2) && s.width.is_none();
        let mut explicit_minimums = row;
        if explicit_minimums {
            let mut total = 0i64;
            let mut items = 0i32;
            let mut next = self.formatting_first(id)?;
            while next != NONE {
                self.layout_step()?;
                let item = self.nodes[next as usize];
                if item.style.display != 0
                    && item.style.position < 2
                    && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
                {
                    let padding = item.style.padding[1]
                        + item.style.padding[3]
                        + 2 * item.style.border.min(64);
                    if let Some(w) = item.style.width {
                        if w < padding || item.style.flex.basis.is_some_and(|basis| basis != w) {
                            explicit_minimums = false;
                            break;
                        }
                        total += i64::from(w)
                            + i64::from(item.style.margin[1])
                            + i64::from(item.style.margin[3]);
                        items += 1;
                    } else {
                        explicit_minimums = false;
                        break;
                    }
                }
                next = self.formatting_next(id, next)?;
            }
            explicit_minimums &= intrinsic_row
                || total + i64::from(gap) * i64::from((items - 1).max(0))
                    <= i64::from((width - horizontal).max(0));
        }
        let mut count = 0i32;
        let mut bases = 0i32;
        let mut hypothetical = 0i32;
        let mut margins = 0i32;
        let mut cross = 0i32;
        let mut child = self.formatting_first(id)?;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.style.display != 0
                && item.style.position < 2
                && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
            {
                let intrinsic = self.measuring == 1 || self.measuring == 2;
                if intrinsic
                    && (if row {
                        s.width.is_none()
                    } else {
                        s.height.is_none()
                    })
                    && (item.style.flex.grow > 1
                        || item.style.flex.basis.is_some() && !item.style.flex.basis_percent)
                {
                    return Err(Error::FlexSizing);
                }
                let definite = match (item.style.width, item.style.height) {
                    (Some(w), Some(h))
                        if item.tag.len != 0
                            && !matches!(self.text(item.tag), "img" | "svg" | "video") =>
                    {
                        Some(BoxRect {
                            w: w.min(item.style.max_width.unwrap_or(1_000_000)).max(
                                item.style.padding[1]
                                    + item.style.padding[3]
                                    + 2 * item.style.border.min(64),
                            ),
                            h: h.min(item.style.max_height.unwrap_or(1_000_000))
                                .max(item.style.min_height.unwrap_or(0))
                                .max(
                                    item.style.padding[0]
                                        + item.style.padding[2]
                                        + 2 * item.style.border.min(64),
                                ),
                            ..BoxRect::default()
                        })
                    }
                    _ => None,
                };
                let max = if let Some(rect) = definite {
                    rect
                } else {
                    self.flex_measure(
                        child,
                        if row {
                            if intrinsic && self.measuring == 2 {
                                1
                            } else {
                                16384
                            }
                        } else {
                            cross_width
                        },
                        if intrinsic {
                            self.measuring
                        } else if row {
                            1
                        } else {
                            3
                        },
                        metrics,
                        depth + 1,
                    )?
                };
                let main = if row { max.w } else { max.h };
                let specified = if row {
                    item.style.width
                } else {
                    item.style.height
                };
                let basis = if item.style.flex.basis_percent
                    && ((!row && s.height.is_none()) || (intrinsic && s.width.is_none()))
                {
                    None
                } else {
                    item.style.flex.basis
                };
                let base = basis.or(specified).unwrap_or(main).max(0);
                let minimum = if explicit_minimums
                    || item.style.flex.min_zero & if row { 1 } else { 2 } != 0
                    || matches!(item.style.overflow[usize::from(!row)], 1 | 3 | 4)
                {
                    0
                } else if row {
                    let saved = self.nodes[child as usize].style.width;
                    self.nodes[child as usize].style.width = None;
                    let minimum = self.flex_measure(child, 1, 2, metrics, depth + 1);
                    self.nodes[child as usize].style.width = saved;
                    let minimum = minimum?.w;
                    specified.map_or(minimum, |v| v.min(minimum))
                } else {
                    specified.map_or(main, |v| v.min(main))
                };
                let maximum = if row {
                    item.style.max_width
                } else {
                    item.style.max_height
                };
                let minimum = minimum.min(maximum.unwrap_or(1_000_000)).max(if row {
                    item.style.padding[1] + item.style.padding[3] + item.style.border.min(64) * 2
                } else {
                    item.style.padding[0] + item.style.padding[2] + item.style.border.min(64) * 2
                });
                let minimum = minimum.max(if row {
                    0
                } else {
                    item.style.min_height.unwrap_or(0)
                });
                let c = if row { max.h } else { max.w };
                // Bounds are private scratch until all targets are frozen. No per-depth item array.
                self.nodes[child as usize].bounds = BoxRect {
                    x: base,
                    y: minimum,
                    w: base
                        .max(minimum)
                        .min(maximum.unwrap_or(1_000_000).max(minimum)),
                    h: c,
                };
                bases += base;
                hypothetical += base
                    .max(minimum)
                    .min(maximum.unwrap_or(1_000_000).max(minimum));
                margins += if row {
                    item.style.margin[1] + item.style.margin[3]
                } else {
                    item.style.margin[0] + item.style.margin[2]
                };
                cross = cross.max(
                    c + if row {
                        item.style.margin[0] + item.style.margin[2]
                    } else {
                        item.style.margin[1] + item.style.margin[3]
                    },
                );
                count += 1;
                if bases + margins + cross > 1_000_000 {
                    return Err(Error::LayoutSize);
                }
            }
            child = self.formatting_next(id, child)?;
        }
        let gaps = gap * (count - 1).max(0);
        if bases + margins + gaps > 1_000_000 {
            return Err(Error::LayoutSize);
        }
        if !row && (self.measuring == 1 || self.measuring == 2) && s.width.is_none() {
            width = cross + horizontal;
        }
        let available = if row {
            if (self.measuring == 1 || self.measuring == 2) && s.width.is_none() {
                hypothetical + margins + gaps
            } else {
                width - horizontal
            }
        } else {
            s.height
                .map_or(bases + margins + gaps, |h| (h - vertical).max(0))
                .min(s.max_height.map_or(1_000_000, |h| (h - vertical).max(0)))
                .max(s.min_height.map_or(0, |h| (h - vertical).max(0)))
        };
        let growing = available >= hypothetical + margins + gaps;
        let mut remaining = available - margins - gaps;
        let mut weight = 0i64;
        child = self.formatting_first(id)?;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.style.display != 0
                && item.style.position < 2
                && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
            {
                let w = if growing {
                    i64::from(item.style.flex.grow)
                } else {
                    i64::from(item.style.flex.shrink) * i64::from(item.bounds.x)
                };
                if w == 0 || (!growing && item.bounds.x <= item.bounds.y) {
                    remaining -= item.bounds.w;
                    self.nodes[child as usize].bounds.x = -1;
                } else {
                    weight += w;
                }
            }
            child = self.formatting_next(id, child)?;
        }
        // Freeze items hitting their automatic minimum, then redistribute the remaining deficit.
        for _ in 0..count {
            if weight == 0 {
                break;
            }
            self.layout_step()?;
            let mut active_bases = 0i32;
            child = self.formatting_first(id)?;
            while child != NONE && weight > 0 {
                self.layout_step()?;
                let item = self.nodes[child as usize];
                if item.bounds.x >= 0
                    && item.style.display != 0
                    && item.style.position < 2
                    && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
                {
                    active_bases += item.bounds.x;
                }
                child = self.formatting_next(id, child)?;
            }
            let delta = remaining - active_bases;
            let mut frozen = false;
            child = self.formatting_first(id)?;
            while child != NONE {
                self.layout_step()?;
                let item = self.nodes[child as usize];
                if item.bounds.x >= 0
                    && item.style.display != 0
                    && item.style.position < 2
                    && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
                    && weight > 0
                {
                    let w = if growing {
                        i64::from(item.style.flex.grow)
                    } else {
                        i64::from(item.style.flex.shrink) * i64::from(item.bounds.x)
                    };
                    let target = item.bounds.x + (i64::from(delta) * w).div_euclid(weight) as i32;
                    let maximum = if row {
                        item.style.max_width
                    } else {
                        item.style.max_height
                    };
                    let maximum = maximum.unwrap_or(1_000_000).max(item.bounds.y);
                    if target < item.bounds.y || target > maximum {
                        let bounds = &mut self.nodes[child as usize].bounds;
                        bounds.w = target.clamp(bounds.y, maximum);
                        bounds.x = -1;
                        remaining -= bounds.w;
                        weight -= w;
                        frozen = true;
                        break;
                    }
                }
                child = self.formatting_next(id, child)?;
            }
            if !frozen {
                break;
            }
        }
        let mut active_bases = 0i32;
        child = self.formatting_first(id)?;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.bounds.x >= 0
                && item.style.display != 0
                && item.style.position < 2
                && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
            {
                active_bases += item.bounds.x;
            }
            child = self.formatting_next(id, child)?;
        }
        let mut delta = remaining - active_bases;
        let mut total = margins + gaps;
        let mut auto = 0i32;
        child = self.formatting_first(id)?;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.style.display != 0
                && item.style.position < 2
                && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
            {
                if item.bounds.x >= 0 && weight > 0 {
                    let w = if growing {
                        i64::from(item.style.flex.grow)
                    } else {
                        i64::from(item.style.flex.shrink) * i64::from(item.bounds.x)
                    };
                    let share = (i64::from(delta) * w).div_euclid(weight) as i32;
                    self.nodes[child as usize].bounds.w =
                        (item.bounds.x + share).max(item.bounds.y);
                    delta -= share;
                    weight -= w;
                }
                total += self.nodes[child as usize].bounds.w;
                auto +=
                    (item.style.flex.margin_auto & if row { 10 } else { 5 }).count_ones() as i32;
            }
            child = self.formatting_next(id, child)?;
        }
        let free = available - total;
        let (mut cursor, spaces) = if auto > 0 && free > 0 {
            (0, 0)
        } else {
            match s.flex.justify {
                1 => (free, 0),
                6 => (if reverse { free } else { 0 }, 0),
                7 => (if reverse { 0 } else { free }, 0),
                2 => (free / 2, 0),
                3 if count > 1 && free >= 0 => (0, count - 1),
                4 if count > 0 && free >= 0 => (free / (2 * count), count),
                4 if free < 0 => (free / 2, 0),
                5 if free >= 0 => (free / (count + 1), count + 1),
                _ => (0, 0),
            }
        };
        let cross_available = if row {
            s.height
                .map_or(cross, |h| (h - vertical).max(0))
                .min(s.max_height.map_or(1_000_000, |h| (h - vertical).max(0)))
                .max(s.min_height.map_or(0, |h| (h - vertical).max(0)))
        } else {
            (width - horizontal).max(0)
        };
        let rect = BoxRect {
            x,
            y,
            w: if row { available + horizontal } else { width },
            h: if row {
                cross_available + vertical
            } else {
                available + vertical
            },
        };
        if let Some(color) = s.background.filter(|_| self.measuring == 0) {
            self.paint(Paint {
                rect,
                color,
                alpha: s.background_alpha.unwrap_or(255),
                radius: s.border_radius,
                node: interactive,
                ..Paint::EMPTY
            })?;
        }
        let mut placed = 0;
        let mut auto_left = auto;
        let mut auto_free = free.max(0);
        child = self.formatting_first(id)?;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.style.display != 0
                && item.style.position < 2
                && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
            {
                let before = if row {
                    if reverse {
                        1
                    } else {
                        3
                    }
                } else if reverse {
                    2
                } else {
                    0
                };
                let after = if row {
                    if reverse {
                        3
                    } else {
                        1
                    }
                } else if reverse {
                    0
                } else {
                    2
                };
                cursor += item.style.margin[before];
                if item.style.flex.margin_auto & (1 << before) != 0 && auto_left > 0 {
                    let share = auto_free / auto_left;
                    cursor += share;
                    auto_free -= share;
                    auto_left -= 1;
                }
                let start = if row { 0 } else { 3 };
                let end = if row { 2 } else { 1 };
                let cross_margins = item.style.margin[start] + item.style.margin[end];
                let fixed_cross = if row {
                    item.style.height
                } else {
                    item.style.width
                };
                let cross_size = if s.flex.align == 0 && fixed_cross.is_none() {
                    (cross_available - cross_margins).max(0)
                } else {
                    fixed_cross.unwrap_or(item.bounds.h)
                };
                let cross_size = cross_size
                    .min(if row {
                        item.style.max_height.unwrap_or(1_000_000)
                    } else {
                        item.style.max_width.unwrap_or(1_000_000)
                    })
                    .max(if row {
                        item.style.min_height.unwrap_or(0)
                    } else {
                        0
                    });
                let extra = cross_available - cross_margins - cross_size;
                let before_auto = item.style.flex.margin_auto & (1 << start) != 0;
                let after_auto = item.style.flex.margin_auto & (1 << end) != 0;
                let offset = item.style.margin[start]
                    + if before_auto || after_auto {
                        if before_auto {
                            extra.max(0) / if after_auto { 2 } else { 1 }
                        } else {
                            0
                        }
                    } else {
                        match s.flex.align {
                            2 => extra,
                            3 => extra / 2,
                            _ => 0,
                        }
                    };
                let main_offset = if reverse {
                    available - cursor - item.bounds.w
                } else {
                    cursor
                };
                let (ix, iy, iw, ih) = if row {
                    (
                        x + border + s.padding[3] + main_offset,
                        y + border + s.padding[0] + offset,
                        item.bounds.w,
                        cross_size,
                    )
                } else {
                    (
                        x + border + s.padding[3] + offset,
                        y + border + s.padding[0] + main_offset,
                        cross_size,
                        item.bounds.w,
                    )
                };
                self.nodes[child as usize].style.width = Some(iw);
                self.nodes[child as usize].style.height = Some(ih);
                self.nodes[child as usize].style.margin = [0; 4];
                if item.style.display != 3 && item.style.display != 4 {
                    self.nodes[child as usize].style.display = 2;
                }
                let mut inside = Flow {
                    x: ix,
                    y: iy,
                    left: ix,
                    right: ix + iw,
                    line: 0,
                    space: false,
                    used_right: ix,
                    align: item.style.text_align,
                    paint_start: self.paint_count,
                };
                let result = self.layout_node(child, &mut inside, metrics, interactive, depth + 1);
                self.nodes[child as usize].style = item.style;
                result?;
                if item.style.position != 1 && item.style.transform.len == 0 {
                    self.nodes[child as usize].bounds = BoxRect {
                        x: ix,
                        y: iy,
                        w: iw,
                        h: ih,
                    };
                }
                cursor += item.bounds.w + item.style.margin[after];
                if item.style.flex.margin_auto & (1 << after) != 0 && auto_left > 0 {
                    let share = auto_free / auto_left;
                    cursor += share;
                    auto_free -= share;
                    auto_left -= 1;
                }
                placed += 1;
                cursor += gap;
                if spaces > 0 {
                    cursor += free * placed / spaces - free * (placed - 1) / spaces;
                }
            }
            child = self.formatting_next(id, child)?;
        }
        self.paint_border(rect, &s, interactive)?;
        self.nodes[id as usize].bounds = rect;
        let mut child = self.formatting_first(id)?;
        while child != NONE {
            let item = &mut self.nodes[child as usize];
            if item.style.width_value.len != 0 {
                item.style.width = None;
            }
            if item.style.height_value.len != 0 {
                item.style.height = None;
            }
            child = self.formatting_next(id, child)?;
        }
        flow.y = y + rect.h + s.margin[2];
        flow.x = flow.left;
        flow.line = 0;
        flow.space = false;
        flow.used_right = flow.used_right.max(x + rect.w);
        Ok(())
    }
}
