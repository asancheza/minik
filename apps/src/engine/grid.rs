use super::layout::Flow;
use super::*;

impl Engine<'_> {
    fn grid_item_width(
        &mut self,
        id: u16,
        area: i32,
        justify: u8,
        metrics: Metrics,
        depth: usize,
    ) -> Result<i32, Error> {
        let old = self.nodes[id as usize].style;
        let room = (area - old.margin[1] - old.margin[3]).max(0);
        let specified = old.width.or(self.resolve_size(old.width_value, id, area)?);
        let width = if let Some(width) = specified {
            width
        } else if justify == 0 && old.flex.margin_auto & 10 == 0 {
            room
        } else {
            self.nodes[id as usize].style.max_width = None;
            let maximum = self.flex_measure(id, 16_384, 1, metrics, depth + 1);
            self.nodes[id as usize].style = old;
            let maximum = maximum?.w.min(old.max_width.unwrap_or(1_000_000));
            if maximum <= room {
                maximum
            } else {
                self.nodes[id as usize].style.max_width = None;
                let minimum = self.flex_measure(id, 1, 2, metrics, depth + 1);
                self.nodes[id as usize].style = old;
                maximum.min(room.max(minimum?.w))
            }
        };
        Ok(width.max(0).min(old.max_width.unwrap_or(1_000_000)))
    }
    fn grid_item(&self, id: u16) -> bool {
        let item = self.nodes[id as usize];
        item.style.display != 0
            && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
            && item.style.position < 2
    }

    fn grid_row(
        &mut self,
        parent: u16,
        first: u16,
        widths: &[i32; 8],
        count: usize,
        metrics: Metrics,
        depth: usize,
        justify: u8,
        layered: bool,
    ) -> Result<(u16, i32, bool), Error> {
        let mut child = first;
        let mut column = 0;
        let mut height = 0;
        let mut occupied = false;
        while child != NONE && (layered || column < count) {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if self.grid_item(child) {
                if item.style.grid.unsupported != 0 {
                    return Err(Error::GridSizing);
                }
                let margins = item.style.margin;
                let old = item.style;
                let item_width =
                    self.grid_item_width(child, widths[column], justify, metrics, depth)?;
                self.nodes[child as usize].style.width = Some(item_width);
                if old.display == 1 {
                    self.nodes[child as usize].style.display = 2;
                }
                if self.text(old.height_value).contains('%') {
                    self.nodes[child as usize].style.height_value = Span::default();
                }
                let measured = self.flex_measure(
                    child,
                    (item_width + margins[1] + margins[3]).max(1),
                    3,
                    metrics,
                    depth + 1,
                );
                self.nodes[child as usize].style = old;
                let measured = measured?;
                self.nodes[child as usize].bounds = BoxRect {
                    w: item_width,
                    ..measured
                };
                height = height.max(measured.h + margins[0] + margins[2]);
                occupied = true;
                if !layered {
                    column += 1;
                }
            }
            child = self.formatting_next(parent, child)?;
        }
        Ok((child, height, occupied))
    }

    #[inline(never)]
    pub(super) fn layout_grid(
        &mut self,
        id: u16,
        flow: &mut Flow,
        metrics: Metrics,
        interactive: u16,
        depth: usize,
    ) -> Result<(), Error> {
        let node = self.nodes[id as usize];
        let mut s = node.style;
        if s.grid.unsupported != 0 || s.flex.unsupported & 12 != 0 {
            return Err(Error::GridSizing);
        }
        if flow.line > 0 {
            self.newline(flow);
        }
        let mut count = usize::from(s.grid.count);
        if count == 0 || count > 8 {
            return Err(Error::GridSizing);
        }
        let x = flow.left + s.margin[3];
        let y = flow.y + s.margin[0];
        let border = s.border.min(64);
        let horizontal = s.padding[1] + s.padding[3] + 2 * border;
        let vertical = s.padding[0] + s.padding[2] + 2 * border;
        let mut width = s
            .width
            .unwrap_or(flow.right - x - s.margin[1])
            .max(horizontal);
        let intrinsic = (self.measuring == 1 || self.measuring == 2) && s.width.is_none();
        if self.measuring == 0 {
            self.nodes[id as usize].bounds = BoxRect {
                x,
                y,
                w: width,
                h: s.height.unwrap_or(0).max(vertical),
            };
            self.nodes[id as usize].bounds_ready |= 1 | u8::from(s.height.is_some()) << 1;
        }
        if s.grid.auto_repeat != 0 {
            let at = usize::from((s.grid.auto_repeat & 127) - 1);
            let gap = s.flex.gap[1];
            let min = if s.grid.columns[at] > 0 {
                s.grid.columns[at]
            } else {
                i32::from(s.grid.track_min[at])
            };
            let others = s.grid.columns[..count]
                .iter()
                .enumerate()
                .filter(|(i, _)| *i != at)
                .try_fold(0, |total, (i, track)| {
                    let min = if *track >= 0 {
                        *track
                    } else {
                        i32::from(s.grid.track_min[i])
                    };
                    (min >= 0).then_some(total + min)
                })
                .ok_or(Error::GridSizing)?;
            let repeat = if intrinsic {
                1
            } else {
                ((width - horizontal - others - gap * (count as i32 - 2)) / (min + gap)).max(1)
                    as usize
            };
            let mut used = repeat;
            if s.grid.auto_repeat & 128 != 0 {
                let mut items = 0usize;
                let mut child = self.formatting_first(id)?;
                while child != NONE {
                    self.layout_step()?;
                    if self.grid_item(child) {
                        items += 1;
                    }
                    child = self.formatting_next(id, child)?;
                }
                used = used.min(items.saturating_sub(count - 1).max(1));
            }
            if used + count - 1 > 8 {
                return Err(Error::GridSizing);
            }
            for i in (at + 1..count).rev() {
                s.grid.columns[i + used - 1] = s.grid.columns[i];
                s.grid.track_min[i + used - 1] = s.grid.track_min[i];
            }
            for i in at + 1..at + used {
                s.grid.columns[i] = s.grid.columns[at];
                s.grid.track_min[i] = s.grid.track_min[at];
            }
            count += used - 1;
        }
        let mut widths = [0; 8];
        let mut minimums = [0; 8];
        let mut maximums = [0; 8];
        let mut column = 0;
        let mut layered = false;
        let mut automatic = false;
        let mut child = self.formatting_first(id)?;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if self.grid_item(child) {
                let p = item.style.grid.placement;
                if p == [0; 4] {
                    automatic = true;
                } else if p[0] == 1 && p[1] == 1 && p[2] <= 2 && p[3] <= 2 {
                    layered = true;
                } else {
                    return Err(Error::GridSizing);
                }
                if item.style.grid.unsupported != 0 {
                    return Err(Error::GridSizing);
                }
                if s.grid.columns[column] == i32::MIN
                    || (s.grid.columns[column] < 0
                        && s.grid.track_min[column] < 0
                        && item.style.flex.min_zero & 1 == 0
                        && !matches!(item.style.overflow[0], 1 | 3 | 4))
                {
                    let minimum = self.flex_measure(child, 1, 2, metrics, depth + 1)?.w;
                    minimums[column] =
                        minimums[column].max(minimum + item.style.margin[1] + item.style.margin[3]);
                }
                if intrinsic
                    && self.measuring == 1
                    && s.grid.columns[column] < 0
                    && s.grid.columns[column] != i32::MIN
                {
                    let maximum = self.flex_measure(child, 16_384, 1, metrics, depth + 1)?.w;
                    maximums[column] =
                        maximums[column].max(maximum + item.style.margin[1] + item.style.margin[3]);
                }
                column = (column + 1) % count;
            }
            child = self.formatting_next(id, child)?;
        }
        if layered && (automatic || count != 1) {
            return Err(Error::GridSizing);
        }
        for i in 0..count {
            if s.grid.track_min[i] >= 0 {
                minimums[i] = i32::from(s.grid.track_min[i]);
            }
        }
        if intrinsic {
            let mut fraction = 0i64;
            for i in 0..count {
                let track = s.grid.columns[i];
                if track < 0 && track != i32::MIN {
                    fraction = fraction.max(
                        (i64::from(maximums[i].max(minimums[i])) * 1_000_000 + i64::from(-track)
                            - 1)
                            / i64::from(-track),
                    );
                }
            }
            for i in 0..count {
                let track = s.grid.columns[i];
                widths[i] = if track >= 0 {
                    track
                } else if track == i32::MIN || self.measuring == 2 {
                    minimums[i]
                } else {
                    let width = fraction * i64::from(-track) / 1_000_000;
                    if width > 1_000_000 {
                        return Err(Error::LayoutSize);
                    }
                    width as i32
                };
            }
            width = widths[..count].iter().sum::<i32>()
                + horizontal
                + s.flex.gap[1] * (count as i32 - 1);
        }
        let available = (width - horizontal - s.flex.gap[1] * (count as i32 - 1)).max(0);
        let mut remaining = available;
        let mut weight = 0;
        let mut active = 0u8;
        for i in 0..count {
            if intrinsic || s.grid.columns[i] >= 0 || s.grid.columns[i] == i32::MIN {
                widths[i] = if s.grid.columns[i] == i32::MIN {
                    minimums[i]
                } else if intrinsic {
                    widths[i]
                } else {
                    s.grid.columns[i]
                };
                remaining -= widths[i];
            } else {
                weight -= s.grid.columns[i];
                active |= 1 << i;
            }
        }
        for _ in 0..count {
            let mut frozen = false;
            for i in 0..count {
                if active & (1 << i) != 0 && weight > 0 {
                    let share = i64::from(remaining.max(0)) * i64::from(-s.grid.columns[i])
                        / i64::from(weight);
                    if share < i64::from(minimums[i]) {
                        widths[i] = minimums[i];
                        remaining -= widths[i];
                        weight += s.grid.columns[i];
                        active &= !(1 << i);
                        frozen = true;
                        break;
                    }
                }
            }
            if !frozen {
                break;
            }
        }
        let mut distributed = 0;
        let mut seen_weight = 0;
        for i in 0..count {
            if active & (1 << i) != 0 && weight > 0 {
                seen_weight -= s.grid.columns[i];
                let next = (i64::from(remaining.max(0)) * i64::from(seen_weight)
                    / i64::from(weight)) as i32;
                widths[i] = next - distributed;
                distributed = next;
            }
        }
        let tracks: i32 = widths[..count].iter().sum();
        let free = width - horizontal - tracks - s.flex.gap[1] * (count as i32 - 1);
        let offset = match s.flex.justify {
            1 | 7 => free,
            2 => free / 2,
            4 if free >= 0 => free / (count as i32 * 2),
            5 if free >= 0 => free / (count as i32 + 1),
            4 | 5 => free / 2,
            _ => 0,
        };
        let spaces = match s.flex.justify {
            3 if count > 1 => count as i32 - 1,
            4 => count as i32,
            5 => count as i32 + 1,
            _ => 0,
        };
        let mut rows = 0;
        let mut natural = 0;
        child = self.formatting_first(id)?;
        while child != NONE {
            let (next, height, occupied) = self.grid_row(
                id,
                child,
                &widths,
                count,
                metrics,
                depth,
                s.grid.justify,
                layered,
            )?;
            if occupied {
                natural += height;
                rows += 1;
            }
            child = next;
        }
        natural += s.flex.gap[0] * (rows - 1).max(0);
        let height = s
            .height
            .unwrap_or(natural + vertical)
            .min(s.max_height.unwrap_or(1_000_000))
            .max(s.min_height.unwrap_or(0))
            .max(vertical);
        if height > 1_000_000 || tracks > 1_000_000 {
            return Err(Error::LayoutSize);
        }
        let rect = BoxRect {
            x,
            y,
            w: width,
            h: height,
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
        let extra = (height - vertical - natural).max(0);
        let mut row = 0;
        let mut top = y + border + s.padding[0];
        child = self.formatting_first(id)?;
        while child != NONE {
            // The natural-size pass already retained each independent item's bounds.
            let mut next = child;
            let mut items = 0;
            let mut measured = 0;
            while next != NONE && (layered || items < count) {
                self.layout_step()?;
                let item = self.nodes[next as usize];
                if self.grid_item(next) {
                    measured =
                        measured.max(item.bounds.h + item.style.margin[0] + item.style.margin[2]);
                    items += 1;
                }
                next = self.formatting_next(id, next)?;
            }
            let row_height = measured
                + if rows > 0 {
                    extra * (row + 1) / rows - extra * row / rows
                } else {
                    0
                };
            let mut left = x + border + s.padding[3] + offset;
            column = 0;
            while child != next {
                self.layout_step()?;
                let item = self.nodes[child as usize];
                if self.grid_item(child) {
                    let old = item.style;
                    let iw = item.bounds.w;
                    let specified_height =
                        old.height
                            .or(self.resolve_size(old.height_value, child, row_height)?);
                    let ih = if s.flex.align == 0
                        && specified_height.is_none()
                        && old.flex.margin_auto & 5 == 0
                    {
                        (row_height - old.margin[0] - old.margin[2]).max(0)
                    } else {
                        specified_height.unwrap_or(item.bounds.h)
                    };
                    let ih = ih
                        .min(old.max_height.unwrap_or(1_000_000))
                        .max(old.min_height.unwrap_or(0));
                    let cross_free = row_height - old.margin[0] - old.margin[2] - ih;
                    let iy = top
                        + old.margin[0]
                        + if old.flex.margin_auto & 5 != 0 {
                            if old.flex.margin_auto & 1 != 0 {
                                cross_free.max(0)
                                    / if old.flex.margin_auto & 4 != 0 { 2 } else { 1 }
                            } else {
                                0
                            }
                        } else {
                            match s.flex.align {
                                2 => cross_free,
                                3 => cross_free / 2,
                                _ => 0,
                            }
                        };
                    let ix = left
                        + old.margin[3]
                        + if old.flex.margin_auto & 8 != 0 {
                            (widths[column] - iw - old.margin[1] - old.margin[3]).max(0)
                                / if old.flex.margin_auto & 2 != 0 { 2 } else { 1 }
                        } else if old.flex.margin_auto & 10 != 0 {
                            0
                        } else {
                            let free = widths[column] - iw - old.margin[1] - old.margin[3];
                            match s.grid.justify {
                                2 => free,
                                3 => free / 2,
                                _ => 0,
                            }
                        };
                    self.nodes[child as usize].style.width = Some(iw);
                    self.nodes[child as usize].style.height = Some(ih);
                    self.nodes[child as usize].style.margin = [0; 4];
                    if old.display == 1 {
                        self.nodes[child as usize].style.display = 2;
                    }
                    let mut inside = Flow {
                        x: ix,
                        y: iy,
                        left: ix,
                        right: ix + iw.max(1),
                        line: 0,
                        space: false,
                        used_right: ix,
                        align: old.text_align,
                        paint_start: self.paint_count,
                    };
                    let result =
                        self.layout_node(child, &mut inside, metrics, interactive, depth + 1);
                    self.nodes[child as usize].style = old;
                    result?;
                    if old.position != 1 && old.transform.len == 0 {
                        self.nodes[child as usize].bounds = BoxRect {
                            x: ix,
                            y: iy,
                            w: iw,
                            h: ih,
                        };
                    }
                    if !layered {
                        column += 1;
                        left += widths[column - 1] + s.flex.gap[1];
                        if spaces > 0 {
                            left += free.max(0) * column as i32 / spaces
                                - free.max(0) * (column as i32 - 1) / spaces;
                        }
                    }
                }
                child = self.formatting_next(id, child)?;
            }
            top += row_height + s.flex.gap[0];
            row += 1;
        }
        self.paint_border(rect, &s, interactive)?;
        self.nodes[id as usize].bounds = rect;
        flow.y = y + height + s.margin[2];
        flow.x = flow.left;
        flow.line = 0;
        flow.space = false;
        flow.used_right = flow.used_right.max(x + width);
        Ok(())
    }
}
