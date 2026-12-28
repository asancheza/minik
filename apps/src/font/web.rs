//! Small font-face/source grammar and shared matching rules, not a CSS engine.
use super::Error;
pub const FACES: usize = 8;
pub const DESCRIPTORS: usize = 32;

#[derive(Clone, Copy)]
pub struct FaceRule<'a> {
    pub family: &'a str,
    pub weight: u16,
    pub weight_end: u16,
    pub sources: &'a str,
    pub ranges: &'a str,
}
pub fn unquote(value: &str) -> Result<&str, Error> {
    let value = value.trim();
    if value.contains('\\') {
        return Err(Error::Features);
    }
    if value.starts_with(['\'', '"']) {
        if value.len() < 2 || value.as_bytes().first() != value.as_bytes().last() {
            return Err(Error::Malformed);
        }
        Ok(&value[1..value.len() - 1])
    } else {
        Ok(value)
    }
}
fn trim_comments(value: &str) -> Result<&str, Error> {
    let bytes = value.as_bytes();
    let mut at = 0;
    let mut start = None;
    let mut end = 0;
    let mut quote = 0;
    while at < bytes.len() {
        let byte = bytes[at];
        if quote == 0 && bytes[at..].starts_with(b"/*") {
            let close = value[at + 2..].find("*/").ok_or(Error::Malformed)?;
            at += close + 4;
            continue;
        }
        if quote != 0 || !byte.is_ascii_whitespace() {
            start.get_or_insert(at);
            end = at + 1;
        }
        if quote != 0 {
            if byte == quote {
                quote = 0;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = byte;
        }
        at += 1;
    }
    if quote != 0 {
        return Err(Error::Malformed);
    }
    Ok(&value[start.unwrap_or(end)..end])
}
pub fn face_rule(declarations: &str) -> Result<FaceRule<'_>, Error> {
    let mut rule = FaceRule {
        family: "",
        weight: 400,
        weight_end: 400,
        sources: "",
        ranges: "",
    };
    for declaration in List::separated(declarations, b';') {
        let declaration = trim_comments(declaration)?;
        let Some((key, value)) = declaration.split_once(':') else {
            if declaration.trim().is_empty() {
                continue;
            }
            return Err(Error::Malformed);
        };
        let value = trim_comments(value)?;
        match trim_comments(key)? {
            "font-family" => {
                let family = unquote(value)?;
                if !value.starts_with(['\'', '"'])
                    && (!family.bytes().all(|b| {
                        b.is_ascii_alphanumeric()
                            || b.is_ascii_whitespace()
                            || b == b'-'
                            || b == b'_'
                            || b >= 128
                    }) || ["inherit", "initial", "unset", "revert"].contains(&family))
                {
                    return Err(Error::Features);
                }
                rule.family = family;
            }
            "font-weight" => {
                let mut values = value.split_whitespace();
                let parse = |value: &str| match value {
                    "normal" => Ok(400),
                    "bold" => Ok(700),
                    _ => value
                        .parse::<u16>()
                        .ok()
                        .filter(|w| (1..=1000).contains(w))
                        .ok_or(Error::Features),
                };
                rule.weight = parse(values.next().ok_or(Error::Malformed)?)?;
                rule.weight_end = values.next().map(parse).transpose()?.unwrap_or(rule.weight);
                if values.next().is_some() || rule.weight > rule.weight_end {
                    return Err(Error::Malformed);
                }
            }
            "src" => rule.sources = value,
            "font-style" if value == "normal" => {}
            "font-display"
                if matches!(value, "auto" | "block" | "swap" | "fallback" | "optional") => {}
            "unicode-range" => {
                for range in List::new(value) {
                    parse_range(range)?;
                }
                rule.ranges = value;
            }
            _ => return Err(Error::Features),
        }
    }
    if rule.family.is_empty()
        || rule.family.len() > 128
        || rule.sources.is_empty()
        || rule.sources.len() > 4096
    {
        return Err(Error::Malformed);
    }
    Ok(rule)
}
pub struct List<'a> {
    remaining: &'a str,
    separator: u8,
}
impl<'a> List<'a> {
    pub fn new(value: &'a str) -> Self {
        Self::separated(value, b',')
    }
    fn separated(value: &'a str, separator: u8) -> Self {
        Self {
            remaining: value,
            separator,
        }
    }
}
impl<'a> Iterator for List<'a> {
    type Item = &'a str;
    fn next(&mut self) -> Option<Self::Item> {
        if self.remaining.is_empty() {
            return None;
        }
        let mut quote = 0u8;
        let mut depth = 0usize;
        let mut comment_end = 0;
        for (at, byte) in self.remaining.bytes().enumerate() {
            if at < comment_end {
                continue;
            }
            if quote == 0 && depth == 0 && self.remaining.as_bytes()[at..].starts_with(b"/*") {
                comment_end = self.remaining[at + 2..]
                    .find("*/")
                    .map_or(self.remaining.len(), |close| at + close + 4);
            } else if quote != 0 {
                if byte == quote {
                    quote = 0;
                }
            } else if byte == b'\'' || byte == b'"' {
                quote = byte;
            } else if byte == b'(' {
                depth += 1;
            } else if byte == b')' {
                depth = depth.saturating_sub(1);
            } else if byte == self.separator && depth == 0 {
                let item = self.remaining[..at].trim();
                self.remaining = &self.remaining[at + 1..];
                return Some(item);
            }
        }
        let item = self.remaining.trim();
        self.remaining = "";
        Some(item)
    }
}
pub fn families(value: &str) -> impl Iterator<Item = &str> {
    List::new(value).filter_map(|name| unquote(name).ok())
}
pub fn family_matches(list: &str, name: &str) -> bool {
    families(list).any(|candidate| candidate.eq_ignore_ascii_case(name))
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GenericFamily {
    Sans,
    Serif,
    Mono,
}
pub fn generic_family(value: &str) -> Option<GenericFamily> {
    let name = unquote(value).ok()?;
    if [
        "Helvetica",
        "Arial",
        "-apple-system",
        "BlinkMacSystemFont",
        "Segoe UI",
        "Roboto",
        "Lato",
    ]
    .iter()
    .any(|alias| name.eq_ignore_ascii_case(alias))
    {
        return Some(GenericFamily::Sans);
    }
    if [
        "Times",
        "Times New Roman",
        "Georgia",
        "Linux Libertine",
        "Hoefler Text",
    ]
    .iter()
    .any(|alias| name.eq_ignore_ascii_case(alias))
    {
        return Some(GenericFamily::Serif);
    }
    if value.trim().starts_with(['\'', '"']) {
        return None;
    }
    if ["sans-serif", "system-ui", "ui-sans-serif"]
        .iter()
        .any(|v| name.eq_ignore_ascii_case(v))
    {
        Some(GenericFamily::Sans)
    } else if ["serif", "ui-serif", "cursive", "fantasy"]
        .iter()
        .any(|v| name.eq_ignore_ascii_case(v))
    {
        Some(GenericFamily::Serif)
    } else if ["monospace", "ui-monospace"]
        .iter()
        .any(|v| name.eq_ignore_ascii_case(v))
    {
        Some(GenericFamily::Mono)
    } else {
        None
    }
}
pub fn generic_fallback(value: &str) -> Option<bool> {
    generic_family(value).map(|family| family == GenericFamily::Sans)
}
pub fn proportional_fallback(list: &str) -> bool {
    List::new(list).find_map(generic_fallback).unwrap_or(false)
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Format {
    TrueType,
    Woff,
    Woff2,
    Unspecified,
}
pub struct Source<'a> {
    pub url: &'a str,
    pub format: Format,
}
pub fn source(value: &str) -> Result<Source<'_>, Error> {
    let rest = value.strip_prefix("url(").ok_or(Error::Features)?;
    let end = if rest.starts_with(['\'', '"']) {
        let quote = rest.as_bytes()[0] as char;
        let close = rest[1..].find(quote).ok_or(Error::Malformed)? + 1;
        if rest.as_bytes().get(close + 1) != Some(&b')') {
            return Err(Error::Malformed);
        }
        close + 1
    } else {
        rest.find(')').ok_or(Error::Malformed)?
    };
    let url = unquote(&rest[..end])?;
    if url.is_empty() || url.len() > 1100 {
        return Err(Error::Malformed);
    }
    let tail = rest[end + 1..].trim();
    let format = if tail.is_empty() {
        Format::Unspecified
    } else if let Some(value) = tail
        .strip_prefix("format(")
        .and_then(|v| v.strip_suffix(')'))
    {
        match unquote(value)? {
            "truetype" => Format::TrueType,
            "woff" => Format::Woff,
            "woff2" => Format::Woff2,
            _ => return Err(Error::Format),
        }
    } else {
        return Err(Error::Features);
    };
    Ok(Source { url, format })
}
fn parse_range(value: &str) -> Result<(u32, u32), Error> {
    let raw = value
        .strip_prefix("U+")
        .or_else(|| value.strip_prefix("u+"))
        .ok_or(Error::Malformed)?;
    if raw.len() > 13 {
        return Err(Error::Malformed);
    }
    let parse = |s| u32::from_str_radix(s, 16).map_err(|_| Error::Malformed);
    let (start, end) = if let Some((a, b)) = raw.split_once('-') {
        (parse(a)?, parse(b)?)
    } else if raw.contains('?') {
        let wildcard = raw.find('?').ok_or(Error::Malformed)?;
        if !raw[..wildcard].bytes().all(|b| b.is_ascii_hexdigit())
            || !raw[wildcard..].bytes().all(|b| b == b'?')
            || raw.len() > 6
        {
            return Err(Error::Malformed);
        }
        let mut start = 0u32;
        let mut end = 0u32;
        for byte in raw.bytes() {
            let digit = (byte as char).to_digit(16).unwrap_or(0);
            start = start * 16 + digit;
            end = end * 16 + if byte == b'?' { 15 } else { digit };
        }
        (start, end)
    } else {
        let code = parse(raw)?;
        (code, code)
    };
    if start > end || end > 0x10ffff {
        return Err(Error::Malformed);
    }
    Ok((start, end))
}
pub fn in_ranges(ranges: &str, character: char) -> bool {
    ranges.is_empty()
        || List::new(ranges)
            .any(|r| parse_range(r).is_ok_and(|(a, b)| (a..=b).contains(&(character as u32))))
}
/// Lower rank is preferred by CSS's asymmetric 400/500 search.
pub fn weight_rank(requested: u16, candidate: u16) -> u32 {
    let (group, distance) = if (400..=500).contains(&requested) {
        if candidate >= requested && candidate <= 500 {
            (0, candidate - requested)
        } else if candidate < requested {
            (1, requested - candidate)
        } else {
            (2, candidate - 500)
        }
    } else if requested < 400 {
        if candidate <= requested {
            (0, requested - candidate)
        } else {
            (1, candidate - requested)
        }
    } else if candidate >= requested {
        (0, candidate - requested)
    } else {
        (1, requested - candidate)
    };
    group as u32 * 2000 + u32::from(distance)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn face_comments_preserve_sources_and_do_not_become_descriptors() {
        let rule = face_rule("/* before; colon: */font-family: /* name */ 'Face';font-style:normal;font-weight:600;src:url('font/*literal;*/.woff2') format('woff2'); /* copyright: owner; all rights reserved */").unwrap();
        assert_eq!(rule.family, "Face");
        assert_eq!(rule.weight, 600);
        assert_eq!(source(rule.sources).unwrap().url, "font/*literal;*/.woff2");
        let rule = face_rule(
            "font-family:'Face'/* name */;src:url('face.woff2') format('woff2')/* source */",
        )
        .unwrap();
        assert_eq!(source(rule.sources).unwrap().format, Format::Woff2);
        assert!(matches!(
            face_rule("font-family:'Face';src:url('face.woff2');/* unfinished"),
            Err(Error::Malformed)
        ));
        assert!(matches!(
            face_rule("font-family:'Face';src:url('face.woff2');font-style:italic;/* copyright */"),
            Err(Error::Features)
        ));
    }
    #[test]
    fn generic_fallback_respects_family_order_and_quoted_names() {
        assert!(proportional_fallback(
            "'SF Pro', Helvetica, Arial, sans-serif"
        ));
        assert!(proportional_fallback("'Missing', system-ui"));
        assert!(!proportional_fallback("Missing, monospace, sans-serif"));
        assert!(!proportional_fallback("serif, Arial"));
        assert!(!proportional_fallback("'sans-serif'"));
        assert!(!proportional_fallback("Unknown"));
    }
    #[test]
    fn source_lists_keep_quoted_delimiters_and_report_unsupported_formats() {
        let rule=face_rule("font-family:'A,B';font-weight:400 700;src:local('No'),url('font;a,b.woff2') format('woff2');unicode-range:U+00??,U+400-4ff").unwrap();
        assert_eq!(rule.family, "A,B");
        let mut sources = List::new(rule.sources);
        assert!(matches!(
            source(sources.next().unwrap()),
            Err(Error::Features)
        ));
        let supported = source(sources.next().unwrap()).unwrap();
        assert_eq!(supported.url, "font;a,b.woff2");
        assert_eq!(supported.format, Format::Woff2);
        assert!(in_ranges(rule.ranges, 'Á'));
        assert!(in_ranges(rule.ranges, 'Ж'));
        assert!(!in_ranges(rule.ranges, '中'));
        for invalid in [
            "url('missing)",
            "url('x') unexpected",
            "url('x') format('opentype')",
        ] {
            assert!(source(invalid).is_err());
        }
        for invalid in [
            "font-family:inherit;src:url(x)",
            "font-family:A,B;src:url(x)",
            "font-family:A;src:url(x);unicode-range:U+?A",
        ] {
            assert!(face_rule(invalid).is_err());
        }
        assert!(weight_rank(400, 500) < weight_rank(400, 300));
        assert!(weight_rank(600, 700) < weight_rank(600, 500));
        assert!(weight_rank(300, 200) < weight_rank(300, 400));
    }
}
