use super::*;

pub(super) fn transformable(nodes: &[Node], strings: &[u8], id: u16) -> bool {
    let n = nodes[id as usize];
    if matches!(n.style.display, 0 | 5) {
        return false;
    }
    if matches!(n.style.display, 2..=4) || n.style.position >= 2 {
        return true;
    }
    if matches!(
        &strings[n.tag.start as usize..(n.tag.start + n.tag.len) as usize],
        b"img" | b"svg" | b"video"
    ) {
        return true;
    }
    let mut parent = n.parent;
    for _ in 0..32 {
        if parent == NONE || nodes[parent as usize].style.display != 5 {
            break;
        }
        parent = nodes[parent as usize].parent;
    }
    parent != NONE && matches!(nodes[parent as usize].style.display, 3 | 4)
}

fn number(value: &str) -> bool {
    let value = value.strip_prefix(['-', '+']).unwrap_or(value);
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    !value.is_empty()
        && !(whole.is_empty() && fraction.is_empty())
        && (!value.contains('.') || !fraction.is_empty())
        && whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
}

fn coefficient(value: &str, one: bool) -> bool {
    if !number(value) {
        return false;
    }
    if one && value.starts_with('-') {
        return false;
    }
    let value = value.strip_prefix(['-', '+']).unwrap_or(value);
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    whole.trim_start_matches('0') == if one { "1" } else { "" }
        && fraction.bytes().all(|b| b == b'0')
}

fn translations(
    mut value: &str,
    mut emit: impl FnMut(&str, &str, bool) -> Option<()>,
) -> Option<usize> {
    let mut count = 0;
    while !value.trim().is_empty() {
        if count == 8 {
            return None;
        }
        value = value.trim();
        let open = value.find('(')?;
        let name = &value[..open];
        if !name.bytes().all(|b| b.is_ascii_alphanumeric()) {
            return None;
        }
        let mut nesting = 1usize;
        let mut close = None;
        for (at, byte) in value.bytes().enumerate().skip(open + 1) {
            match byte {
                b'(' => {
                    nesting += 1;
                    if nesting > 9 {
                        return None;
                    }
                }
                b')' => {
                    nesting -= 1;
                    if nesting == 0 {
                        close = Some(at);
                        break;
                    }
                }
                _ => {}
            }
        }
        let close = close?;
        let mut args = value[open + 1..close].split(',').map(str::trim);
        let first = args.next()?;
        let second = args.next();
        if name.eq_ignore_ascii_case("translate") {
            if args.next().is_some() {
                return None;
            }
            emit(first, second.unwrap_or("0"), false)?;
        } else if name.eq_ignore_ascii_case("translateX") || name.eq_ignore_ascii_case("translateY")
        {
            if second.is_some() {
                return None;
            }
            if name.eq_ignore_ascii_case("translateX") {
                emit(first, "0", false)?;
            } else {
                emit("0", first, false)?;
            }
        } else if name.eq_ignore_ascii_case("translateZ") {
            if second.is_some() || !coefficient(first.strip_suffix("px").unwrap_or(first), false) {
                return None;
            }
            emit("0", "0", false)?;
        } else if name.eq_ignore_ascii_case("translate3d") {
            let z = args.next()?;
            if args.next().is_some() || !coefficient(z.strip_suffix("px").unwrap_or(z), false) {
                return None;
            }
            emit(first, second?, false)?;
        } else if name.eq_ignore_ascii_case("matrix") {
            if !coefficient(first, true)
                || !coefficient(second?, false)
                || !coefficient(args.next()?, false)
                || !coefficient(args.next()?, true)
            {
                return None;
            }
            let x = args.next()?;
            let y = args.next()?;
            if args.next().is_some() || !number(x) || !number(y) {
                return None;
            }
            emit(x, y, true)?;
        } else {
            return None;
        }
        value = &value[close + 1..];
        count += 1;
    }
    (count > 0).then_some(count)
}

