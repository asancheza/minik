use super::layout::Flow;
use super::*;

fn stacking_key(nodes: &[Node], strings: &[u8], id: u16) -> Option<u32> {
    let n = nodes[id as usize];
    if n.style.display == 5 {
        return None;
    }
    let mut parent = n.parent;
    for _ in 0..32 {
        if parent == NONE || nodes[parent as usize].style.display != 5 {
            break;
        }
        parent = nodes[parent as usize].parent;
    }
    let item = parent != NONE && matches!(nodes[parent as usize].style.display, 3 | 4);
    let z = n
        .style
        .z_index
        .filter(|_| n.style.position != 0 || item)
        .or((n.style.position == 3
            || (n.style.transform.len != 0
                && super::transform::transformable(nodes, strings, id)))
        .then_some(0))?;
    Some(((u32::from(z) + 1) << 16) | u32::from(n.tree_order))
}

fn stacking_chain(
    nodes: &[Node],
    strings: &[u8],
    owner: u16,
    chain: &mut [u16; 32],
) -> (usize, u32) {
    let mut id = owner;
    let mut count = 0;
    let mut auto = 0;
    for _ in 0..32 {
        if id == NONE {
            break;
        }
        let n = nodes[id as usize];
        if stacking_key(nodes, strings, id).is_some() {
            chain[count] = id;
            count += 1;
        } else if count == 0 && auto == 0 && n.style.position != 0 && n.style.display != 5 {
            auto = (1 << 16) | u32::from(n.tree_order);
        }
        id = n.parent;
    }
    (count, auto)
}

pub(super) fn compare_deep_paints(
    nodes: &[Node],
    strings: &[u8],
    a: &Paint,
    b: &Paint,
) -> core::cmp::Ordering {
    let mut ac = [NONE; 32];
    let mut bc = [NONE; 32];
    let (mut an, aa) = stacking_chain(nodes, strings, a.owner, &mut ac);
    let (mut bn, ba) = stacking_chain(nodes, strings, b.owner, &mut bc);
    while an > 0 && bn > 0 && ac[an - 1] == bc[bn - 1] {
        an -= 1;
        bn -= 1;
    }
    let ak = if an > 0 {
        stacking_key(nodes, strings, ac[an - 1]).unwrap()
    } else {
        aa
    };
    let bk = if bn > 0 {
        stacking_key(nodes, strings, bc[bn - 1]).unwrap()
    } else {
        ba
    };
    ak.cmp(&bk).then_with(|| a.order.cmp(&b.order))
}

