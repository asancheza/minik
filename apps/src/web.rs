#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    BadRequest,
    Forbidden,
    TooLong,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextEncoding {
    Utf8,
    Windows1252,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EncodingError {
    Unsupported,
    InvalidUtf8,
    Capacity,
}
impl core::fmt::Display for EncodingError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Unsupported => "unsupported declared document encoding",
            Self::InvalidUtf8 => "invalid UTF-8 document",
            Self::Capacity => "decoded document exceeds response capacity",
        })
    }
}
fn encoding_label(label: &[u8]) -> Result<TextEncoding, EncodingError> {
    let label = label.trim_ascii();
    if [b"utf-8".as_slice(), b"utf8"]
        .iter()
        .any(|v| label.eq_ignore_ascii_case(v))
    {
        return Ok(TextEncoding::Utf8);
    }
    if [
        b"windows-1252".as_slice(),
        b"cp1252",
        b"iso-8859-1",
        b"iso8859-1",
        b"latin1",
        b"latin-1",
        b"us-ascii",
        b"ascii",
    ]
    .iter()
    .any(|v| label.eq_ignore_ascii_case(v))
    {
        return Ok(TextEncoding::Windows1252);
    }
    Err(EncodingError::Unsupported)
}
fn charset(value: &[u8]) -> Option<&[u8]> {
    value.split(|&b| b == b';').find_map(|part| {
        let equals = part.iter().position(|&b| b == b'=')?;
        part[..equals]
            .trim_ascii()
            .eq_ignore_ascii_case(b"charset")
            .then(|| {
                part[equals + 1..]
                    .trim_ascii()
                    .strip_prefix(b"\"")
                    .and_then(|v| v.strip_suffix(b"\""))
                    .or_else(|| {
                        part[equals + 1..]
                            .trim_ascii()
                            .strip_prefix(b"'")
                            .and_then(|v| v.strip_suffix(b"'"))
                    })
                    .unwrap_or_else(|| part[equals + 1..].trim_ascii())
            })
    })
}
#[inline(never)]
pub fn document_encoding(
    headers: &[u8],
    body: &[u8],
    plain: bool,
) -> Result<TextEncoding, EncodingError> {
    if body.starts_with(b"\xef\xbb\xbf") {
        return Ok(TextEncoding::Utf8);
    }
    if body.starts_with(b"\xff\xfe") || body.starts_with(b"\xfe\xff") {
        return Err(EncodingError::Unsupported);
    }
    for header in headers.split(|&b| b == b'\n') {
        if let Some(colon) = header.iter().position(|&b| b == b':') {
            if header[..colon].eq_ignore_ascii_case(b"content-type") {
                if let Some(label) = charset(&header[colon + 1..]) {
                    return encoding_label(label);
                }
            }
        }
    }
    if !plain {
        let input = &body[..body.len().min(1024)];
        let mut i = 0;
        while i < input.len() {
            if input[i..].starts_with(b"<!--") {
                let Some(end) = input[i + 4..].windows(3).position(|v| v == b"-->") else {
                    break;
                };
                i += end + 7;
                continue;
            }
            if !input[i..]
                .get(..5)
                .is_some_and(|v| v.eq_ignore_ascii_case(b"<meta"))
                || !input
                    .get(i + 5)
                    .is_some_and(|b| b.is_ascii_whitespace() || *b == b'>')
            {
                if input[i] == b'<' {
                    let mut quote = None;
                    i += 1;
                    while i < input.len() {
                        let byte = input[i];
                        i += 1;
                        if quote == Some(byte) {
                            quote = None;
                        } else if quote.is_none() && matches!(byte, b'\'' | b'"') {
                            quote = Some(byte);
                        } else if quote.is_none() && byte == b'>' {
                            break;
                        }
                    }
                    continue;
                }
                i += 1;
                continue;
            }
            i += 5;
            let (mut direct, mut content, mut pragma) = (None, None, None);
            while i < input.len() && input[i] != b'>' {
                while i < input.len() && (input[i].is_ascii_whitespace() || input[i] == b'/') {
                    i += 1;
                }
                if input.get(i).is_none_or(|&byte| byte == b'>') {
                    break;
                }
                let start = i;
                while i < input.len()
                    && !input[i].is_ascii_whitespace()
                    && !matches!(input[i], b'=' | b'>' | b'/')
                {
                    i += 1;
                }
                let name = &input[start..i];
                while i < input.len() && input[i].is_ascii_whitespace() {
                    i += 1;
                }
                if input.get(i) != Some(&b'=') {
                    if i == start {
                        i += 1;
                    }
                    continue;
                }
                i += 1;
                while i < input.len() && input[i].is_ascii_whitespace() {
                    i += 1;
                }
                let quote = input.get(i).copied().filter(|b| matches!(b, b'\'' | b'"'));
                i += usize::from(quote.is_some());
                let start = i;
                while i < input.len()
                    && if let Some(quote) = quote {
                        input[i] != quote
                    } else {
                        !input[i].is_ascii_whitespace() && input[i] != b'>'
                    }
                {
                    i += 1;
                }
                let value = &input[start..i];
                if name.eq_ignore_ascii_case(b"charset") {
                    direct.get_or_insert(value);
                }
                if name.eq_ignore_ascii_case(b"content") {
                    content.get_or_insert(value);
                }
                if name.eq_ignore_ascii_case(b"http-equiv") {
                    pragma.get_or_insert(value);
                }
                i += usize::from(quote.is_some() && i < input.len());
            }
            if i == input.len() {
                break;
            }
            if let Some(label) = direct.or_else(|| {
                pragma
                    .filter(|value| value.eq_ignore_ascii_case(b"content-type"))
                    .and(content)
                    .and_then(charset)
            }) {
                return encoding_label(label);
            }
        }
    }
    Ok(TextEncoding::Utf8)
}
const WINDOWS_1252: [char; 32] = [
    '€', '\u{81}', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '\u{8d}', 'Ž', '\u{8f}',
    '\u{90}', '‘', '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '\u{9d}', 'ž', 'Ÿ',
];
fn legacy_character(byte: u8) -> char {
    if (0x80..=0x9f).contains(&byte) {
        WINDOWS_1252[usize::from(byte - 0x80)]
    } else {
        char::from(byte)
    }
}
#[inline(never)]
pub fn decode_document(
    storage: &mut [u8],
    length: usize,
    encoding: TextEncoding,
) -> Result<usize, EncodingError> {
    let source = storage.get(..length).ok_or(EncodingError::Capacity)?;
    if encoding == TextEncoding::Utf8 {
        core::str::from_utf8(source).map_err(|_| EncodingError::InvalidUtf8)?;
        let bom = usize::from(source.starts_with(b"\xef\xbb\xbf")) * 3;
        if bom != 0 {
            storage.copy_within(bom..length, 0);
        }
        return Ok(length - bom);
    }
    let needed = source.iter().try_fold(0usize, |total, &byte| {
        total
            .checked_add(legacy_character(byte).len_utf8())
            .ok_or(EncodingError::Capacity)
    })?;
    if needed > storage.len() {
        return Err(EncodingError::Capacity);
    }
    let mut end = needed;
    for index in (0..length).rev() {
        let character = legacy_character(storage[index]);
        end -= character.len_utf8();
        character.encode_utf8(&mut storage[end..]);
    }
    Ok(needed)
}

