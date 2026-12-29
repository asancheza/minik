use super::*;

fn next_rule(
    text: &str,
    at: &mut usize,
    top_level: bool,
) -> Result<Option<(Span, Span, bool)>, Error> {
    let bytes = text.as_bytes();
    loop {
        while *at < bytes.len() && bytes[*at].is_ascii_whitespace() {
            *at += 1;
        }
        if bytes.get(*at..).is_some_and(|s| s.starts_with(b"/*")) {
            let end = text[*at + 2..].find("*/").ok_or(Error::Stylesheet)?;
            *at += end + 4;
        } else if top_level && bytes[*at..].starts_with(b"<!--") {
            *at += 4;
        } else if top_level && bytes[*at..].starts_with(b"-->") {
            *at += 3;
        } else {
            break;
        }
    }
    if *at == bytes.len() {
        return Ok(None);
    }
    let start = *at;
    let mut quote = 0;
    let mut parentheses = 0usize;
    let mut open = None;
    while *at < bytes.len() {
        let byte = bytes[*at];
        if quote != 0 {
            if byte == b'\\' {
                *at += 1;
            } else if byte == quote {
                quote = 0;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = byte;
        } else if bytes[*at..].starts_with(b"/*") {
            let end = text[*at + 2..].find("*/").ok_or(Error::Stylesheet)?;
            *at += end + 3;
        } else if byte == b'(' {
            parentheses += 1;
        } else if byte == b')' {
            parentheses = parentheses.checked_sub(1).ok_or(Error::Stylesheet)?;
        } else if parentheses == 0 && byte == b';' && bytes[start] == b'@' {
            *at += 1;
            return Ok(Some((
                Span {
                    start: start as u32,
                    len: (*at - start) as u32,
                },
                Span::default(),
                true,
            )));
        } else if parentheses == 0 && byte == b'{' {
            open = Some(*at);
            *at += 1;
            break;
        } else if byte == b'}' {
            return Err(Error::Stylesheet);
        }
        *at += 1;
    }
    let open = open.ok_or(Error::Stylesheet)?;
    let mut depth = 1usize;
    while *at < bytes.len() {
        let byte = bytes[*at];
        if quote != 0 {
            if byte == b'\\' {
                *at += 1;
            } else if byte == quote {
                quote = 0;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = byte;
        } else if bytes[*at..].starts_with(b"/*") {
            let end = text[*at + 2..].find("*/").ok_or(Error::Stylesheet)?;
            *at += end + 3;
        } else if byte == b'{' {
            depth += 1;
            if depth > 32 {
                return Err(Error::StylesheetDepth);
            }
        } else if byte == b'}' {
            depth -= 1;
            if depth == 0 {
                let end = *at;
                *at += 1;
                return Ok(Some((
                    Span {
                        start: start as u32,
                        len: (open - start) as u32,
                    },
                    Span {
                        start: (open + 1) as u32,
                        len: (end - open - 1) as u32,
                    },
                    bytes[start] == b'@',
                )));
            }
        }
        *at += 1;
    }
    Err(Error::Stylesheet)
}

fn decimal(value: &str) -> Option<i32> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if value.is_empty()
        || (whole.is_empty() && fraction.is_empty())
        || !whole
            .bytes()
            .chain(fraction.bytes())
            .all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let whole = if whole.is_empty() {
        0
    } else {
        whole.parse::<i32>().ok()?
    };
    let mut part = 0;
    let mut scale = 100;
    for digit in fraction.bytes().take(3) {
        part += i32::from(digit - b'0') * scale;
        scale /= 10;
    }
    if fraction.as_bytes().get(3).is_some_and(|b| *b >= b'5') {
        part += 1;
    }
    whole.checked_mul(1000)?.checked_add(part)
}
fn length(value: &str) -> Option<i32> {
    let value = value.trim().strip_suffix("px").unwrap_or(value.trim());
    decimal(value)
        .filter(|v| *v <= 4_096_000)
        .map(|v| (v + 500) / 1000)
}

fn clip_rectangle(value: &str) -> Option<[u16; 4]> {
    if value == "auto" {
        return Some([0; 4]);
    }
    let inner = value.strip_prefix("rect(")?.strip_suffix(')')?;
    let comma = inner.contains(',');
    let mut parts = inner
        .split(|c: char| {
            if comma {
                c == ','
            } else {
                c.is_ascii_whitespace()
            }
        })
        .filter(|s| comma || !s.is_empty());
    let mut clip = [0; 4];
    for edge in &mut clip {
        let value = parts.next()?.trim();
        *edge = if value == "auto" {
            u16::MAX
        } else {
            let pixels = if let Some(unsigned) = value.strip_prefix('-') {
                -length(unsigned)?
            } else {
                length(value)?
            };
            (pixels + 4097) as u16
        };
    }
    if parts.next().is_some() {
        return None;
    }
    Some(clip)
}

fn grid_breadth(value: &str) -> Option<i32> {
    let value = value.trim();
    if value == "min-content" {
        return Some(i32::MIN);
    }
    if let Some(fr) = value.strip_suffix("fr") {
        return decimal(fr)
            .filter(|v| *v > 0 && *v <= 4_096_000)
            .map(|v| -v);
    }
    length(value)
}

fn grid_placement(value: &str, count: usize) -> Option<[u8; 4]> {
    let mut placement = [0; 4];
    let mut parts = value.split('/');
    for i in 0..count {
        let Some(part) = parts.next() else { break };
        placement[i] = match part.trim() {
            "auto" => 0,
            "1" => 1,
            "2" => 2,
            "" => return None,
            _ => u8::MAX,
        };
    }
    if parts.next().is_some() {
        return None;
    }
    Some(placement)
}

fn grid_track(value: &str) -> Option<(i32, i16)> {
    let value = value.trim();
    if let Some(inner) = value
        .strip_prefix("minmax(")
        .and_then(|v| v.strip_suffix(')'))
    {
        let (min, max) = inner.split_once(',')?;
        let min = length(min)?;
        let max = grid_breadth(max).filter(|v| *v != i32::MIN)?;
        return Some((if max >= 0 { max.max(min) } else { max }, min as i16));
    }
    grid_breadth(value).map(|v| (v, -1))
}

fn grid_token<'a>(value: &'a str, at: &mut usize) -> Option<&'a str> {
    let tail = &value[*at..];
    *at += tail.len() - tail.trim_start().len();
    let start = *at;
    let mut depth = 0usize;
    for b in value[*at..].bytes() {
        if b == b'(' {
            depth += 1;
        }
        if b == b')' {
            depth = depth.checked_sub(1)?;
        }
        if depth > 8 {
            return None;
        }
        if depth == 0 && b.is_ascii_whitespace() {
            break;
        }
        *at += 1;
    }
    if depth != 0 {
        return None;
    }
    Some(&value[start..*at])
}

fn grid_tracks(value: &str) -> Option<Grid> {
    let mut grid = Grid::default();
    grid.count = 0;
    let mut at = 0;
    while at < value.len() {
        let token = grid_token(value, &mut at)?;
        if token.is_empty() {
            break;
        }
        let track = if let Some(inner) = token
            .strip_prefix("repeat(")
            .and_then(|v| v.strip_suffix(')'))
        {
            let (count, track) = inner.split_once(',')?;
            if !matches!(count.trim(), "auto-fill" | "auto-fit") {
                let repeat = count.trim().parse::<u8>().ok()?;
                if !(1..=8).contains(&repeat) {
                    return None;
                }
                for _ in 0..repeat {
                    let mut part = 0;
                    let before = grid.count;
                    while part < track.len() {
                        let token = grid_token(track, &mut part)?;
                        if token.is_empty() {
                            break;
                        }
                        let (width, min) = grid_track(token)?;
                        let i = usize::from(grid.count);
                        if i == 8 {
                            return None;
                        }
                        grid.columns[i] = width;
                        grid.track_min[i] = min;
                        grid.count += 1;
                    }
                    if grid.count == before {
                        return None;
                    }
                }
                continue;
            }
            let track = grid_track(track)?;
            if grid.auto_repeat != 0 || (track.1 <= 0 && track.0 <= 0) {
                return None;
            }
            grid.auto_repeat = grid.count + 1 | if count.trim() == "auto-fit" { 128 } else { 0 };
            track
        } else {
            grid_track(token)?
        };
        if grid.count == 8 {
            return None;
        }
        let i = usize::from(grid.count);
        grid.columns[i] = track.0;
        grid.track_min[i] = track.1;
        grid.count += 1;
    }
    (grid.count > 0).then_some(grid)
}
pub(super) const TRANSPARENT_COLOR: u32 = 1 << 24;