impl Engine<'_> {
    pub(super) fn containing_height(&self, id: u16) -> Result<Option<i32>, Error> {
        let parent = self.box_parent(id)?;
        Ok(
            if parent == NONE || self.text(self.nodes[id as usize].tag) == "html" {
                Some(self.viewport_height)
            } else {
                self.nodes[parent as usize].style.height
            },
        )
    }

    fn enter_stacking(&mut self, node: u16) -> Result<(), Error> {
        let n = &self.nodes[node as usize];
        let style = &n.style;
        if n.first == NONE
            && n.text.len == 0
            && style.background.is_none()
            && style.border == 0
            && !matches!(self.text(n.tag), "img" | "svg" | "video")
        {
            return Ok(());
        }
        let parent = self.box_parent(node)?;
        let item_context = style.z_index.is_some()
            && parent != NONE
            && matches!(self.nodes[parent as usize].style.display, 3 | 4);
        let transformed = style.transform.len != 0
            && super::transform::transformable(self.nodes, self.strings, node);
        if (style.position != 0 || item_context || transformed) && style.display != 5 {
            if let Some(z) = style
                .z_index
                .filter(|_| style.position != 0 || item_context)
                .or((style.position == 3 || transformed).then_some(0))
            {
                if self.stacking_depth >= 4 {
                    self.deep_stacking = true;
                    self.paint_stacking = self.context_stacking;
                } else {
                    let segment = ((u128::from(z) + 1) << 16)
                        | u128::from(self.nodes[node as usize].tree_order);
                    self.paint_stacking = self.context_stacking
                        | segment << (96 - u32::from(self.stacking_depth) * 32);
                    self.context_stacking = self.paint_stacking;
                }
                self.stacking_depth += 1;
            } else if self.stacking_depth < 4 {
                // Auto-positioned descendants participate in, but do not isolate, this context.
                let segment = (1u128 << 16) | u128::from(self.nodes[node as usize].tree_order);
                self.paint_stacking =
                    self.context_stacking | segment << (96 - u32::from(self.stacking_depth) * 32);
            } else {
                self.deep_stacking = true;
                self.paint_stacking = self.context_stacking;
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn static_anchor(&self, id: u16, flow: &Flow, metrics: Metrics) -> Result<BoxRect, Error> {
        let style = self.nodes[id as usize].style;
        let inline = matches!(style.display, 1 | 6);
        let space = if inline && flow.space {
            (metrics.scalar(style, self.text(style.font_family), ' ')? + 32) / 64
        } else {
            0
        };
        Ok(BoxRect {
            x: if inline { flow.x + space } else { flow.left },
            y: flow.y + if inline { 0 } else { flow.line },
            w: 0,
            h: 0,
        })
    }

    pub(super) fn layout_node(
        &mut self,
        id: u16,
        flow: &mut Flow,
        metrics: Metrics,
        interactive: u16,
        depth: usize,
    ) -> Result<(), Error> {
        if depth >= 32 {
            return Err(Error::Depth);
        }
        let style = self.nodes[id as usize].style;
        if style.display != 0 && style.display != 5 && style.position >= 2 {
            self.layout_step()?;
            // Retain the normal-flow static-position anchor without consuming space.
            self.nodes[id as usize].bounds = self.static_anchor(id, flow, metrics)?;
            return Ok(());
        }
        // Conservative native frame charges leave 16 KiB for the host/runtime.
        let charge = match style.display {
            3 => 3584,
            4 => 3584,
            _ => 1920,
        };
        if self.layout_stack + charge > 48 * 1024 {
            return Err(Error::LayoutStack);
        }
        self.layout_stack += charge;
        let result = self.layout_regular(id, flow, metrics, interactive, depth);
        self.layout_stack -= charge;
        if result.is_err() && self.layout_error_node == NONE {
            self.layout_error_node = id;
        }
        result
    }

    #[inline(never)]
    fn prepare_regular(
        &mut self,
        id: u16,
        flow: &Flow,
    ) -> Result<(i32, i32, Option<i32>, Option<i32>), Error> {
        if [flow.x, flow.y, flow.left, flow.right]
            .iter()
            .any(|v| !(-1_000_000..=1_000_000).contains(v))
        {
            return Err(Error::LayoutSize);
        }
        let old = self.nodes[id as usize].style;
        if old.overflow.contains(&4)
            && !self.viewport_scrolling(id)
            && (matches!(old.display, 2..=4) || old.position >= 2)
        {
            return Err(Error::OverflowSizing);
        }
        let mut resolved_width = old.width;
        let mut resolved_height = old.height;
        let width = flow.right - flow.left;
        if old.width.is_none()
            && old.width_value.len != 0
            && !((self.measuring == 1 || self.measuring == 2)
                && self.text(old.width_value).contains('%'))
        {
            resolved_width = self
                .resolve_size(old.width_value, id, width)?
                .map(|v| v.max(0));
        }
        if let Some(max) = old.max_width {
            resolved_width = Some(resolved_width.unwrap_or(width).min(max));
        }
        let parent_height = self.containing_height(id)?;
        if old.height.is_none() && old.height_value.len != 0 {
            let text = self.text(old.height_value);
            if !text.contains('%') || parent_height.is_some() {
                resolved_height = self
                    .resolve_size(old.height_value, id, parent_height.unwrap_or(0))?
                    .map(|v| v.max(0));
            }
        }
        if let Some(max) = old.max_height {
            resolved_height = resolved_height.map(|h| h.min(max));
        }
        let mut dx = 0;
        let mut dy = 0;
        if old.position == 1 {
            dx = self
                .resolve_size(old.inset[3], id, width)?
                .or(self.resolve_size(old.inset[1], id, width)?.map(|v| -v))
                .unwrap_or(0);
            let vertical =
                |s: Span| s.len != 0 && (!self.text(s).contains('%') || parent_height.is_some());
            let top = if vertical(old.inset[0]) {
                self.resolve_size(old.inset[0], id, parent_height.unwrap_or(0))?
            } else {
                None
            };
            let bottom = if vertical(old.inset[2]) {
                self.resolve_size(old.inset[2], id, parent_height.unwrap_or(0))?
            } else {
                None
            };
            dy = top.or(bottom.map(|v| -v)).unwrap_or(0);
        }
        self.enter_stacking(id)?;
        self.nodes[id as usize].style.width = resolved_width;
        self.nodes[id as usize].style.height = resolved_height;
        Ok((dx, dy, old.width, old.height))
    }

    fn layout_regular(
        &mut self,
        id: u16,
        flow: &mut Flow,
        metrics: Metrics,
        interactive: u16,
        depth: usize,
    ) -> Result<(), Error> {
        self.nodes[id as usize].bounds_ready &= 4;
        if self.nodes[id as usize].style.display == 5 {
            if self.nodes[id as usize].style.position >= 2
                && self.nodes[id as usize].style.overflow.contains(&4)
            {
                return Err(Error::OverflowSizing);
            }
            if [flow.x, flow.y, flow.left, flow.right]
                .iter()
                .any(|v| !(-1_000_000..=1_000_000).contains(v))
            {
                return Err(Error::LayoutSize);
            }
            return self.layout_node_contents(id, flow, metrics, interactive, depth);
        }
        let key = (
            self.paint_stacking,
            self.context_stacking,
            self.stacking_depth,
        );
        let (dx, dy, old_width, old_height) = self.prepare_regular(id, flow)?;
        let owner = self.paint_owner;
        let first_paint = self.paint_count;
        self.paint_owner = id;
        let mut shifted = *flow;
        shifted.x += dx;
        shifted.left += dx;
        shifted.right += dx;
        shifted.used_right += dx;
        shifted.y += dy;
        let result = self.layout_node_contents(id, &mut shifted, metrics, interactive, depth);
        self.nodes[id as usize].style.width = old_width;
        self.nodes[id as usize].style.height = old_height;
        self.paint_owner = owner;
        self.paint_stacking = key.0;
        self.context_stacking = key.1;
        self.stacking_depth = key.2;
        result?;
        if self.measuring == 0 {
            self.nodes[id as usize].bounds_ready |= 3 | u8::from(self.fixed_paint) << 3;
        }
        let bounds = self.nodes[id as usize].bounds;
        if [
            i64::from(bounds.x),
            i64::from(bounds.y),
            i64::from(bounds.x) + i64::from(bounds.w),
            i64::from(bounds.y) + i64::from(bounds.h),
        ]
        .iter()
        .any(|v| !(-1_000_000..=1_000_000).contains(v))
        {
            return Err(Error::LayoutSize);
        }
        shifted.x -= dx;
        shifted.left -= dx;
        shifted.right -= dx;
        shifted.used_right -= dx;
        shifted.y -= dy;
        *flow = shifted;
        self.translate_box(id, first_paint)?;
        Ok(())
    }

    pub(super) fn layout_positioned_tree(
        &mut self,
        id: u16,
        containing: BoxRect,
        fixed_containing: Option<BoxRect>,
        metrics: Metrics,
        depth: usize,
    ) -> Result<(), Error> {
        if self.nodes[id as usize].bounds_ready & 4 == 0 {
            return Ok(());
        }
        self.layout_step()?;
        if depth >= 32 {
            return Err(Error::Depth);
        }
        if self.nodes[id as usize].style.display == 0 {
            return Ok(());
        }
        if self.layout_stack + 1536 > 48 * 1024 {
            return Err(Error::LayoutStack);
        }
        self.layout_stack += 1536;
        let state = (
            self.fixed_paint,
            self.paint_stacking,
            self.context_stacking,
            self.stacking_depth,
        );
        let result = match self.enter_stacking(id) {
            Ok(()) => self
                .positioned_contents(id, containing, fixed_containing, metrics, depth)
                .and_then(|()| {
                    self.positioned_children(id, containing, fixed_containing, metrics, depth)
                }),
            Err(error) => Err(error),
        };
        self.fixed_paint = state.0;
        self.paint_stacking = state.1;
        self.context_stacking = state.2;
        self.stacking_depth = state.3;
        self.layout_stack -= 1536;
        if result.is_err() && self.layout_error_node == NONE {
            self.layout_error_node = id;
        }
        result
    }

    #[inline(never)]
    fn positioned_contents(
        &mut self,
        id: u16,
        containing: BoxRect,
        fixed_containing: Option<BoxRect>,
        metrics: Metrics,
        depth: usize,
    ) -> Result<(), Error> {
        let node = self.nodes[id as usize];
        let mut s = node.style;
        if s.display == 5 {
            s.position = 0;
        }
        let containing = if s.position == 3 {
            if let Some(rect) = fixed_containing {
                rect
            } else {
                self.fixed_paint = true;
                BoxRect {
                    x: 0,
                    y: 0,
                    w: self.viewport_width,
                    h: self.viewport_height,
                }
            }
        } else {
            containing
        };
        if s.position >= 2 {
            let left = self.resolve_size(s.inset[3], id, containing.w)?;
            let right = self.resolve_size(s.inset[1], id, containing.w)?;
            let top = self.resolve_size(s.inset[0], id, containing.h)?;
            let bottom = self.resolve_size(s.inset[2], id, containing.h)?;
            let parent = self.box_parent(id)?;
            if parent != NONE
                && self.nodes[parent as usize].style.display == 4
                && ((left.is_none() && right.is_none()) || (top.is_none() && bottom.is_none()))
            {
                return Err(Error::PositionSizing);
            }
            let mut used = s;
            used.position = 0;
            used.z_index = None;
            used.transform = Span::default();
            if used.display == 1 {
                used.display = 2;
            }
            used.width = s
                .width
                .or(self.resolve_size(s.width_value, id, containing.w)?)
                .map(|w| w.max(0));
            used.height = s
                .height
                .or(self.resolve_size(s.height_value, id, containing.h)?)
                .map(|h| h.max(0));
            if used.width.is_none() {
                if let (Some(left), Some(right)) = (left, right) {
                    used.width =
                        Some((containing.w - left - right - s.margin[1] - s.margin[3]).max(0));
                } else {
                    // The existing measured inline/block subset supplies real shrink-to-fit sizes.
                    self.nodes[id as usize].style = used;
                    let max = self.flex_measure(id, 16384, 1, metrics, depth);
                    let min = if max.is_ok() {
                        self.flex_measure(id, 1, 2, metrics, depth)
                    } else {
                        max
                    };
                    self.nodes[id as usize].style = s;
                    let available = containing.w
                        - left.unwrap_or(0)
                        - right.unwrap_or(0)
                        - s.margin[1]
                        - s.margin[3];
                    used.width = Some(min?.w.max(available).min(max?.w).max(0));
                }
            }
            if let Some(max) = s.max_width {
                used.width = used.width.map(|w| w.min(max));
            }
            if used.height.is_none() {
                if let (Some(top), Some(bottom)) = (top, bottom) {
                    used.height =
                        Some((containing.h - top - bottom - s.margin[0] - s.margin[2]).max(0));
                } else if bottom.is_some() {
                    self.nodes[id as usize].style = used;
                    let measured =
                        self.flex_measure(id, used.width.unwrap_or(1), 3, metrics, depth);
                    self.nodes[id as usize].style = s;
                    used.height = Some(measured?.h);
                }
            }
            if let Some(max) = s.max_height {
                used.height = used.height.map(|h| h.min(max));
            }
            if let Some(min) = s.min_height {
                used.height = used.height.map(|h| h.max(min));
            }
            let static_flex = (parent != NONE && self.nodes[parent as usize].style.display == 3)
                .then_some(parent);
            let static_height = if let Some(parent) = static_flex {
                let flex = self.nodes[parent as usize].style.flex;
                let needs_height = (flex.direction & 1 == 0 && [2, 3].contains(&flex.align))
                    || (flex.direction & 1 != 0
                        && ([1, 2, 4, 5, 7].contains(&flex.justify) || flex.direction >= 2));
                if top.is_none() && bottom.is_none() && needs_height && used.height.is_none() {
                    self.nodes[id as usize].style = used;
                    let measured =
                        self.flex_measure(id, used.width.unwrap_or(1), 3, metrics, depth);
                    self.nodes[id as usize].style = s;
                    Some(measured?.h)
                } else {
                    used.height
                }
            } else {
                used.height
            };
            let mut x = left.map(|v| containing.x + v).unwrap_or_else(|| {
                right
                    .map(|v| {
                        containing.x + containing.w
                            - v
                            - used.width.unwrap_or(0)
                            - s.margin[1]
                            - s.margin[3]
                    })
                    .unwrap_or(node.bounds.x)
            });
            let mut y = top.map(|v| containing.y + v).unwrap_or_else(|| {
                bottom
                    .map(|v| {
                        containing.y + containing.h
                            - v
                            - used.height.unwrap_or(0)
                            - s.margin[0]
                            - s.margin[2]
                    })
                    .unwrap_or(node.bounds.y)
            });
            if let Some(parent) = static_flex {
                let parent = self.nodes[parent as usize];
                let ps = parent.style;
                let border = ps.border.min(64);
                let free_x = parent.bounds.w
                    - 2 * border
                    - ps.padding[1]
                    - ps.padding[3]
                    - used.width.unwrap_or(0)
                    - s.margin[1]
                    - s.margin[3];
                let free_y = parent.bounds.h
                    - 2 * border
                    - ps.padding[0]
                    - ps.padding[2]
                    - static_height.unwrap_or(0)
                    - s.margin[0]
                    - s.margin[2];
                let main = |free: i32| {
                    match ps.flex.justify {
                        6 => return 0,
                        7 => return free,
                        _ => {}
                    }
                    let offset = match ps.flex.justify {
                        1 => free,
                        2 => free / 2,
                        4 | 5 => free.max(0) / 2,
                        _ => 0,
                    };
                    if ps.flex.direction >= 2 {
                        free - offset
                    } else {
                        offset
                    }
                };
                let cross = |free: i32| match ps.flex.align {
                    2 => free,
                    3 => free / 2,
                    _ => 0,
                };
                if left.is_none() && right.is_none() {
                    x = parent.bounds.x
                        + border
                        + ps.padding[3]
                        + if ps.flex.direction & 1 == 0 {
                            main(free_x)
                        } else {
                            cross(free_x)
                        };
                }
                if top.is_none() && bottom.is_none() {
                    y = parent.bounds.y
                        + border
                        + ps.padding[0]
                        + if ps.flex.direction & 1 == 0 {
                            cross(free_y)
                        } else {
                            main(free_y)
                        };
                }
            }
            if let (Some(left), Some(right)) = (left, right) {
                if s.flex.margin_auto & 8 != 0 {
                    x += (containing.w
                        - left
                        - right
                        - used.width.unwrap_or(0)
                        - s.margin[1]
                        - s.margin[3])
                        .max(0)
                        / if s.flex.margin_auto & 2 != 0 { 2 } else { 1 };
                }
            }
            if let (Some(top), Some(bottom)) = (top, bottom) {
                if s.flex.margin_auto & 1 != 0 {
                    y += (containing.h
                        - top
                        - bottom
                        - used.height.unwrap_or(0)
                        - s.margin[0]
                        - s.margin[2])
                        .max(0)
                        / if s.flex.margin_auto & 4 != 0 { 2 } else { 1 };
                }
            }
            self.nodes[id as usize].style = used;
            let mut flow = Flow {
                x,
                y,
                left: x,
                right: x + used.width.unwrap_or(1) + s.margin[1] + s.margin[3],
                line: 0,
                space: false,
                used_right: x,
                align: used.text_align,
                paint_start: self.paint_count,
            };
            let first_paint = self.paint_count;
            let result = self.layout_node(id, &mut flow, metrics, NONE, depth);
            self.nodes[id as usize].style = s;
            result?;
            self.translate_box(id, first_paint)?;
            if s.position == 3 && fixed_containing.is_none() {
                self.nodes[id as usize].bounds_ready |= 16;
            }
        }
        Ok(())
    }

    #[inline(never)]
    fn positioned_children(
        &mut self,
        id: u16,
        containing: BoxRect,
        fixed_containing: Option<BoxRect>,
        metrics: Metrics,
        depth: usize,
    ) -> Result<(), Error> {
        let s = &self.nodes[id as usize].style;
        let transformed =
            s.transform.len != 0 && super::transform::transformable(self.nodes, self.strings, id);
        let own_containing = if (s.display != 5 && s.position != 0) || transformed {
            let rect = self.nodes[id as usize].bounds;
            let border = s.border.min(64);
            BoxRect {
                x: rect.x + border,
                y: rect.y + border,
                w: (rect.w - 2 * border).max(0),
                h: (rect.h - 2 * border).max(0),
            }
        } else {
            containing
        };
        let fixed_containing = if transformed {
            Some(own_containing)
        } else {
            fixed_containing
        };
        let mut child = self.nodes[id as usize].first;
        while child != NONE {
            self.layout_positioned_tree(
                child,
                own_containing,
                fixed_containing,
                metrics,
                depth + 1,
            )?;
            child = self.nodes[child as usize].next;
        }
        Ok(())
    }

    /// Viewport clipping without changing the original glyph/image paint origin.
    fn viewport_scrolling(&self, id: u16) -> bool {
        let n = &self.nodes[id as usize];
        if n.style.position >= 2 {
            return false;
        }
        match self.text(n.tag) {
            "html" => n.parent == 0,
            "body" => {
                id == 0
                    || n.parent == 0
                    || n.parent != NONE
                        && self.text(self.nodes[n.parent as usize].tag) == "html"
                        && self.nodes[n.parent as usize].style.overflow == [0, 0]
            }
            _ => false,
        }
    }
    pub fn paint_clip(&self, paint: &Paint, scroll: i32) -> Option<BoxRect> {
        self.paint_clip_inner(paint, scroll, true, false)
            .map(|mut rect| {
                if !paint.fixed {
                    rect.x -= self.scroll_x;
                }
                rect
            })
    }

    #[inline(never)]
    pub(super) fn horizontal_extent(&self) -> i32 {
        let right = |paint: &Paint| {
            let clip = self.paint_clip_inner(paint, 0, true, false);
            clip.map_or(paint.rect.x + paint.rect.w, |r| {
                (paint.rect.x + paint.rect.w).min(r.x + r.w)
            })
        };
        let mut width = self.viewport_width;
        for (index, node) in self.nodes[..self.count].iter().enumerate() {
            if node.bounds_ready & 1 == 0
                || node.bounds_ready & 8 != 0
                || node.style.display == 0
                || node.style.display == 5
            {
                continue;
            }
            width = width.max(right(&Paint {
                owner: index as u16,
                rect: BoxRect {
                    w: node.bounds.w + node.style.margin[1].max(0),
                    ..node.bounds
                },
                ..Paint::EMPTY
            }));
        }
        for paint in &self.paints[..self.paint_count] {
            if !paint.fixed {
                width = width.max(right(paint));
            }
        }
        width.min(1_000_000)
    }

    pub(super) fn paint_bottom(&self, paint: &Paint) -> Option<i32> {
        let bottom = |original| {
            let offset = if original {
                self.nodes[paint.owner as usize].visual_offset
            } else {
                [0; 2]
            };
            let rect = BoxRect {
                x: paint.rect.x - offset[0],
                y: paint.rect.y - offset[1],
                ..paint.rect
            };
            let clip = self.paint_clip_inner(paint, 0, true, original);
            let left = clip.map_or(rect.x, |r| rect.x.max(r.x));
            let top = clip.map_or(rect.y, |r| rect.y.max(r.y));
            let right = clip.map_or(rect.x + rect.w, |r| (rect.x + rect.w).min(r.x + r.w));
            let bottom = clip.map_or(rect.y + rect.h, |r| (rect.y + rect.h).min(r.y + r.h));
            (right > left && bottom > top).then_some(bottom)
        };
        bottom(false).into_iter().chain(bottom(true)).max()
    }

    fn paint_clip_inner(
        &self,
        paint: &Paint,
        scroll: i32,
        auto: bool,
        original: bool,
    ) -> Option<BoxRect> {
        let mut node = paint.owner;
        let mut clipped: Option<BoxRect> = None;
        let mut escapes_overflow = false;
        for _ in 0..32 {
            if node == NONE {
                break;
            }
            let n = self.nodes[node as usize];
            let ox = if original { n.visual_offset[0] } else { 0 };
            let oy = if original { n.visual_offset[1] } else { 0 };
            if n.style.display != 5
                && (n.style.position != 0
                    || (n.style.transform.len != 0
                        && super::transform::transformable(self.nodes, self.strings, node)))
            {
                escapes_overflow = false;
            }
            let overflow_box = matches!(n.style.display, 2..=4 | 6) || n.style.position >= 2;
            let own_decoration = paint.owner == node && !paint.image && paint.text.len == 0;
            if overflow_box && !own_decoration && !escapes_overflow && n.bounds_ready != 0 {
                let mut rect = BoxRect {
                    x: -1_000_000,
                    y: -1_000_000,
                    w: 2_000_000,
                    h: 2_000_000,
                };
                let mut constrained = false;
                let border = n.style.border.min(64);
                if n.style.overflow[0] != 0
                    && (auto || n.style.overflow[0] != 3)
                    && !(n.style.overflow[0] >= 3 && self.viewport_scrolling(node))
                    && n.bounds_ready & 1 != 0
                {
                    rect.x = n.bounds.x - ox + border;
                    rect.w = (n.bounds.w - 2 * border).max(0);
                    constrained = true;
                }
                if n.style.overflow[1] != 0
                    && (auto || n.style.overflow[1] != 3)
                    && !(n.style.overflow[1] >= 3 && self.viewport_scrolling(node))
                    && n.bounds_ready & 2 != 0
                {
                    rect.y = (n.bounds.y - oy + border).saturating_sub(if paint.fixed {
                        0
                    } else {
                        scroll
                    });
                    rect.h = (n.bounds.h - 2 * border).max(0);
                    constrained = true;
                }
                if constrained {
                    clipped = Some(if let Some(previous) = clipped {
                        let x = previous.x.max(rect.x);
                        let y = previous.y.max(rect.y);
                        BoxRect {
                            x,
                            y,
                            w: ((previous.x + previous.w).min(rect.x + rect.w) - x).max(0),
                            h: ((previous.y + previous.h).min(rect.y + rect.h) - y).max(0),
                        }
                    } else {
                        rect
                    });
                }
            }
            if n.style.display != 5 && n.style.position >= 2 && n.style.clip[0] != 0 {
                let edge = |side: usize, auto| {
                    if n.style.clip[side] == u16::MAX {
                        auto
                    } else {
                        i32::from(n.style.clip[side]) - 4097
                    }
                };
                let left = edge(3, 0);
                let top = edge(0, 0);
                let rect = BoxRect {
                    x: n.bounds.x - ox + left,
                    y: (n.bounds.y - oy + top).saturating_sub(if paint.fixed { 0 } else { scroll }),
                    w: (edge(1, n.bounds.w) - left).max(0),
                    h: (edge(2, n.bounds.h) - top).max(0),
                };
                clipped = Some(if let Some(previous) = clipped {
                    let x = previous.x.max(rect.x);
                    let y = previous.y.max(rect.y);
                    BoxRect {
                        x,
                        y,
                        w: ((previous.x + previous.w).min(rect.x + rect.w) - x).max(0),
                        h: ((previous.y + previous.h).min(rect.y + rect.h) - y).max(0),
                    }
                } else {
                    rect
                });
            }
            if paint.fixed && n.bounds_ready & 16 != 0 {
                break;
            }
            if n.style.display != 5 && n.style.position >= 2 {
                escapes_overflow = true;
            }
            node = n.parent;
        }
        clipped
    }

    pub(super) fn scrolling_overflow(&self) -> Option<u16> {
        for (index, n) in self.nodes[..self.count].iter().enumerate() {
            if n.bounds_ready & 3 == 3
                && n.style.display != 0
                && n.style.display != 5
                && n.tag.len != 0
            {
                let p = Paint {
                    owner: index as u16,
                    rect: BoxRect {
                        w: n.bounds.w + n.style.margin[1].max(0),
                        h: n.bounds.h + n.style.margin[2].max(0),
                        ..n.bounds
                    },
                    fixed: n.bounds_ready & 8 != 0,
                    ..Paint::EMPTY
                };
                if let Some(id) = self.scroll_for_paint(&p) {
                    return Some(id);
                }
            }
        }
        for p in &self.paints[..self.paint_count] {
            if let Some(id) = self.scroll_for_paint(p) {
                return Some(id);
            }
        }
        None
    }

    fn scroll_for_paint(&self, paint: &Paint) -> Option<u16> {
        self.scroll_for_geometry(paint, false)
            .or_else(|| self.scroll_for_geometry(paint, true))
    }

    fn scroll_for_geometry(&self, paint: &Paint, original: bool) -> Option<u16> {
        let offset = if original {
            self.nodes[paint.owner as usize].visual_offset
        } else {
            [0; 2]
        };
        let rect = BoxRect {
            x: paint.rect.x - offset[0],
            y: paint.rect.y - offset[1],
            ..paint.rect
        };
        let clip = self.paint_clip_inner(paint, 0, false, original);
        let right = clip.map_or(rect.x + rect.w, |r| (rect.x + rect.w).min(r.x + r.w));
        let bottom = clip.map_or(rect.y + rect.h, |r| (rect.y + rect.h).min(r.y + r.h));
        if right <= clip.map_or(rect.x, |r| rect.x.max(r.x))
            || bottom <= clip.map_or(rect.y, |r| rect.y.max(r.y))
        {
            return None;
        }
        let mut id = paint.owner;
        let mut escapes = false;
        for _ in 0..32 {
            if id == NONE {
                break;
            }
            let n = self.nodes[id as usize];
            let offset = if original { n.visual_offset } else { [0; 2] };
            if n.style.display != 5
                && (n.style.position != 0
                    || (n.style.transform.len != 0
                        && super::transform::transformable(self.nodes, self.strings, id)))
            {
                escapes = false;
            }
            if id != paint.owner && !escapes && n.style.display != 5 {
                let border = n.style.border.min(64);
                if (n.style.overflow[0] == 3
                    && !self.viewport_scrolling(id)
                    && n.bounds_ready & 1 != 0
                    && right > n.bounds.x - offset[0] + n.bounds.w - border)
                    || (n.style.overflow[1] == 3
                        && !self.viewport_scrolling(id)
                        && n.bounds_ready & 2 != 0
                        && bottom > n.bounds.y - offset[1] + n.bounds.h - border)
                {
                    return Some(id);
                }
            }
            if paint.fixed && n.bounds_ready & 16 != 0 {
                break;
            }
            if n.style.display != 5 && n.style.position >= 2 {
                escapes = true;
            }
            id = n.parent;
        }
        None
    }
}