fn hex(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        b'A'..=b'F' => Some(byte - b'A' + 10),
        _ => None,
    }
}

pub fn path<'a>(root: &str, target: &str, output: &'a mut [u8; 128]) -> Result<&'a str, Error> {
    if !target.starts_with('/') || target.starts_with("//") || target.contains('#') {
        return Err(Error::BadRequest);
    }
    let target = target
        .split('?')
        .next()
        .ok_or(Error::BadRequest)?
        .as_bytes();
    if root.len() >= output.len() {
        return Err(Error::TooLong);
    }
    output[..root.len()].copy_from_slice(root.as_bytes());
    let mut len = root.len();
    let mut i = 0;
    while i < target.len() {
        let mut byte = target[i];
        if byte == b'%' {
            byte = hex(*target.get(i + 1).ok_or(Error::BadRequest)?)
                .zip(hex(*target.get(i + 2).ok_or(Error::BadRequest)?))
                .map(|(a, b)| a * 16 + b)
                .ok_or(Error::BadRequest)?;
            i += 2;
            // Encoded separators are rejected rather than normalized.
            if matches!(byte, b'/' | b'\\') {
                return Err(Error::Forbidden);
            }
        }
        if !(0x21..=0x7e).contains(&byte) || matches!(byte, b'\\' | b'%') {
            return Err(Error::Forbidden);
        }
        if len + 1 >= output.len() {
            return Err(Error::TooLong);
        }
        output[len] = byte;
        len += 1;
        i += 1;
    }
    let suffix = core::str::from_utf8(&output[root.len()..len]).map_err(|_| Error::BadRequest)?;
    if suffix != "/"
        && suffix
            .split('/')
            .skip(1)
            .any(|part| matches!(part, "." | ".." | ""))
    {
        return Err(Error::Forbidden);
    }
    if suffix == "/" {
        let index = b"index.html";
        if len + index.len() >= output.len() {
            return Err(Error::TooLong);
        }
        output[len..len + index.len()].copy_from_slice(index);
        len += index.len();
    }
    core::str::from_utf8(&output[..len]).map_err(|_| Error::BadRequest)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn declared_legacy_html_decodes_in_place_without_partial_capacity_effects() {
        let mut storage = [0; 32];
        let input = b"<p>Ol\xe1 \x80</p>";
        storage[..input.len()].copy_from_slice(input);
        let encoding = document_encoding(b"Content-Type: text/html\r\n",
            b"<!-- <meta charset=utf-8> --><META HTTP-EQUIV='content-type' CONTENT='text/html; charset=ISO-8859-1'>", false).unwrap();
        assert_eq!(encoding, TextEncoding::Windows1252);
        let length = decode_document(&mut storage, input.len(), encoding).unwrap();
        assert_eq!(
            core::str::from_utf8(&storage[..length]).unwrap(),
            "<p>Olá €</p>"
        );
        let mut short = *b"\xe1\x80";
        assert_eq!(
            decode_document(&mut short, 2, encoding),
            Err(EncodingError::Capacity)
        );
        assert_eq!(short, *b"\xe1\x80");
    }
    #[test]
    fn encoding_priority_quoted_metadata_and_invalid_utf8_are_explicit() {
        assert_eq!(
            document_encoding(
                b"Content-Type: text/html; charset=UTF-8",
                b"<meta charset=latin1>",
                false
            ),
            Ok(TextEncoding::Utf8)
        );
        assert_eq!(
            document_encoding(
                b"Content-Type: text/html; charset=latin1",
                b"\xef\xbb\xbf<p>ok</p>",
                false
            ),
            Ok(TextEncoding::Utf8)
        );
        assert_eq!(
            document_encoding(
                b"",
                b"<div title=\"<meta charset=latin1>\"><meta charset='utf-8'/>",
                false
            ),
            Ok(TextEncoding::Utf8)
        );
        assert_eq!(
            document_encoding(b"", b"<meta charset='latin1'/>", false),
            Ok(TextEncoding::Windows1252)
        );
        assert_eq!(
            document_encoding(b"", b"<meta charset=shift-jis>", false),
            Err(EncodingError::Unsupported)
        );
        assert_eq!(
            document_encoding(b"", b"<meta charset=latin1>", true),
            Ok(TextEncoding::Utf8)
        );
        let mut invalid = *b"\xff";
        assert_eq!(
            decode_document(&mut invalid, 1, TextEncoding::Utf8),
            Err(EncodingError::InvalidUtf8)
        );
        assert_eq!(invalid, *b"\xff");
        let mut bom = *b"\xef\xbb\xbfHi";
        assert_eq!(decode_document(&mut bom, 5, TextEncoding::Utf8), Ok(2));
        assert_eq!(&bom[..2], b"Hi");
    }
    #[test]
    fn scoped_decoding() {
        let mut p = [0; 128];
        assert_eq!(path("/data", "/doc.txt?v=1", &mut p), Ok("/data/doc.txt"));
        assert_eq!(path("/data/site", "/", &mut p), Ok("/data/site/index.html"));
        for target in [
            "/../x",
            "/%2e%2e/x",
            "/%2fetc",
            "/a\\b",
            "/a//b",
            "/%252e",
            "/%00",
            "/%1b",
        ] {
            assert_eq!(path("/data", target, &mut p), Err(Error::Forbidden));
        }
        assert_eq!(path("/data", "/%q1", &mut p), Err(Error::BadRequest));
    }
}