impl Engine<'_> {
    pub(super) fn transform_span(&self, value: &str) -> Option<Span> {
        translations(value, |x, y, numeric| {
            for v in [x, y] {
                if !numeric && number(v) && !coefficient(v, false) {
                    return None;
                }
                if v != "0" {
                    self.dimension_span(v)?;
                }
            }
            Some(())
        })?;
        let start = (value.as_ptr() as usize).checked_sub(self.strings.as_ptr() as usize)?;
        if start + value.len() > self.used {
            return None;
        }
        Some(Span {
            start: start as u32,
            len: value.len() as u32,
        })
    }

    pub(super) fn translate_box(&mut self, id: u16, first_paint: usize) -> Result<(), Error> {
        let n = self.nodes[id as usize];
        if self.measuring != 0
            || n.style.transform.len == 0
            || n.style.display == 5
            || !transformable(self.nodes, self.strings, id)
        {
            return Ok(());
        }
        let mut dx = 0i32;
        let mut dy = 0i32;
        let count = translations(self.text(n.style.transform), |x, y, _| {
            dx = dx.checked_add(self.length_value(x, id, n.bounds.w)?)?;
            dy = dy.checked_add(self.length_value(y, id, n.bounds.h)?)?;
            Some(())
        })
        .ok_or(Error::TransformSizing)?;
        for _ in 0..count {
            self.layout_step()?;
        }
        if dx == 0 && dy == 0 {
            return Ok(());
        }
        let mut visited = 0;
        for pass in 0..2 {
            let mut at = id;
            for _ in 0..self.count {
                if pass == 0 {
                    self.layout_step()?;
                    visited += 1;
                }
                let node = &mut self.nodes[at as usize];
                if !matches!(node.style.display, 0 | 5) {
                    let x = node
                        .bounds
                        .x
                        .checked_add(dx)
                        .ok_or(Error::TransformSizing)?;
                    let y = node
                        .bounds
                        .y
                        .checked_add(dy)
                        .ok_or(Error::TransformSizing)?;
                    let ox = node.visual_offset[0]
                        .checked_add(dx)
                        .ok_or(Error::TransformSizing)?;
                    let oy = node.visual_offset[1]
                        .checked_add(dy)
                        .ok_or(Error::TransformSizing)?;
                    if [
                        i64::from(x),
                        i64::from(y),
                        i64::from(x) + i64::from(node.bounds.w),
                        i64::from(y) + i64::from(node.bounds.h),
                    ]
                    .iter()
                    .any(|v| !(-1_000_000..=1_000_000).contains(v))
                    {
                        return Err(Error::TransformSizing);
                    }
                    if pass == 1 {
                        node.bounds.x = x;
                        node.bounds.y = y;
                        node.visual_offset = [ox, oy];
                    }
                }
                if node.first != NONE && node.style.display != 0 {
                    at = node.first;
                    continue;
                }
                let mut next = at;
                for _ in 0..32 {
                    if next == id || self.nodes[next as usize].next != NONE {
                        break;
                    }
                    next = self.nodes[next as usize].parent;
                }
                if next == id {
                    break;
                }
                at = self.nodes[next as usize].next;
            }
            if pass == 0 {
                for p in &self.paints[first_paint..self.paint_count] {
                    if [
                        i64::from(p.rect.x) + i64::from(dx),
                        i64::from(p.rect.y) + i64::from(dy),
                        i64::from(p.rect.x) + i64::from(p.rect.w) + i64::from(dx),
                        i64::from(p.rect.y) + i64::from(p.rect.h) + i64::from(dy),
                    ]
                    .iter()
                    .any(|v| !(-1_000_000..=1_000_000).contains(v))
                    {
                        return Err(Error::TransformSizing);
                    }
                }
                for _ in 0..visited {
                    self.layout_step()?;
                }
            }
        }
        for paint in &mut self.paints[first_paint..self.paint_count] {
            paint.rect.x += dx;
            paint.rect.y += dy;
        }
        Ok(())
    }
}