fn color(value: &str) -> Option<u32> {
    let value = value.trim();
    if let Some(inner) = value.strip_prefix("rgb(").and_then(|s| s.strip_suffix(')')) {
        return rgb_channels(inner);
    }
    if let Some(hex) = value.strip_prefix('#') {
        let n = u32::from_str_radix(hex, 16).ok()?;
        return match hex.len() {
            6 => Some(n),
            3 => Some(((n >> 8) * 17 << 16) | ((n >> 4 & 15) * 17 << 8) | ((n & 15) * 17)),
            _ => None,
        };
    }
    match value {
        "transparent" => Some(TRANSPARENT_COLOR),
        "black" => Some(0),
        "white" => Some(0xffffff),
        "red" => Some(0xff0000),
        "green" => Some(0x008000),
        "blue" => Some(0x0000ff),
        "yellow" => Some(0xffff00),
        "gray" | "grey" => Some(0x808080),
        "navy" => Some(0x000080),
        "teal" => Some(0x008080),
        "orange" => Some(0xffa500),
        _ => None,
    }
}
fn rgb_channels(inner: &str) -> Option<u32> {
    let mut channels = [0; 3];
    let mut count = 0;
    let comma = inner.contains(',');
    for channel in inner.split(|c: char| {
        if comma {
            c == ','
        } else {
            c.is_ascii_whitespace()
        }
    }) {
        if channel.is_empty() && !comma {
            continue;
        }
        if count == 3 {
            return None;
        }
        let channel = channel.trim();
        let intensity = if let Some(percent) = channel.strip_suffix('%') {
            let value = decimal(percent)?.min(100_000);
            (value * 255 + 50_000) / 100_000
        } else {
            (decimal(channel)?.min(255_000) + 500) / 1000
        };
        channels[count] = intensity as u32;
        count += 1;
    }
    (count == 3).then_some(channels[0] << 16 | channels[1] << 8 | channels[2])
}
fn background_color(value: &str) -> Option<(Option<u32>, Option<u8>)> {
    if value == "transparent" {
        return Some((None, Some(0)));
    }
    let with_alpha =
        |color, alpha| Some((if alpha == 0 { None } else { Some(color) }, Some(alpha)));
    if let Some(hex) = value.strip_prefix('#') {
        if hex.len() == 8 {
            let n = u32::from_str_radix(hex, 16).ok()?;
            return with_alpha(n >> 8, n as u8);
        }
        if hex.len() == 4 {
            let n = u32::from_str_radix(hex, 16).ok()?;
            return with_alpha(
                ((n >> 12) * 17 << 16) | ((n >> 8 & 15) * 17 << 8) | ((n >> 4 & 15) * 17),
                (n as u8 & 15) * 17,
            );
        }
    }
    let rgba = value.strip_prefix("rgba(");
    let inner = rgba
        .or_else(|| value.strip_prefix("rgb("))
        .and_then(|s| s.strip_suffix(')'));
    if let Some(inner) = inner {
        let parts = if inner.contains('/') {
            let (channels, alpha) = inner.split_once('/')?;
            if channels.contains(',') {
                return None;
            }
            Some((channels, alpha))
        } else if inner.bytes().filter(|b| *b == b',').count() == 3 {
            Some(inner.rsplit_once(',')?)
        } else {
            None
        };
        if let Some((channels, alpha)) = parts {
            let alpha = alpha.trim();
            let negative = alpha.starts_with('-');
            let alpha = alpha
                .strip_prefix('-')
                .or_else(|| alpha.strip_prefix('+'))
                .unwrap_or(alpha);
            let (alpha, ceiling) = match alpha.strip_suffix('%') {
                Some(percent) => (decimal(percent)?, 100_000),
                None => (decimal(alpha)?, 1000),
            };
            let alpha = if negative {
                0
            } else {
                ((alpha.min(ceiling) * 255 + ceiling / 2) / ceiling) as u8
            };
            return with_alpha(rgb_channels(channels)?, alpha);
        }
        return rgb_channels(inner).map(|color| (Some(color), None));
    }
    color(value).map(|color| (Some(color), None))
}
fn edges(value: &str, margin: bool, mut length: impl FnMut(&str) -> Option<i32>) -> Option<([i32; 4], u8)> {
    let mut vals = [0; 4];
    let mut auto = [false; 4];
    let mut count = 0;
    for v in value.split_whitespace() {
        if count == 4 {
            return None;
        }
        if margin && v == "auto" {
            auto[count] = true;
        } else {
            vals[count] = length(v)?;
            if !margin && vals[count] < 0 {
                return None;
            }
        }
        count += 1;
    }
    let indices = match count {
        1 => [0; 4],
        2 => [0, 1, 0, 1],
        3 => [0, 1, 2, 1],
        4 => [0, 1, 2, 3],
        _ => return None,
    };
    let mut mask = 0;
    let mut result = [0; 4];
    for (side, index) in indices.into_iter().enumerate() {
        result[side] = vals[index];
        if auto[index] {
            mask |= 1 << side;
        }
    }
    Some((result, mask))
}

fn media_query(query: &str, mut media: Media) -> Option<Media> {
    let mut query = query.trim();
    query = query.strip_prefix("only ").unwrap_or(query).trim_start();
    if let Some(rest) = query.strip_prefix("not ") {
        if matches!(rest.trim(), "print" | "braille" | "embossed" | "speech" | "tty") {
            return Some(media);
        }
        return None;
    }
    if matches!(query, "print" | "braille" | "embossed" | "speech" | "tty") {
        media.min_width = 16_385;
        media.max_width = 0;
        return Some(media);
    }
    if let Some(rest) = query
        .strip_prefix("screen")
        .or_else(|| query.strip_prefix("all"))
    {
        query = rest.trim_start();
        if query.is_empty() {
            return Some(media);
        }
        query = query.strip_prefix("and")?.trim_start();
    }
    loop {
        let end = query.strip_prefix('(')?.find(')')? + 1;
        let condition = query[1..end].trim();
        let (feature, value, strict) = if let Some((feature, value)) = condition.split_once(':') {
            (feature.trim(), value.trim(), false)
        } else {
            let (feature, operator, value) = if let Some((feature, value)) = condition.split_once(">=") {
                (feature.trim(), ">=", value.trim())
            } else if let Some((feature, value)) = condition.split_once("<=") {
                (feature.trim(), "<=", value.trim())
            } else if let Some((feature, value)) = condition.split_once('>') {
                (feature.trim(), ">", value.trim())
            } else if let Some((feature, value)) = condition.split_once('<') {
                (feature.trim(), "<", value.trim())
            } else {
                return None;
            };
            let feature = match (feature, operator) {
                ("width", ">" | ">=") => "min-width",
                ("width", "<" | "<=") => "max-width",
                ("height", ">" | ">=") => "min-height",
                ("height", "<" | "<=") => "max-height",
                _ => return None,
            };
            (feature, value, operator == ">" || operator == "<")
        };
        let raw = value.trim();
        let value = if let Some(px) = raw.strip_suffix("px") {
            decimal(px)?
        } else if let Some(em) = raw.strip_suffix("rem").or_else(|| raw.strip_suffix("em")) {
            decimal(em)?.checked_mul(16)?
        } else if raw == "0" {
            0
        } else {
            return None;
        };
        if value > 16_384_000 {
            return None;
        }
        let value = if feature.starts_with("min-") {
            if strict { value / 1000 + 1 } else { (value + 999) / 1000 }
        } else {
            if strict { (value + 999) / 1000 - 1 } else { value / 1000 }
        };
        match feature {
            "min-width" => media.min_width = media.min_width.max(value),
            "max-width" => media.max_width = media.max_width.min(value),
            "min-height" => media.min_height = media.min_height.max(value),
            "max-height" => media.max_height = media.max_height.min(value),
            _ => return None,
        }
        query = query[end + 1..].trim_start();
        if query.is_empty() {
            return Some(media);
        }
        query = query.strip_prefix("and")?.trim_start();
    }
}

/// Screen medium, initial 16px media-query font, and bounded OR alternatives.
pub fn screen_media_matches(query: &str, width: i32, height: i32) -> Option<bool> {
    if query.trim().is_empty() {
        return Some(true);
    }
    let mut unsupported = false;
    for (index, query) in query.split(',').enumerate() {
        if index >= 16 {
            return None;
        }
        match media_query(query, Media::ALL) {
            Some(media) if media.matches(width, height) => return Some(true),
            Some(_) => {}
            None => unsupported = true,
        }
    }
    if unsupported { None } else { Some(false) }
}

fn selector_tail(selector: &str) -> Option<(&str, &str, u8)> {
    let selector = selector.trim();
    if selector.is_empty() {
        return None;
    }
    let bytes = selector.as_bytes();
    let mut nesting = 0usize;
    let mut quote = 0;
    for i in (0..bytes.len()).rev() {
        if bytes[i] == b'\'' || bytes[i] == b'"' {
            if quote == 0 {
                quote = bytes[i];
            } else if quote == bytes[i] {
                quote = 0;
            }
            continue;
        }
        if quote != 0 {
            continue;
        }
        match bytes[i] {
            b')' | b']' => nesting += 1,
            b'(' | b'[' => nesting = nesting.checked_sub(1)?,
            b'>' | b'+' | b'~' if nesting == 0 => {
                let part = selector[i + 1..].trim();
                let rest = selector[..i].trim();
                if part.is_empty() || rest.is_empty() {
                    return None;
                }
                return Some((part, rest, bytes[i]));
            }
            b if b.is_ascii_whitespace() && nesting == 0 => {
                let part = selector[i + 1..].trim();
                let mut rest = selector[..i].trim();
                if part.is_empty() {
                    continue;
                }
                let mut relation = b' ';
                if rest.ends_with(['>', '+', '~']) {
                    relation = *rest.as_bytes().last()?;
                    rest = rest[..rest.len() - 1].trim();
                }
                if rest.is_empty() {
                    return None;
                }
                return Some((part, rest, relation));
            }
            _ => {}
        }
    }
    (nesting == 0 && quote == 0).then_some((selector, "", b' '))
}

