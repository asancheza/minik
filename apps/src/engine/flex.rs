use super::layout::Flow;
use super::*;

impl Engine<'_> {
    pub(super) fn flex_measure(
        &mut self,
        id: u16,
        width: i32,
        mode: u8,
        metrics: Metrics,
        depth: usize,
    ) -> Result<BoxRect, Error> {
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
        };
        let result = self.layout_node(id, &mut flow, metrics, NONE, depth);
        self.measuring = previous;
        result?;
        let mut rect = self.nodes[id as usize].bounds;
        if self.nodes[id as usize].tag.len == 0 {
            rect.w = flow.used_right;
            rect.h = flow.y + flow.line;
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
            flow.newline();
        }
        let row = s.flex.direction == 0;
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
        let gap = s.flex.gap[usize::from(row)];
        let mut count = 0i32;
        let mut bases = 0i32;
        let mut hypothetical = 0i32;
        let mut margins = 0i32;
        let mut cross = 0i32;
        let mut child = node.first;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.style.display != 0
                && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
            {
                let intrinsic = self.measuring == 1 || self.measuring == 2;
                if intrinsic
                    && (if row {
                        s.width.is_none()
                    } else {
                        s.height.is_none()
                    })
                    && (item.style.flex.grow != 0 || item.style.flex.basis.is_some())
                {
                    return Err(Error::FlexSizing);
                }
                let max = self.flex_measure(
                    child,
                    if row { 16384 } else { cross_width },
                    if intrinsic {
                        self.measuring
                    } else if row {
                        1
                    } else {
                        3
                    },
                    metrics,
                    depth + 1,
                )?;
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
                let minimum = if item.style.flex.min_zero & if row { 1 } else { 2 } != 0 {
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
                let minimum = minimum.max(if row {
                    item.style.padding[1] + item.style.padding[3] + item.style.border.min(64) * 2
                } else {
                    item.style.padding[0] + item.style.padding[2] + item.style.border.min(64) * 2
                });
                let c = if row { max.h } else { max.w };
                // Bounds are private scratch until all targets are frozen. No per-depth item array.
                self.nodes[child as usize].bounds = BoxRect {
                    x: base,
                    y: minimum,
                    w: base.max(minimum),
                    h: c,
                };
                bases += base;
                hypothetical += base.max(minimum);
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
            child = item.next;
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
        };
        let growing = available >= hypothetical + margins + gaps;
        let mut remaining = available - margins - gaps;
        let mut weight = 0i64;
        child = node.first;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.style.display != 0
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
            child = item.next;
        }
        // Freeze items hitting their automatic minimum, then redistribute the remaining deficit.
        for _ in 0..count {
            self.layout_step()?;
            let mut active_bases = 0i32;
            child = node.first;
            while child != NONE {
                self.layout_step()?;
                let item = self.nodes[child as usize];
                if item.bounds.x >= 0
                    && item.style.display != 0
                    && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
                {
                    active_bases += item.bounds.x;
                }
                child = item.next;
            }
            let delta = remaining - active_bases;
            let mut frozen = false;
            child = node.first;
            while child != NONE {
                self.layout_step()?;
                let item = self.nodes[child as usize];
                if item.bounds.x >= 0
                    && item.style.display != 0
                    && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
                    && weight > 0
                {
                    let w = if growing {
                        i64::from(item.style.flex.grow)
                    } else {
                        i64::from(item.style.flex.shrink) * i64::from(item.bounds.x)
                    };
                    let target = item.bounds.x + (i64::from(delta) * w).div_euclid(weight) as i32;
                    if target < item.bounds.y {
                        let bounds = &mut self.nodes[child as usize].bounds;
                        bounds.w = bounds.y;
                        bounds.x = -1;
                        remaining -= bounds.w;
                        weight -= w;
                        frozen = true;
                        break;
                    }
                }
                child = item.next;
            }
            if !frozen {
                break;
            }
        }
        let mut active_bases = 0i32;
        child = node.first;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.bounds.x >= 0
                && item.style.display != 0
                && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
            {
                active_bases += item.bounds.x;
            }
            child = item.next;
        }
        let mut delta = remaining - active_bases;
        let mut total = margins + gaps;
        let mut auto = 0i32;
        child = node.first;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.style.display != 0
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
            child = item.next;
        }
        let free = available - total;
        let (mut cursor, spaces) = if auto > 0 && free > 0 {
            (0, 0)
        } else {
            match s.flex.justify {
                1 => (free, 0),
                2 => (free / 2, 0),
                3 if count > 1 && free >= 0 => (0, count - 1),
                4 if count > 0 && free >= 0 => (free / (2 * count), count),
                4 if free < 0 => (free / 2, 0),
                5 if free >= 0 => (free / (count + 1), count + 1),
                _ => (0, 0),
            }
        };
        let cross_available = if row {
            s.height.map_or(cross, |h| (h - vertical).max(0))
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
                node: interactive,
                ..Paint::EMPTY
            })?;
        }
        let mut placed = 0;
        let mut auto_left = auto;
        let mut auto_free = free.max(0);
        child = node.first;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if item.style.display != 0
                && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
            {
                let before = if row { 3 } else { 0 };
                let after = if row { 1 } else { 2 };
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
                let (ix, iy, iw, ih) = if row {
                    (
                        x + border + s.padding[3] + cursor,
                        y + border + s.padding[0] + offset,
                        item.bounds.w,
                        cross_size,
                    )
                } else {
                    (
                        x + border + s.padding[3] + offset,
                        y + border + s.padding[0] + cursor,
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
                };
                let result = self.layout_node(child, &mut inside, metrics, interactive, depth + 1);
                self.nodes[child as usize].style = item.style;
                result?;
                self.nodes[child as usize].bounds = BoxRect {
                    x: ix,
                    y: iy,
                    w: iw,
                    h: ih,
                };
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
            child = item.next;
        }
        if border > 0 {
            for r in [
                BoxRect { h: border, ..rect },
                BoxRect {
                    y: y + rect.h - border,
                    h: border,
                    ..rect
                },
                BoxRect { w: border, ..rect },
                BoxRect {
                    x: x + rect.w - border,
                    w: border,
                    ..rect
                },
            ] {
                self.paint(Paint {
                    rect: r,
                    color: s.border_color,
                    node: interactive,
                    ..Paint::EMPTY
                })?;
            }
        }
        self.nodes[id as usize].bounds = rect;
        flow.y = y + rect.h + s.margin[2];
        flow.x = flow.left;
        flow.line = 0;
        flow.space = false;
        flow.used_right = flow.used_right.max(x + rect.w);
        Ok(())
    }
}
