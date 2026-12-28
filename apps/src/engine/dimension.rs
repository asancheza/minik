use super::*;

fn number(value: &str) -> Option<i64> {
    let (negative, value) = value
        .strip_prefix('-')
        .map_or((false, value), |v| (true, v));
    let value = if negative {
        value
    } else {
        value.strip_prefix('+').unwrap_or(value)
    };
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if value.is_empty()
        || (whole.is_empty() && fraction.is_empty())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|v| v.is_ascii_digit())
    {
        return None;
    }
    let whole = if whole.is_empty() {
        0
    } else {
        whole.parse::<i64>().ok()?
    };
    let mut part = 0;
    let mut scale = 100;
    for digit in fraction.bytes().take(3) {
        part += i64::from(digit - b'0') * scale;
        scale /= 10;
    }
    if fraction.as_bytes().get(3).is_some_and(|v| *v >= b'5') {
        part += 1;
    }
    let n = whole.checked_mul(1000)?.checked_add(part)?;
    Some(if negative { -n } else { n })
}

#[derive(Clone, Copy)]
pub(super) struct LengthContext {
    pub basis: i32,
    pub font: i32,
    pub root: i32,
    pub width: i32,
    pub height: i32,
}
fn evaluate<'a>(
    value: &'a str,
    context: LengthContext,
    depth: usize,
    node: u16,
    pixels_only: bool,
    resolve: &impl Fn(&'a str, u16, usize) -> Option<(&'a str, u16)>,
) -> Option<i64> {
    if depth >= 8 {
        return None;
    }
    let value = value.trim();
    if value.starts_with("var(") {
        let (value, scope) = resolve(value, node, depth)?;
        return evaluate(value, context, depth + 1, scope, pixels_only, resolve);
    }
    let inner = value
        .strip_prefix("calc(")
        .and_then(|v| v.strip_suffix(')'))
        .unwrap_or(value);
    {
        let bytes = inner.as_bytes();
        let mut nesting = 0usize;
        for (i, &byte) in bytes.iter().enumerate().rev() {
            match byte {
                b')' => nesting += 1,
                b'(' => nesting = nesting.checked_sub(1)?,
                b'+' | b'-'
                    if nesting == 0
                        && i > 0
                        && bytes[i - 1].is_ascii_whitespace()
                        && bytes.get(i + 1).is_some_and(u8::is_ascii_whitespace) =>
                {
                    let a = evaluate(&inner[..i], context, depth + 1, node, pixels_only, resolve)?;
                    let b = evaluate(
                        &inner[i + 1..],
                        context,
                        depth + 1,
                        node,
                        pixels_only,
                        resolve,
                    )?;
                    return if byte == b'+' {
                        a.checked_add(b)
                    } else {
                        a.checked_sub(b)
                    };
                }
                _ => {}
            }
        }
    }
    let value = inner.trim();
    if value.starts_with("calc(") {
        return evaluate(value, context, depth + 1, node, pixels_only, resolve);
    }
    for (unit, factor, divisor) in [
        ("rem", context.root, 64),
        ("em", context.font, 64),
        ("vw", context.width, 100),
        ("vh", context.height, 100),
        ("%", context.basis, 100),
        ("px", 1, 1),
    ] {
        if let Some(value) = value.strip_suffix(unit) {
            if pixels_only && unit != "px" {
                return None;
            }
            return number(value)?
                .checked_mul(i64::from(factor))
                .map(|v| v / divisor);
        }
    }
    // Unitless values preserve the engine's legacy HTML width/height adapter.
    number(value)
}
impl Engine<'_> {
    pub(super) fn relative_box_span(&self, value: &str) -> Span {
        if value.contains("em") {
            Span {
                start: (value.as_ptr() as usize - self.strings.as_ptr() as usize) as u32,
                len: value.len() as u32,
            }
        } else {
            Span::default()
        }
    }
    pub(super) fn relative_box_spans(&self, value: &str) -> [Span; 4] {
        let mut spans = [Span::default(); 4];
        let mut count = 0;
        for (index, part) in value.split_whitespace().take(4).enumerate() {
            spans[index] = self.relative_box_span(part);
            count += 1;
        }
        match count {
            1 => [spans[0]; 4],
            2 => [spans[0], spans[1], spans[0], spans[1]],
            3 => [spans[0], spans[1], spans[2], spans[1]],
            _ => spans,
        }
    }
    pub(super) fn box_length(&self, value: &str, node: u16, font: u16) -> Option<i32> {
        if value.contains('%') || value.contains("vw") || value.contains("vh") {
            return None;
        }
        let milli = evaluate(
            value,
            LengthContext {
                basis: 0,
                font: i32::from(font),
                root: i32::from(self.root_font_fixed),
                width: 0,
                height: 0,
            },
            0,
            node,
            false,
            &|_, _, _| None,
        )?;
        let pixels = (milli + milli.signum() * 500) / 1000;
        (-4096..=4096).contains(&pixels).then_some(pixels as i32)
    }
    pub(super) fn padding_length(&self, value: &str, node: u16, font: u16) -> Option<i32> {
        if !value.starts_with("calc(") {
            let numeric = value
                .strip_suffix("rem")
                .or_else(|| value.strip_suffix("em"))
                .or_else(|| value.strip_suffix("px"))
                .unwrap_or(value);
            number(numeric)?;
            if numeric.starts_with('-') && numeric.bytes().any(|digit| matches!(digit, b'1'..=b'9'))
            {
                return None;
            }
        }
        self.box_length(value, node, font)
            .map(|pixels| pixels.max(0))
    }
    pub(super) fn fixed_css_length(&self, value: &str, node: u16) -> Option<i32> {
        let milli = evaluate(
            value,
            LengthContext {
                basis: 0,
                font: 0,
                root: 0,
                width: 0,
                height: 0,
            },
            0,
            node,
            true,
            &|value, scope, depth| self.css_scoped_value(value, scope, depth),
        )?;
        let pixels = milli.checked_add(500)? / 1000;
        (milli >= 0 && (0..=1_000_000).contains(&pixels)).then_some(pixels as i32)
    }
    pub(super) fn length_value(&self, value: &str, node: u16, basis: i32) -> Option<i32> {
        let context = LengthContext {
            basis,
            font: i32::from(self.nodes[node as usize].style.font_size_fixed()),
            root: i32::from(self.root_font_fixed),
            width: self.viewport_width,
            height: self.viewport_height,
        };
        let milli = evaluate(value, context, 0, node, false, &|_, _, _| None)?;
        let pixels = if milli >= 0 {
            milli.checked_add(500)? / 1000
        } else {
            milli.checked_sub(500)? / 1000
        };
        (-1_000_000..=1_000_000)
            .contains(&pixels)
            .then_some(pixels as i32)
    }
    pub(super) fn dimension_span(&self, value: &str) -> Option<Span> {
        // Validation is independent of final containing-block/font dimensions.
        if !value.starts_with("calc(") && value.trim().bytes().any(|v| v.is_ascii_whitespace()) {
            return None;
        }
        evaluate(
            value,
            LengthContext {
                basis: 100,
                font: 14 * 64,
                root: 14 * 64,
                width: 1024,
                height: 768,
            },
            0,
            NONE,
            false,
            &|_, _, _| None,
        )?;
        let start = (value.as_ptr() as usize).checked_sub(self.strings.as_ptr() as usize)?;
        if start + value.len() > self.used {
            return None;
        }
        Some(Span {
            start: start as u32,
            len: value.len() as u32,
        })
    }
    pub(super) fn resolve_size(
        &self,
        value: Span,
        node: u16,
        basis: i32,
    ) -> Result<Option<i32>, Error> {
        if value.len == 0 {
            return Ok(None);
        }
        self.length_value(self.text(value), node, basis)
            .map(Some)
            .ok_or(Error::LayoutSize)
    }
}