fn selector_list(s: &str) -> impl Iterator<Item = &str> {
    let mut depth = 0usize;
    let mut quote = '\0';
    s.split(move |c| {
        if quote != '\0' {
            if c == quote {
                quote = '\0';
            }
        } else {
            match c {
                '\'' | '"' => quote = c,
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                ',' if depth == 0 => return true,
                _ => {}
            }
        }
        false
    })
}

fn key_hash(kind: u8, value: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64 ^ u64::from(kind);
    for byte in value.bytes() {
        let byte = if kind == b't' { byte.to_ascii_lowercase() } else { byte };
        hash = (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3);
    }
    hash
}

fn key_bits(kind: u8, value: &str) -> u64 {
    let hash = key_hash(kind, value);
    (1u64 << (hash & 63)) | (1u64 << ((hash >> 32) & 63))
}

#[derive(Clone, Copy)]
pub(super) struct ScopedProperty {
    name: Span,
    value: Span,
    node: u16,
    scope: u16,
}
impl ScopedProperty {
    pub(super) const EMPTY: Self = Self {
        name: Span { start: 0, len: 0 },
        value: Span { start: 0, len: 0 },
        node: NONE,
        scope: NONE,
    };
}

fn selector_subject_masks(selector: &str) -> [u64; 4] {
    let mut groups = [u64::MAX; 4];
    for (index, selector) in selector_list(selector).enumerate() {
        let Some((compound, _, _)) = selector_tail(selector) else { return [0; 4] };
        let bytes = compound.as_bytes();
        let mut at = 0;
        let mut required = 0;
        while at < bytes.len() {
            let prefix = bytes[at];
            if matches!(prefix, b'[' | b':') {
                break;
            }
            if prefix == b'*' {
                at += 1;
                continue;
            }
            let start = at + usize::from(matches!(prefix, b'#' | b'.'));
            let end = bytes[start..].iter()
                .position(|b| matches!(b, b'#' | b'.' | b':' | b'['))
                .map_or(bytes.len(), |offset| start + offset);
            if start == end {
                return [0; 4];
            }
            let kind = match prefix { b'#' => b'i', b'.' => b'c', _ => b't' };
            required |= key_bits(kind, &compound[start..end]);
            at = end;
        }
        // Lists are ORs. Preserve four groups instead of collapsing unrelated
        // alternatives into one usually-empty intersection.
        groups[index % 4] &= required;
    }
    groups
}

fn custom_property_mask(declarations: &str) -> u64 {
    declarations.split(';').filter_map(|declaration| declaration.split_once(':'))
        .map(|(key, _)| key.trim()).filter(|key| key.starts_with("--"))
        .fold(0, |mask, key| mask | key_bits(b'v', key))
}

fn attribute_selector(s: &str) -> Option<(&str, u8, &str, bool, usize)> {
    let mut quote = 0;
    let end = s
        .as_bytes()
        .iter()
        .enumerate()
        .skip(1)
        .find_map(|(i, &byte)| {
            if byte == b'\\' {
                return None;
            }
            if quote != 0 {
                if byte == quote {
                    quote = 0;
                }
            } else if byte == b'\'' || byte == b'"' {
                quote = byte;
            } else if byte == b']' {
                return Some(i);
            }
            None
        })?;
    let inner = s[1..end].trim();
    if inner.contains('\\') {
        return None;
    }
    let name_end = inner
        .bytes()
        .position(|b| !b.is_ascii_alphanumeric() && !b"_-".contains(&b))
        .unwrap_or(inner.len());
    if name_end == 0 {
        return None;
    }
    let name = &inner[..name_end];
    let rest = inner[name_end..].trim_start();
    if rest.is_empty() {
        return Some((name, 0, "", false, end + 1));
    }
    let op = rest.as_bytes()[0];
    let rest = if op == b'=' {
        &rest[1..]
    } else if b"~|^$*".contains(&op) && rest.as_bytes().get(1) == Some(&b'=') {
        &rest[2..]
    } else {
        return None;
    }
    .trim_start();
    let (value, flags) = if rest.starts_with(['\'', '"']) {
        let quote = rest.as_bytes()[0];
        let close = rest.as_bytes()[1..].iter().position(|b| *b == quote)? + 1;
        (&rest[1..close], rest[close + 1..].trim())
    } else {
        let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
        let value = &rest[..end];
        if value.is_empty()
            || !value
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        {
            return None;
        }
        (value, rest[end..].trim())
    };
    if flags != "" && flags != "i" && flags != "s" {
        return None;
    }
    Some((name, op, value, flags == "i", end + 1))
}

fn has_nth_argument(s: &str) -> Option<(u16, usize)> {
    let rest = s.strip_prefix(":has(:nth-child(")?;
    let end = rest.find("))")?;
    let number = rest[..end].trim().parse::<u16>().ok().filter(|v| *v > 0)?;
    Some((number, ":has(:nth-child(".len() + end + 2))
}

#[derive(Clone, Copy)]
struct RuleFrame {
    end: usize,
    media: Media,
}
struct RuleIter {
    at: usize,
    end: usize,
    media: Media,
    frames: [RuleFrame; 16],
    depth: usize,
}
impl RuleIter {
    fn new(len: usize) -> Self {
        Self {
            at: 0,
            end: len,
            media: Media::ALL,
            frames: [RuleFrame {
                end: 0,
                media: Media::ALL,
            }; 16],
            depth: 0,
        }
    }
    fn next(&mut self, text: &str) -> Result<Option<(Span, Span, Option<Media>)>, Error> {
        loop {
            if let Some((selector, declarations, at_rule)) =
                next_rule(&text[..self.end], &mut self.at, self.depth == 0)?
            {
                if at_rule {
                    let header = text
                        [selector.start as usize..(selector.start + selector.len) as usize]
                        .trim();
                    if header == "@font-face" {
                        return Ok(Some((selector, declarations, Some(self.media))));
                    }
                    if let Some(query) = header.strip_prefix("@media") {
                        if let Some(media) = media_query(query, self.media) {
                            if self.depth == self.frames.len() {
                                return Err(Error::StylesheetDepth);
                            }
                            self.frames[self.depth] = RuleFrame {
                                end: self.end,
                                media: self.media,
                            };
                            self.depth += 1;
                            self.at = declarations.start as usize;
                            self.end = (declarations.start + declarations.len) as usize;
                            self.media = media;
                            continue;
                        }
                    }
                    return Ok(Some((selector, declarations, None)));
                }
                return Ok(Some((selector, declarations, Some(self.media))));
            }
            if self.depth == 0 {
                return Ok(None);
            }
            self.at = self.end + 1;
            self.depth -= 1;
            self.end = self.frames[self.depth].end;
            self.media = self.frames[self.depth].media;
        }
    }
}

