use super::layout::Flow;
use super::*;

impl Engine<'_> {
    fn grid_item(&self, id: u16) -> bool {
        let item = self.nodes[id as usize];
        item.style.display != 0 && !(item.tag.len == 0 && self.text(item.text).trim().is_empty())
    }

    fn grid_row(
        &mut self,
        first: u16,
        widths: &[i32; 4],
        count: usize,
        metrics: Metrics,
        depth: usize,
    ) -> Result<(u16, i32), Error> {
        let mut child = first;
        let mut column = 0;
        let mut height = 0;
        while child != NONE && column < count {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if self.grid_item(child) {
                if item.style.grid.unsupported != 0 {
                    return Err(Error::GridSizing);
                }
                let margins = item.style.margin;
                let old = item.style;
                let item_width = old
                    .width
                    .unwrap_or((widths[column] - margins[1] - margins[3]).max(0));
                self.nodes[child as usize].style.width = Some(item_width);
                if old.display == 1 {
                    self.nodes[child as usize].style.display = 2;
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
                self.nodes[child as usize].bounds = measured;
                height = height.max(measured.h + margins[0] + margins[2]);
                column += 1;
            }
            child = item.next;
        }
        Ok((child, height))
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
        let s = node.style;
        if s.grid.unsupported != 0
            || s.flex.unsupported != 0
            || ((self.measuring == 1 || self.measuring == 2) && s.width.is_none())
        {
            return Err(Error::GridSizing);
        }
        if flow.line > 0 {
            flow.newline();
        }
        let count = usize::from(s.grid.count);
        if count == 0 || count > 4 {
            return Err(Error::GridSizing);
        }
        let x = flow.left + s.margin[3];
        let y = flow.y + s.margin[0];
        let border = s.border.min(64);
        let horizontal = s.padding[1] + s.padding[3] + 2 * border;
        let vertical = s.padding[0] + s.padding[2] + 2 * border;
        let width = s
            .width
            .unwrap_or(flow.right - x - s.margin[1])
            .max(horizontal);
        let available = (width - horizontal - s.flex.gap[1] * (count as i32 - 1)).max(0);
        let mut widths = [0; 4];
        let mut minimums = [0; 4];
        let mut column = 0;
        let mut child = node.first;
        while child != NONE {
            self.layout_step()?;
            let item = self.nodes[child as usize];
            if self.grid_item(child) {
                if item.style.grid.unsupported != 0 {
                    return Err(Error::GridSizing);
                }
                if s.grid.columns[column] == i32::MIN
                    || (s.grid.columns[column] < 0 && item.style.flex.min_zero & 1 == 0)
                {
                    let minimum = self.flex_measure(child, 1, 2, metrics, depth + 1)?.w;
                    minimums[column] =
                        minimums[column].max(minimum + item.style.margin[1] + item.style.margin[3]);
                }
                column = (column + 1) % count;
            }
            child = item.next;
        }
        let mut remaining = available;
        let mut weight = 0;
        let mut active = 0u8;
        for i in 0..count {
            if s.grid.columns[i] >= 0 || s.grid.columns[i] == i32::MIN {
                widths[i] = if s.grid.columns[i] == i32::MIN {
                    minimums[i]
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
            1 => free,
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
        child = node.first;
        while child != NONE {
            let (next, height) = self.grid_row(child, &widths, count, metrics, depth)?;
            if height != 0 || next != NONE || rows == 0 {
                natural += height;
                rows += 1;
            }
            child = next;
        }
        natural += s.flex.gap[0] * (rows - 1).max(0);
        let height = s.height.unwrap_or(natural + vertical).max(vertical);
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
                node: interactive,
                ..Paint::EMPTY
            })?;
        }
        let extra = (height - vertical - natural).max(0);
        let mut row = 0;
        let mut top = y + border + s.padding[0];
        child = node.first;
        while child != NONE {
            let (next, measured) = self.grid_row(child, &widths, count, metrics, depth)?;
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
                    let iw = old
                        .width
                        .unwrap_or((widths[column] - old.margin[1] - old.margin[3]).max(0));
                    let ih = if s.flex.align == 0 && old.height.is_none() {
                        (row_height - old.margin[0] - old.margin[2]).max(0)
                    } else {
                        old.height.unwrap_or(item.bounds.h)
                    };
                    let cross_free = row_height - old.margin[0] - old.margin[2] - ih;
                    let iy = top
                        + old.margin[0]
                        + match s.flex.align {
                            2 => cross_free,
                            3 => cross_free / 2,
                            _ => 0,
                        };
                    let ix = left + old.margin[3];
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
                    };
                    let result =
                        self.layout_node(child, &mut inside, metrics, interactive, depth + 1);
                    self.nodes[child as usize].style = old;
                    result?;
                    self.nodes[child as usize].bounds = BoxRect {
                        x: ix,
                        y: iy,
                        w: iw,
                        h: ih,
                    };
                    column += 1;
                    left += widths[column - 1] + s.flex.gap[1];
                    if spaces > 0 {
                        left += free.max(0) * column as i32 / spaces
                            - free.max(0) * (column as i32 - 1) / spaces;
                    }
                }
                child = item.next;
            }
            top += row_height + s.flex.gap[0];
            row += 1;
        }
        if border > 0 {
            for edge in [
                BoxRect { h: border, ..rect },
                BoxRect {
                    y: y + height - border,
                    h: border,
                    ..rect
                },
                BoxRect { w: border, ..rect },
                BoxRect {
                    x: x + width - border,
                    w: border,
                    ..rect
                },
            ] {
                self.paint(Paint {
                    rect: edge,
                    color: s.border_color,
                    node: interactive,
                    ..Paint::EMPTY
                })?;
            }
        }
        self.nodes[id as usize].bounds = rect;
        flow.y = y + height + s.margin[2];
        flow.x = flow.left;
        flow.line = 0;
        flow.space = false;
        flow.used_right = flow.used_right.max(x + width);
        Ok(())
    }
}