impl Engine<'_> {
    fn font_face(&mut self, declarations: Span, base: Span, media: Media) {
        let result = (|| -> Result<FontFace, crate::font::Error> {
            if self.font_face_count == self.font_faces.len() {
                return Err(crate::font::Error::FontLimit);
            }
            let rule = crate::font::web::face_rule(self.text(declarations))?;
            let span = |value: &str| Span {
                start: (value.as_ptr() as usize - self.strings.as_ptr() as usize) as u32,
                len: value.len() as u32,
            };
            Ok(FontFace {
                family: span(rule.family),
                sources: span(rule.sources),
                ranges: if rule.ranges.is_empty() {
                    Span::default()
                } else {
                    span(rule.ranges)
                },
                base,
                weight: rule.weight,
                weight_end: rule.weight_end,
                media,
            })
        })();
        match result {
            Ok(face) => {
                self.font_faces[self.font_face_count] = face;
                self.font_face_count += 1;
            }
            Err(error) => {
                self.font_face_error.get_or_insert(error);
                self.css_ignored += 1;
            }
        }
    }
    pub fn stylesheet(&mut self, source: Span) -> Result<(), Error> {
        let mut iter = RuleIter::new(source.len as usize);
        while let Some((selector, declarations, media)) = iter.next(self.text(source))? {
            let selector = Span {
                start: source.start + selector.start,
                ..selector
            };
            let declarations = Span {
                start: source.start + declarations.start,
                ..declarations
            };
            if self.text(selector).trim() == "@font-face" {
                if let Some(media) = media {
                    self.font_face(declarations, Span::default(), media);
                }
                continue;
            }
            if media.is_none() || !self.supported_selector_text(self.text(selector)) {
                self.css_ignored += 1;
            } else {
                if self.rule_count == self.rules.len() {
                    return Err(Error::Rules);
                }
                self.rules[self.rule_count] = Rule {
                    selector,
                    declarations,
                    media: media.unwrap(),
                    subject_masks: selector_subject_masks(self.text(selector)),
                    custom_properties: custom_property_mask(self.text(declarations)),
                };
                self.rule_count += 1;
            }
        }
        Ok(())
    }
    /// Copy only admitted flat rules; never retain a second full HTTP body.
    pub fn external_stylesheet(&mut self, bytes: &[u8]) -> Result<(), Error> {
        self.external_stylesheet_with_base(bytes, "")
    }
    pub fn external_stylesheet_with_base(&mut self, bytes: &[u8], base: &str) -> Result<(), Error> {
        let text = core::str::from_utf8(bytes).map_err(|_| Error::Encoding)?;
        let mut font_base = None;
        let mut iter = RuleIter::new(text.len());
        while let Some((selector, declarations, media)) = iter.next(text)? {
            let selector = &text[selector.start as usize..(selector.start + selector.len) as usize];
            if selector.trim() == "@font-face" {
                if let Some(media) = media {
                    let declarations = self.store(
                        &bytes[declarations.start as usize
                            ..(declarations.start + declarations.len) as usize],
                    )?;
                    let base = match font_base {
                        Some(base) => base,
                        None => {
                            let span = self.store(base.as_bytes())?;
                            font_base = Some(span);
                            span
                        }
                    };
                    self.font_face(declarations, base, media);
                }
                continue;
            }
            if media.is_none() || !self.supported_selector_text(selector) {
                self.css_ignored += 1;
                continue;
            }
            if self.rule_count == self.rules.len() {
                return Err(Error::Rules);
            }
            let selector = self.store(selector.as_bytes())?;
            let declarations = self.store(
                &bytes
                    [declarations.start as usize..(declarations.start + declarations.len) as usize],
            )?;
            self.rules[self.rule_count] = Rule {
                selector,
                declarations,
                media: media.unwrap(),
                subject_masks: selector_subject_masks(self.text(selector)),
                custom_properties: custom_property_mask(self.text(declarations)),
            };
            self.rule_count += 1;
        }
        Ok(())
    }
    fn valid_selector_text(s: &str) -> bool {
        selector_list(s).all(|part| {
            let mut part = part.trim();
            if part.is_empty() {
                return false;
            }
            while let Some((compound, rest, _)) = selector_tail(part) {
                let mut at = 0;
                while at < compound.len() {
                    let bytes = compound.as_bytes();
                    if bytes[at] == b'[' {
                        let Some((_, _, _, _, consumed)) = attribute_selector(&compound[at..])
                        else {
                            return false;
                        };
                        at += consumed;
                    } else if bytes[at] == b':' {
                        let tail = &compound[at..];
                        if tail.starts_with(":has(") {
                            let Some((_, consumed)) = has_nth_argument(tail) else {
                                return false;
                            };
                            at += consumed;
                        } else if let Some(rest) = tail.strip_prefix(":nth-child(") {
                            let Some(end) = rest.find(')') else {
                                return false;
                            };
                            if rest[..end]
                                .trim()
                                .parse::<u16>()
                                .ok()
                                .filter(|v| *v > 0)
                                .is_none()
                            {
                                return false;
                            }
                            at += ":nth-child(".len() + end + 1;
                        } else if let Some(pseudo) = [
                            ":first-child",
                            ":last-child",
                            ":only-child",
                            ":empty",
                            ":root",
                        ]
                        .iter()
                        .find(|pseudo| tail.starts_with(**pseudo))
                        {
                            at += pseudo.len();
                        } else {
                            return false;
                        }
                    } else if bytes[at] == b'.' || bytes[at] == b'#' {
                        at += 1;
                        let start = at;
                        while at < bytes.len()
                            && (bytes[at].is_ascii_alphanumeric() || b"_-".contains(&bytes[at]))
                        {
                            at += 1;
                        }
                        if at == start || bytes[start].is_ascii_digit() {
                            return false;
                        }
                    } else if bytes[at] == b'*' {
                        if at != 0 {
                            return false;
                        }
                        at += 1;
                    } else if bytes[at].is_ascii_alphabetic() || b"_-".contains(&bytes[at]) {
                        if at != 0 {
                            return false;
                        }
                        while at < bytes.len()
                            && (bytes[at].is_ascii_alphanumeric() || b"_-".contains(&bytes[at]))
                        {
                            at += 1;
                        }
                    } else {
                        return false;
                    }
                }
                if rest.is_empty() {
                    return true;
                }
                part = rest;
            }
            false
        })
    }
    pub(super) fn supported_selector_text(&self, s: &str) -> bool {
        Self::valid_selector_text(s) && (!s.contains('[') || !self.attributes.is_empty())
    }
    pub(super) fn dom_selector(&self, node: u16, selector: &str) -> Option<bool> {
        let previous = self.selector_exhausted.replace(false);
        let matched = selector_list(selector).any(|part| self.selector(node, part).is_some());
        let exhausted = self.selector_exhausted.replace(previous);
        (!exhausted).then_some(matched)
    }
    fn sibling_index(&self, node: u16) -> Option<(u16, u16)> {
        let parent = self.nodes[node as usize].parent;
        if parent == NONE {
            return None;
        }
        let mut child = self.nodes[parent as usize].first;
        let mut index = 0;
        let mut total = 0;
        while child != NONE {
            if self.nodes[child as usize].tag.len != 0 {
                total += 1;
                if child == node {
                    index = total;
                }
            }
            child = self.nodes[child as usize].next;
        }
        (index != 0).then_some((index, total))
    }
    fn has_nth_child(&self, node: u16, wanted: u16) -> bool {
        let mut current = node;
        let mut work = 0;
        loop {
            let mut child = self.nodes[current as usize].first;
            let mut elements = 0;
            while child != NONE {
                work += 1;
                if work > 512 {
                    self.selector_exhausted.set(true);
                    return false;
                }
                if self.nodes[child as usize].tag.len != 0 {
                    elements += 1;
                    if elements == wanted {
                        return true;
                    }
                }
                child = self.nodes[child as usize].next;
            }
            let first = self.nodes[current as usize].first;
            if first != NONE {
                current = first;
            } else {
                while current != node && self.nodes[current as usize].next == NONE {
                    current = self.nodes[current as usize].parent;
                }
                if current == node {
                    return false;
                }
                current = self.nodes[current as usize].next;
            }
        }
    }
    fn compound(&self, node: u16, selector: &str) -> Option<u32> {
        let n = self.nodes[node as usize];
        let bytes = selector.as_bytes();
        let mut at = 0;
        let mut score = 0;
        while at < bytes.len() {
            let prefix = bytes[at];
            if prefix == b'[' {
                let (name, op, wanted, insensitive, consumed) =
                    attribute_selector(&selector[at..])?;
                let actual = self.attribute(node, name)?;
                let a = actual.as_bytes();
                let w = wanted.as_bytes();
                let equal = |a: &[u8], b: &[u8]| {
                    if insensitive {
                        a.eq_ignore_ascii_case(b)
                    } else {
                        a == b
                    }
                };
                let matched = match op {
                    0 => true,
                    b'=' => equal(a, w),
                    b'~' => {
                        !w.is_empty()
                            && actual
                                .split_ascii_whitespace()
                                .any(|v| equal(v.as_bytes(), w))
                    }
                    b'|' => {
                        equal(a, w)
                            || (a.len() > w.len() && a[w.len()] == b'-' && equal(&a[..w.len()], w))
                    }
                    b'^' => !w.is_empty() && a.len() >= w.len() && equal(&a[..w.len()], w),
                    b'$' => {
                        !w.is_empty() && a.len() >= w.len() && equal(&a[a.len() - w.len()..], w)
                    }
                    b'*' => !w.is_empty() && a.windows(w.len()).any(|v| equal(v, w)),
                    _ => false,
                };
                if !matched {
                    return None;
                }
                score += 10;
                at += consumed;
                continue;
            }
            if prefix == b':' {
                let tail = &selector[at..];
                let (matched, consumed) = if let Some((wanted, consumed)) = has_nth_argument(tail) {
                    (self.has_nth_child(node, wanted), consumed)
                } else if let Some(rest) = tail.strip_prefix(":nth-child(") {
                    let end = rest.find(')')?;
                    let wanted = rest[..end].trim().parse::<u16>().ok()?;
                    (
                        self.sibling_index(node)
                            .is_some_and(|(index, _)| index == wanted),
                        ":nth-child(".len() + end + 1,
                    )
                } else {
                    let pseudo = [
                        ":first-child",
                        ":last-child",
                        ":only-child",
                        ":empty",
                        ":root",
                    ]
                    .iter()
                    .find(|pseudo| tail.starts_with(**pseudo))?;
                    let matched = match *pseudo {
                        ":first-child" => self.sibling_index(node).is_some_and(|(i, _)| i == 1),
                        ":last-child" => self.sibling_index(node).is_some_and(|(i, n)| i == n),
                        ":only-child" => self.sibling_index(node).is_some_and(|(_, n)| n == 1),
                        ":root" => self.text(n.tag) == "html" || node == 0,
                        _ => {
                            let mut child = n.first;
                            let mut empty = true;
                            while child != NONE {
                                let item = self.nodes[child as usize];
                                if item.tag.len != 0 || item.text.len != 0 {
                                    empty = false;
                                    break;
                                }
                                child = item.next;
                            }
                            empty
                        }
                    };
                    (matched, pseudo.len())
                };
                if !matched {
                    return None;
                }
                score += 10;
                at += consumed;
                continue;
            }
            if prefix == b'*' {
                at += 1;
                continue;
            }
            let start = if prefix == b'#' || prefix == b'.' {
                at + 1
            } else {
                at
            };
            let end = bytes[start..]
                .iter()
                .position(|&b| b == b'#' || b == b'.' || b == b':' || b == b'[')
                .unwrap_or(bytes.len() - start)
                + start;
            let value = &selector[start..end];
            if value.is_empty() {
                return None;
            }
            match prefix {
                b'#' => {
                    if self.text(n.id) != value {
                        return None;
                    }
                    score += 100;
                }
                b'.' => {
                    if !self.text(n.class).split_whitespace().any(|v| v == value) {
                        return None;
                    }
                    score += 10;
                }
                _ => {
                    if !self.text(n.tag).eq_ignore_ascii_case(value) {
                        return None;
                    }
                    score += 1;
                }
            }
            at = end;
        }
        Some(score)
    }
    pub fn selector(&self, node: u16, selector: &str) -> Option<u32> {
        let mut remaining = 512;
        self.match_selector(node, selector, 0, &mut remaining)
    }
    fn node_selector_mask(&self, node: u16) -> u64 {
        let node = &self.nodes[node as usize];
        let mut mask = 0;
        if node.tag.len != 0 {
            mask |= key_bits(b't', self.text(node.tag));
        }
        if node.id.len != 0 {
            mask |= key_bits(b'i', self.text(node.id));
        }
        for class in self.text(node.class).split_whitespace() {
            mask |= key_bits(b'c', class);
        }
        mask
    }
    fn match_selector(
        &self,
        node: u16,
        selector: &str,
        depth: usize,
        remaining: &mut usize,
    ) -> Option<u32> {
        if *remaining == 0 {
            self.selector_exhausted.set(true);
            return None;
        }
        *remaining -= 1;
        if depth >= 32 {
            return None;
        }
        if selector.trim() == ":root" {
            return (node == 0 || self.text(self.nodes[node as usize].tag) == "html").then_some(10);
        }
        let (part, rest, relation) = selector_tail(selector)?;
        let score = self.compound(node, part)?;
        if rest.is_empty() {
            return Some(score);
        }
        let mut candidate = if relation == b'+' || relation == b'~' {
            self.previous_element(node)
        } else {
            self.nodes[node as usize].parent
        };
        while candidate != NONE {
            if let Some(parent_score) = self.match_selector(candidate, rest, depth + 1, remaining) {
                return Some(score + parent_score);
            }
            if relation == b'>' || relation == b'+' {
                break;
            }
            candidate = if relation == b'~' {
                self.previous_element(candidate)
            } else {
                self.nodes[candidate as usize].parent
            };
        }
        None
    }
    fn previous_element(&self, node: u16) -> u16 {
        let parent = self.nodes[node as usize].parent;
        if parent == NONE {
            return NONE;
        }
        let mut child = self.nodes[parent as usize].first;
        let mut previous = NONE;
        while child != NONE && child != node {
            if self.nodes[child as usize].tag.len != 0 {
                previous = child;
            }
            child = self.nodes[child as usize].next;
        }
        previous
    }
    pub(super) fn css_scoped_value<'a>(
        &'a self,
        value: &'a str,
        node: u16,
        depth: usize,
    ) -> Option<(&'a str, u16)> {
        if !value.starts_with("var(") {
            return Some((value, node));
        }
        if depth == 8 {
            return None;
        }
        let inner = value.strip_prefix("var(")?.strip_suffix(')')?;
        let (name, fallback) = inner
            .split_once(',')
            .map_or((inner, None), |(a, b)| (a, Some(b.trim())));
        let name = name.trim();
        if !name.starts_with("--") {
            return None;
        }
        // Cache declarations, not expanded values: fallbacks and cycle depth
        // still belong to each individual var() expression.
        if let Some((found, scope)) = self.scoped_property(name, node) {
            self.css_scoped_value(found, scope, depth + 1)
                .or_else(|| fallback.and_then(|v| self.css_scoped_value(v, node, depth + 1)))
        } else {
            fallback.and_then(|v| self.css_scoped_value(v, node, depth + 1))
        }
    }
    fn scoped_property<'a>(&'a self, name: &str, node: u16) -> Option<(&'a str, u16)> {
        let hash = key_hash(b'v', name);
        let variable_mask = (1u64 << (hash & 63)) | (1u64 << ((hash >> 32) & 63));
        let slot = |node| (hash ^ (u64::from(node).wrapping_mul(0x9e3779b97f4a7c15))) as usize
            % self.scoped_properties.len();
        let span = |value: &str| {
            let start = (value.as_ptr() as usize).checked_sub(self.strings.as_ptr() as usize)?;
            (start.checked_add(value.len())? <= self.used).then_some(Span {
                start: start as u32,
                len: value.len() as u32,
            })
        };
        let cached_name = self.scoped_properties_active.then(|| span(name)).flatten();
        let mut visited = [NONE; 32];
        let mut visited_count = 0;
        let mut ancestor = node;
        let mut found = None;
        loop {
            if cached_name.is_some() {
                let entry = self.scoped_properties[slot(ancestor)].get();
                if entry.node == ancestor && self.text(entry.name) == name {
                    if entry.scope != NONE {
                        found = Some((self.text(entry.value), entry.scope));
                    }
                    break;
                }
                if visited_count < visited.len() {
                    visited[visited_count] = ancestor;
                    visited_count += 1;
                }
            }
            let current = self.nodes[ancestor as usize];
            let subject_mask = self.node_selector_mask(ancestor);
            let mut winning_rank = 0;
            let mut local = None;
            for (order, rule) in self.rules[..self.rule_count].iter().enumerate() {
                if rule.custom_properties & variable_mask != variable_mask
                    || rule.subject_masks.iter().all(|&required| required & subject_mask != required)
                    || !rule
                    .media
                    .matches(self.viewport_width, self.viewport_height)
                {
                    continue;
                }
                let specificity = selector_list(self.text(rule.selector))
                    .filter_map(|s| self.selector(ancestor, s.trim()))
                    .max();
                if let Some(specificity) = specificity {
                    for declaration in self.text(rule.declarations).split(';') {
                        if let Some((key, raw)) = declaration.split_once(':') {
                            if key.trim() == name {
                                let raw = raw.trim();
                                let important = raw.ends_with("!important");
                                let rank = (u64::from(important) << 63)
                                    | (u64::from(specificity) << 32)
                                    | (order + 1) as u64;
                                if rank >= winning_rank {
                                    local =
                                        Some(raw.strip_suffix("!important").unwrap_or(raw).trim());
                                    winning_rank = rank;
                                }
                            }
                        }
                    }
                }
            }
            for declaration in self.text(current.inline).split(';') {
                if let Some((key, raw)) = declaration.split_once(':') {
                    if key.trim() == name {
                        let raw = raw.trim();
                        let important = raw.ends_with("!important");
                        let rank = (u64::from(important) << 63)
                            | (1000u64 << 32)
                            | (self.rule_count + 1) as u64;
                        if rank >= winning_rank {
                            local = Some(raw.strip_suffix("!important").unwrap_or(raw).trim());
                            winning_rank = rank;
                        }
                    }
                }
            }
            match local {
                Some("initial") => break,
                Some("inherit" | "unset") | None => {}
                Some(value) => {
                    found = Some((value, ancestor));
                    break;
                }
            }
            if current.parent == NONE {
                break;
            }
            ancestor = current.parent;
        }
        if let Some(name) = cached_name {
            let stored = match found {
                Some((value, scope)) => span(value).map(|value| (value, scope)),
                None => Some((Span::default(), NONE)),
            };
            if let Some((value, scope)) = stored {
                for &node in &visited[..visited_count] {
                    self.scoped_properties[slot(node)].set(ScopedProperty { name, value, node, scope });
                }
            }
        }
        found
    }
    fn css_value<'a>(&'a self, value: &'a str, node: u16, depth: usize) -> Option<&'a str> {
        self.css_scoped_value(value, node, depth).map(|v| v.0)
    }
    fn axis_padding(&self, value: &str, node: u16) -> Option<[i32; 2]> {
        let mut nesting = 0usize;
        let mut split = None;
        for (at, byte) in value.bytes().enumerate() {
            match byte {
                b'(' => {
                    nesting += 1;
                    if nesting > 8 {
                        return None;
                    }
                }
                b')' => nesting = nesting.checked_sub(1)?,
                b if b.is_ascii_whitespace() && nesting == 0 => {
                    split = Some(at);
                    break;
                }
                _ => {}
            }
        }
        if nesting != 0 {
            return None;
        }
        let (a, b) = split.map_or((value, value), |at| (&value[..at], value[at..].trim()));
        Some([
            self.fixed_css_length(a, node)?,
            self.fixed_css_length(b, node)?,
        ])
    }
    fn declarations(
        &mut self,
        style: &mut Style,
        ranks: &mut [u64; 65],
        box_values: &mut [Span; 8],
        span: Span,
        specificity: u32,
        order: usize,
        node: u16,
    ) {
        // Ranks are per property; a high-specificity color must not suppress another rule's padding.
        let mut offset = 0;
        while offset < span.len as usize {
            let rest = &self.text(span)[offset..];
            let end = rest.find(';').unwrap_or(rest.len());
            let consumed = end + usize::from(end < rest.len());
            let decl = rest[..end].trim();
            if let Some((key, raw)) = decl.split_once(':') {
                let raw = raw.trim();
                let important = raw.ends_with("!important");
                let raw_value = raw.strip_suffix("!important").unwrap_or(raw).trim();
                let Some(value) = self.css_value(raw_value, node, 0) else {
                    self.css_ignored += 1;
                    offset += consumed;
                    continue;
                };
                let rank =
                    (u64::from(important) << 63) | ((specificity as u64) << 32) | order as u64;
                let mut recognized = true;
                macro_rules! set {
                    ($i:expr, $field:expr, $v:expr) => {
                        if let Some(v) = $v {
                            if rank >= ranks[$i] {
                                $field = v;
                                ranks[$i] = rank;
                            }
                        } else {
                            recognized = false;
                        }
                    };
                }
                match key.trim() {
                    "white-space" => set!(
                        64,
                        style.white_space,
                        match value {
                            "normal" | "initial" => Some(0),
                            "nowrap" => Some(1),
                            "inherit" | "unset" =>
                                Some(if self.nodes[node as usize].parent == NONE {
                                    0
                                } else {
                                    self.nodes[self.nodes[node as usize].parent as usize]
                                        .style
                                        .white_space
                                }),
                            _ => None,
                        }
                    ),
                    "padding-block" | "padding-inline" => {
                        if let Some(values) = self
                            .css_scoped_value(raw_value, node, 0)
                            .and_then(|(value, scope)| self.axis_padding(value, scope))
                        {
                            let sides = if key.trim() == "padding-block" {
                                [0, 2]
                            } else {
                                [3, 1]
                            };
                            for (side, pixels) in sides.into_iter().zip(values) {
                                set!(10 + side, style.padding[side], Some(pixels));
                            }
                        } else {
                            recognized = false;
                        }
                    }
                    "transform" => set!(
                        63,
                        style.transform,
                        if value == "none" {
                            Some(Span::default())
                        } else {
                            self.transform_span(value)
                        }
                    ),
                    "overflow" => {
                        let mut values = value.split_whitespace();
                        let first = values.next();
                        let second = values.next().or(first);
                        let parsed = [first, second].map(|v| match v {
                            Some("visible") => Some(0),
                            Some("hidden") => Some(1),
                            Some("clip") => Some(2),
                            Some("auto") => Some(3),
                            Some("scroll") => Some(4),
                            _ => None,
                        });
                        if values.next().is_none() && parsed.iter().all(Option::is_some) {
                            for (axis, v) in parsed.into_iter().enumerate() {
                                set!(61 + axis, style.overflow[axis], v);
                            }
                        } else {
                            recognized = false;
                        }
                    }
                    "overflow-x" | "overflow-y" => {
                        let axis = usize::from(key.trim() == "overflow-y");
                        set!(
                            61 + axis,
                            style.overflow[axis],
                            match value {
                                "visible" => Some(0),
                                "hidden" => Some(1),
                                "clip" => Some(2),
                                "auto" => Some(3),
                                "scroll" => Some(4),
                                _ => None,
                            }
                        );
                    }
                    "border-radius" => set!(
                        52,
                        style.border_radius,
                        decimal(value.strip_suffix("px").unwrap_or(value))
                            .filter(|n| *n <= 65_535_000)
                            .map(|n| ((n + 500) / 1000) as u16)
                    ),
                    "visibility" => set!(
                        59,
                        style.visibility,
                        match value {
                            "visible" => Some(0),
                            "hidden" => Some(1),
                            "inherit" => Some(if self.nodes[node as usize].parent == NONE {
                                0
                            } else {
                                self.nodes[self.nodes[node as usize].parent as usize]
                                    .style
                                    .visibility
                            }),
                            _ => None,
                        }
                    ),
                    "clip" => set!(54, style.clip, clip_rectangle(value)),
                    "object-fit" => {
                        set!(
                            51,
                            style.object_fit,
                            match value {
                                "fill" => Some(0),
                                "contain" => Some(1),
                                "cover" => Some(2),
                                "none" => Some(3),
                                "scale-down" => Some(4),
                                _ => None,
                            }
                        );
                    }
                    "color" => set!(
                        0,
                        style.color,
                        if value == "inherit" {
                            let parent = self.nodes[node as usize].parent;
                            Some(if parent == NONE {
                                Node::EMPTY.style.color
                            } else {
                                self.nodes[parent as usize].style.color
                            })
                        } else {
                            color(value)
                        }
                    ),
                    "background" | "background-color" => {
                        if let Some((color, alpha)) = background_color(value) {
                            if rank >= ranks[1] {
                                style.background = color;
                                style.background_alpha = alpha;
                                ranks[1] = rank;
                            }
                        } else {
                            recognized = false;
                        }
                    }
                    "font-size" => {
                        let parent = self.nodes[node as usize].parent;
                        let inherited = if parent == NONE || self.text(self.nodes[node as usize].tag) == "html" {
                            16 * 64
                        } else {
                            self.nodes[parent as usize].style.font_size_fixed()
                        };
                        let size = match value {
                            "inherit" | "unset" => Some((
                                i32::from(inherited + 32) / 64,
                                (i32::from(inherited) - (i32::from(inherited + 32) / 64) * 64) as i16,
                            )),
                            "initial" | "medium" => Some((16, 0)),
                            _ => fonts::relative_size(
                                value,
                                inherited,
                                if self.text(self.nodes[node as usize].tag) == "html" {
                                    16 * 64
                                } else {
                                    self.root_font_fixed
                                },
                            ),
                        };
                        set!(2, (style.font, style.font_delta), size);
                    }
                    "font-family" => {
                        let family = if value == "inherit" {
                            Some(self.nodes[node as usize].parent)
                                .filter(|p| *p != NONE)
                                .map(|p| self.nodes[p as usize].style.font_family)
                                .or(Some(Node::EMPTY.style.font_family))
                        } else if fonts::valid_families(value) {
                            Some(Span {
                                start: (value.as_ptr() as usize - self.strings.as_ptr() as usize)
                                    as u32,
                                len: value.len() as u32,
                            })
                        } else {
                            None
                        };
                        set!(38, style.font_family, family);
                    }
                    "letter-spacing" => {
                        let parent = self.nodes[node as usize].parent;
                        set!(
                            60,
                            style.letter_spacing,
                            if value == "inherit" {
                                Some(if parent == NONE {
                                    fonts::LetterSpacing::Normal
                                } else {
                                    self.nodes[parent as usize].style.letter_spacing
                                })
                            } else {
                                fonts::LetterSpacing::parse(value)
                            }
                        );
                    }
                    "font-weight" => {
                        let parent = self.nodes[node as usize].parent;
                        let inherited = if parent == NONE {
                            400
                        } else {
                            self.nodes[parent as usize].style.font_weight
                        };
                        set!(
                            39,
                            style.font_weight,
                            if value == "inherit" {
                                Some(inherited)
                            } else {
                                fonts::weight(value, inherited)
                            }
                        );
                    }
                    "line-height" => {
                        let parent = self.nodes[node as usize].parent;
                        set!(
                            40,
                            style.line_height,
                            if value == "inherit" {
                                Some(if parent == NONE {
                                    fonts::LineHeight::Normal
                                } else {
                                    self.nodes[parent as usize].style.line_height
                                })
                            } else {
                                fonts::LineHeight::parse(value)
                            }
                        );
                    }
                    "width" | "height" => {
                        let parsed = if value == "auto" {
                            Some((None, Span::default()))
                        } else if value.starts_with('-') {
                            None
                        } else if let Some(px) = length(value) {
                            Some((Some(px), Span::default()))
                        } else {
                            self.dimension_span(value).map(|span| (None, span))
                        };
                        let index = if key.trim() == "width" { 3 } else { 4 };
                        if let Some((pixels, expression)) = parsed {
                            if rank >= ranks[index] {
                                if index == 3 {
                                    style.width = pixels;
                                    style.width_value = expression;
                                } else {
                                    style.height = pixels;
                                    style.height_value = expression;
                                }
                                ranks[index] = rank;
                            }
                        } else {
                            recognized = false;
                        }
                    }
                    "position" => set!(
                        41,
                        style.position,
                        match value {
                            "static" => Some(0),
                            "relative" => Some(1),
                            "absolute" => Some(2),
                            "fixed" => Some(3),
                            _ => None,
                        }
                    ),
                    "text-align" => set!(
                        42,
                        style.text_align,
                        match value {
                            "left" | "start" => Some(0),
                            "center" => Some(1),
                            "right" => Some(2),
                            _ => None,
                        }
                    ),
                    "top" | "right" | "bottom" | "left" | "inset-inline-start"
                    | "inset-inline-end" | "inset-block-start" | "inset-block-end" => {
                        let side = match key.trim() {
                            "top" | "inset-block-start" => 0,
                            "right" | "inset-inline-end" => 1,
                            "bottom" | "inset-block-end" => 2,
                            _ => 3,
                        };
                        let parsed = if value == "auto" {
                            Some(Span::default())
                        } else {
                            self.dimension_span(value)
                        };
                        set!(43 + side, style.inset[side], parsed);
                    }
                    "z-index" => set!(
                        47,
                        style.z_index,
                        if value == "auto" {
                            Some(None)
                        } else {
                            value.parse::<u16>().ok().filter(|v| *v < 32767).map(Some)
                        }
                    ),
                    "min-height" => {
                        let pixels = length(value);
                        if let Some(pixels) = pixels {
                            if rank >= ranks[48] {
                                style.min_height = Some(pixels);
                                style.flex.min_zero =
                                    (style.flex.min_zero & !2) | if pixels == 0 { 2 } else { 0 };
                                ranks[48] = rank;
                            }
                        } else {
                            recognized = false;
                        }
                    }
                    "max-width" => set!(
                        49,
                        style.max_width,
                        if value == "none" {
                            Some(None)
                        } else {
                            length(value).map(Some)
                        }
                    ),
                    "max-height" => set!(
                        50,
                        style.max_height,
                        if value == "none" {
                            Some(None)
                        } else {
                            length(value).map(Some)
                        }
                    ),
                    "display" => set!(
                        5,
                        style.display,
                        match value {
                            "none" => Some(0),
                            "inline" => Some(1),
                            "block" => Some(2),
                            "flex" => Some(3),
                            "grid" => Some(4),
                            "contents" => Some(5),
                            "inline-block" => Some(6),
                            "inherit" => Some(if self.nodes[node as usize].parent == NONE {
                                Node::EMPTY.style.display
                            } else {
                                self.nodes[self.nodes[node as usize].parent as usize]
                                    .style
                                    .display
                            }),
                            _ => None,
                        }
                    ),
                    "box-sizing" if value == "border-box" => {}
                    "grid-template-columns" => {
                        let parsed = grid_tracks(value);
                        let valid = parsed.is_some();
                        if rank >= ranks[36] {
                            style.grid.unsupported =
                                (style.grid.unsupported & !1) | u8::from(!valid);
                            if let Some(parsed) = parsed {
                                style.grid.columns = parsed.columns;
                                style.grid.track_min = parsed.track_min;
                                style.grid.auto_repeat = parsed.auto_repeat;
                                style.grid.count = parsed.count;
                            }
                            ranks[36] = rank;
                        }
                        recognized = valid;
                    }
                    "grid-column" | "grid-row" | "grid-area" => {
                        let area = key.trim() == "grid-area";
                        if let Some(placement) = grid_placement(value, if area { 4 } else { 2 }) {
                            recognized = placement.iter().all(|p| *p != u8::MAX);
                            for i in 0..if area { 4 } else { 2 } {
                                let side = if area {
                                    i
                                } else {
                                    i * 2 + usize::from(key.trim() == "grid-column")
                                };
                                if rank >= ranks[55 + side] {
                                    style.grid.placement[side] = placement[i];
                                    ranks[55 + side] = rank;
                                }
                            }
                        } else {
                            recognized = false;
                        }
                    }
                    "grid-template-rows" | "grid-auto-flow" | "grid-auto-columns"
                    | "grid-auto-rows" | "grid-template" | "grid" => {
                        // Never silently apply auto-placement when explicit placement was requested.
                        if rank >= ranks[37] {
                            style.grid.unsupported |= 2;
                            ranks[37] = rank;
                        }
                        recognized = false;
                    }
                    "flex-direction" => {
                        let direction = match value {
                            "row" => Some(0),
                            "column" => Some(1),
                            "row-reverse" => Some(2),
                            "column-reverse" => Some(3),
                            _ => None,
                        };
                        if rank >= ranks[22] {
                            style.flex.unsupported =
                                (style.flex.unsupported & !1) | u8::from(direction.is_none());
                        }
                        set!(22, style.flex.direction, direction);
                        if direction.is_none() && rank >= ranks[22] {
                            ranks[22] = rank;
                        }
                    }
                    "flex-wrap" => {
                        if rank >= ranks[23] {
                            style.flex.unsupported = (style.flex.unsupported & !2)
                                | if value == "nowrap" { 0 } else { 2 };
                            ranks[23] = rank;
                        }
                        recognized = value == "nowrap";
                    }
                    "justify-content" => {
                        let justify = match value {
                            "normal" | "flex-start" => Some(0),
                            "flex-end" => Some(1),
                            "start" => Some(6),
                            "end" => Some(7),
                            "center" => Some(2),
                            "space-between" => Some(3),
                            "space-around" => Some(4),
                            "space-evenly" => Some(5),
                            _ => None,
                        };
                        if rank >= ranks[24] {
                            style.flex.unsupported = (style.flex.unsupported & !4)
                                | if justify.is_some() { 0 } else { 4 };
                        }
                        set!(24, style.flex.justify, justify);
                        if justify.is_none() && rank >= ranks[24] {
                            ranks[24] = rank;
                        }
                    }
                    "align-items" => {
                        let align = match value {
                            "normal" | "stretch" => Some(0),
                            "flex-start" | "start" => Some(1),
                            "flex-end" | "end" => Some(2),
                            "center" => Some(3),
                            _ => None,
                        };
                        if rank >= ranks[25] {
                            style.flex.unsupported =
                                (style.flex.unsupported & !8) | if align.is_some() { 0 } else { 8 };
                        }
                        set!(25, style.flex.align, align);
                        if align.is_none() && rank >= ranks[25] {
                            ranks[25] = rank;
                        }
                    }
                    "justify-items" | "place-items" => {
                        let alignment = |value: &str| match value {
                            "normal" | "stretch" => Some(0),
                            "start" | "flex-start" => Some(1),
                            "end" | "flex-end" => Some(2),
                            "center" => Some(3),
                            _ => None,
                        };
                        let mut parts = value.split_whitespace();
                        let first = parts.next().and_then(alignment);
                        let second = parts.next().map_or(first, alignment);
                        let valid = first.is_some()
                            && second.is_some()
                            && parts.next().is_none()
                            && (key.trim() == "place-items" || first == second);
                        let justify = if valid { second } else { None };
                        if rank >= ranks[53] {
                            style.grid.unsupported = (style.grid.unsupported & !4)
                                | if justify.is_some() { 0 } else { 4 };
                        }
                        set!(53, style.grid.justify, justify);
                        if key.trim() == "place-items" {
                            let align = if valid { first } else { None };
                            if rank >= ranks[25] {
                                style.flex.unsupported = (style.flex.unsupported & !8)
                                    | if align.is_some() { 0 } else { 8 };
                            }
                            set!(25, style.flex.align, align);
                        }
                        if !valid {
                            if rank >= ranks[53] {
                                ranks[53] = rank;
                            }
                            if key.trim() == "place-items" && rank >= ranks[25] {
                                ranks[25] = rank;
                            }
                            recognized = false;
                        }
                    }
                    "gap" => {
                        let mut parts = value.split_whitespace();
                        let first = parts.next().and_then(length);
                        let second = parts.next().map_or(first, length);
                        if first.is_some() && second.is_some() && parts.next().is_none() {
                            set!(26, style.flex.gap[0], first);
                            set!(27, style.flex.gap[1], second);
                        } else {
                            recognized = false;
                        }
                    }
                    "row-gap" => set!(26, style.flex.gap[0], length(value)),
                    "column-gap" => set!(27, style.flex.gap[1], length(value)),
                    "flex-grow" => set!(28, style.flex.grow, value.parse::<u16>().ok()),
                    "flex-shrink" => set!(29, style.flex.shrink, value.parse::<u16>().ok()),
                    "flex-basis" => {
                        let basis = if value == "auto" {
                            Some(None)
                        } else if value == "0%" {
                            Some(Some(0))
                        } else {
                            length(value).map(Some)
                        };
                        if basis.is_some() && rank >= ranks[30] {
                            style.flex.basis_percent = value == "0%";
                        }
                        set!(30, style.flex.basis, basis);
                    }
                    "flex" => {
                        let parsed = match value {
                            "none" => Some((0, 0, None)),
                            "auto" => Some((1, 1, None)),
                            "initial" => Some((0, 1, None)),
                            _ => value.parse::<u16>().ok().map(|v| (v, 1, Some(0))),
                        };
                        if let Some((grow, shrink, basis)) = parsed {
                            if rank >= ranks[30] {
                                style.flex.basis_percent = value.parse::<u16>().is_ok();
                            }
                            set!(28, style.flex.grow, Some(grow));
                            set!(29, style.flex.shrink, Some(shrink));
                            set!(30, style.flex.basis, Some(basis));
                        } else {
                            recognized = false;
                        }
                    }
                    "min-width" if value == "0" || value == "0px" => {
                        let bit = 1;
                        let index = 31;
                        if rank >= ranks[index] {
                            style.flex.min_zero |= bit;
                            ranks[index] = rank;
                        }
                    }
                    "margin" | "padding" => {
                        if let Some((e, auto)) = edges(value, key.trim() == "margin",
                            |value| if key.trim() == "margin" {
                                self.box_length(value, node, style.font_size_fixed())
                            } else {
                                self.padding_length(value, node, style.font_size_fixed())
                            }) {
                            let base = if key.trim() == "margin" { 6 } else { 10 };
                            let spans = self.relative_box_spans(value);
                            for j in 0..4 {
                                if rank >= ranks[base + j] {
                                    box_values[base - 6 + j] = spans[j];
                                    if base == 6 {
                                        style.margin[j] = e[j];
                                        style.flex.margin_auto = (style.flex.margin_auto
                                            & !(1 << j))
                                            | (auto & (1 << j));
                                    } else {
                                        style.padding[j] = e[j];
                                    }
                                    ranks[base + j] = rank;
                                }
                            }
                        } else {
                            recognized = false;
                        }
                    }
                    "margin-top" | "margin-right" | "margin-bottom" | "margin-left" => {
                        let side = match key.trim() {
                            "margin-top" => 0,
                            "margin-right" => 1,
                            "margin-bottom" => 2,
                            _ => 3,
                        };
                        let n = if value == "auto" {
                            Some(0)
                        } else {
                            self.box_length(value, node, style.font_size_fixed())
                        };
                        if rank >= ranks[6 + side] && n.is_some() {
                            box_values[side] = self.relative_box_span(value);
                            style.flex.margin_auto = (style.flex.margin_auto & !(1 << side))
                                | if value == "auto" { 1 << side } else { 0 };
                        }
                        set!(6 + side, style.margin[side], n);
                    }
                    "padding-top" | "padding-right" | "padding-bottom" | "padding-left" => {
                        let side = match key.trim() { "padding-top" => 0, "padding-right" => 1, "padding-bottom" => 2, _ => 3 };
                        let pixels = self.padding_length(value, node, style.font_size_fixed());
                        if rank >= ranks[10 + side] && pixels.is_some() {
                            box_values[4 + side] = self.relative_box_span(value);
                        }
                        set!(10 + side, style.padding[side], pixels);
                    }
                    "border-width" => set!(14, style.border, length(value)),
                    "border-color" => set!(15, style.border_color, color(value)),
                    "border" if matches!(value, "0" | "0px" | "none") => {
                        set!(14, style.border, Some(0))
                    }
                    "border" => {
                        let mut p = value.split_whitespace();
                        let w = p.next().and_then(length);
                        let solid = p.next() == Some("solid");
                        let c = p.next().and_then(color);
                        if solid && w.is_some() && c.is_some() && p.next().is_none() {
                            set!(14, style.border, w);
                            set!(15, style.border_color, c);
                        } else {
                            recognized = false;
                        }
                    }
                    key if key.starts_with("--") => {}
                    _ => recognized = false,
                }
                if !recognized {
                    self.css_ignored += 1;
                }
            } else if !decl.is_empty() {
                self.css_ignored += 1;
            }
            offset += consumed;
        }
    }
    pub fn compute(&mut self) {
        self.compute_order = 0;
        self.work_interrupted.set(false);
        self.selector_exhausted.set(false);
        for entry in &self.scoped_properties {
            entry.set(ScopedProperty::EMPTY);
        }
        self.scoped_properties_active = true;
        #[cfg(test)]
        { self.scoped_properties_active = !self.scoped_properties_disabled; }
        // DOM is arena-ordered on parse; mutations can reparent later nodes, so traverse the tree.
        self.compute_node(0, Node::EMPTY.style, 0);
        self.scoped_properties_active = false;
        let root_style = self.nodes[..self.count]
            .iter()
            .find(|n| self.text(n.tag) == "html")
            .map_or(self.nodes[0].style, |n| n.style);
        self.root_font_fixed = root_style.font_size_fixed();
        if self.selector_exhausted.get() {
            self.css_ignored += 1;
        }
    }
    #[inline(never)]
    fn compute_node(&mut self, node: u16, inherited: Style, depth: usize) {
        if depth >= 32 {
            return;
        }
        let root = node;
        let mut node = node;
        let mut inherited = inherited;
        let mut depth = depth;
        loop {
            if self.compute_order % 16 == 0 && self.check_work().is_err() {
                return;
            }
            let style = self.compute_style(node, inherited);
            self.nodes[node as usize].style = style;
            let child = self.nodes[node as usize].first;
            if child != NONE && depth + 1 < 32 {
                node = child;
                inherited = style;
                depth += 1;
                continue;
            }
            loop {
                if node == root {
                    return;
                }
                let next = self.nodes[node as usize].next;
                if next != NONE {
                    node = next;
                    inherited = self.nodes[self.nodes[node as usize].parent as usize].style;
                    break;
                }
                node = self.nodes[node as usize].parent;
                depth -= 1;
            }
        }
    }
    #[inline(never)]
    fn compute_style(&mut self, node: u16, inherited: Style) -> Style {
        self.nodes[node as usize].tree_order = self.compute_order;
        self.nodes[node as usize].aligned_line = 0;
        self.compute_order += 1;
        let n = self.nodes[node as usize];
        let tag = self.text(n.tag);
        let block = [
            "body",
            "html",
            "div",
            "section",
            "article",
            "header",
            "footer",
            "main",
            "nav",
            "aside",
            "figure",
            "figcaption",
            "address",
            "dl",
            "dt",
            "dd",
            "p",
            "pre",
            "ul",
            "ol",
            "li",
            "h1",
            "h2",
            "h3",
            "h4",
            "blockquote",
            "hr",
        ]
        .contains(&tag);
        let mut style = Style {
            color: inherited.color,
            font: inherited.font,
            font_delta: inherited.font_delta,
            font_family: inherited.font_family,
            font_weight: inherited.font_weight,
            letter_spacing: inherited.letter_spacing,
            line_height: inherited.line_height,
            text_align: inherited.text_align,
            visibility: inherited.visibility,
            white_space: inherited.white_space,
            width: (n.image.hints[0] != 0).then_some(i32::from(n.image.hints[0])),
            height: (n.image.hints[1] != 0).then_some(i32::from(n.image.hints[1])),
            display: if block { 2 } else { 1 },
            ..Style::default()
        };
        if [
            "head", "style", "script", "meta", "link", "title", "base", "source",
        ]
        .contains(&tag)
        {
            style.display = 0;
        }
        if tag == "body"
            && (n.parent == NONE || self.text(self.nodes[n.parent as usize].tag) != "html")
        {
            style.font = 14;
            style.font_delta = 0;
        }
        if tag == "html" {
            style.font = 16;
            style.font_delta = 0;
        }
        if tag == "p" {
            style.margin = [7, 0, 7, 0];
        }
        if tag == "h1" {
            style.font = 28;
            style.font_delta = 0;
            style.margin = [7, 0, 7, 0];
        }
        if tag == "h2" {
            style.font = 21;
            style.font_delta = 0;
            style.margin = [7, 0, 7, 0];
        }
        if tag == "a" {
            style.color = 0x0066bb;
        }
        if tag == "button" {
            style.background = Some(0xddeeff);
            style.padding = [4, 8, 4, 8];
            style.border = 1;
            style.border_color = 0x507080;
        }
        if tag == "video" {
            style.display = 2;
            style.width = Some(320);
            style.height = Some(240);
            style.background = Some(0);
        }
        let mut ranks = [0u64; 65];
        let mut box_values = [Span::default(); 8];
        let subject_mask = self.node_selector_mask(node);
        for i in 0..self.rule_count {
            let rule = self.rules[i];
            if rule.subject_masks.iter().all(|&required| required & subject_mask != required)
                || !rule
                .media
                .matches(self.viewport_width, self.viewport_height)
            {
                continue;
            }
            let score = selector_list(self.text(rule.selector))
                .filter_map(|s| self.selector(node, s.trim()))
                .max();
            if let Some(score) = score {
                self.declarations(
                    &mut style,
                    &mut ranks,
                    &mut box_values,
                    rule.declarations,
                    score,
                    i + 1,
                    node,
                );
            }
        }
        self.declarations(
            &mut style,
            &mut ranks,
            &mut box_values,
            n.inline,
            1000,
            self.rule_count + 1,
            node,
        );
        if style.display == 3 && style.flex.unsupported != 0 {
            style.display = 2;
            self.css_ignored += 1;
        }
        if node == 0 || self.text(n.tag) == "html" {
            self.root_font_fixed = style.font_size_fixed();
        }
        for (side, span) in box_values.into_iter().enumerate() {
            if span.len != 0 {
                if let Some(pixels) = self.box_length(self.text(span), node, style.font_size_fixed()) {
                    if side < 4 { style.margin[side] = pixels; }
                    else { style.padding[side - 4] = pixels.max(0); }
                } else {
                    self.css_ignored += 1;
                }
            }
        }
        style.line_height = style.line_height.computed_fixed(style.font_size_fixed());
        style.letter_spacing = style.letter_spacing.computed_fixed(style.font_size_fixed());
        if style.overflow.iter().any(|v| matches!(v, 1 | 3 | 4)) {
            for axis in &mut style.overflow {
                if *axis == 2 {
                    *axis = 1;
                } else if *axis == 0 {
                    *axis = 3;
                }
            }
        }
        if node == 0 || self.text(n.tag) == "html" {
            self.root_font_fixed = style.font_size_fixed();
        }
        style
    }
    pub fn set_style(&mut self, node: u16, property: &str, value: &str) -> Result<(), Error> {
        let old = self.nodes[node as usize].inline;
        let start = self.used;
        // Copy through a fixed small buffer to avoid borrowing the pool across writes.
        if old.len > 4096 {
            return Err(Error::Strings);
        }
        let mut copy = [0; 4096];
        copy[..old.len as usize].copy_from_slice(self.text(old).as_bytes());
        self.store(&copy[..old.len as usize])?;
        self.store(b";")?;
        self.store(property.as_bytes())?;
        self.store(b":")?;
        self.store(value.as_bytes())?;
        self.nodes[node as usize].inline = Span {
            start: start as u32,
            len: (self.used - start) as u32,
        };
        Ok(())
    }
}
