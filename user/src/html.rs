use crate::{buffer::Buffer, http::Url};
use core::fmt::Write;

pub trait Output {
    fn line(&mut self, line: &str);
    fn interactive(&self) -> bool {
        false
    }
    fn link(&mut self, _url: &str) -> Option<usize> {
        None
    }
}

struct Text<'a, O> {
    line: Buffer<80>,
    space: bool,
    output: &'a mut O,
}

impl<O: Output> Text<'_, O> {
    fn newline(&mut self) {
        if !self.line.bytes().is_empty() {
            self.output.line(self.line.text());
            self.line.clear();
        }
        self.space = false;
    }

    fn character(&mut self, byte: u8) {
        if byte.is_ascii_whitespace() {
            self.space = !self.line.bytes().is_empty();
            return;
        }
        if self.line.bytes().len() + usize::from(self.space) >= 76 {
            self.newline();
        }
        if self.space {
            self.line.write_char(' ').expect("bounded HTML line");
            self.space = false;
        }
        if self.line.bytes().len() == 76 {
            self.newline();
        }
        self.line
            .write_char(char::from(byte))
            .expect("bounded HTML line");
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            if byte.is_ascii_whitespace() || (0x20..=0x7e).contains(&byte) {
                self.character(byte);
            } else {
                let mut escaped = Buffer::<4>::default();
                write!(escaped, "\\x{:02x}", byte).expect("four-byte escape");
                for &byte in escaped.bytes() {
                    self.character(byte);
                }
            }
        }
    }
}

fn end_tag(bytes: &[u8]) -> Option<usize> {
    let mut quote = None;
    for (i, &byte) in bytes.iter().enumerate() {
        if let Some(delimiter) = quote {
            if byte == delimiter {
                quote = None;
            }
        } else if byte == b'\'' || byte == b'"' {
            quote = Some(byte);
        } else if byte == b'>' {
            return Some(i);
        }
    }
    None
}

fn attribute<'a>(mut bytes: &'a [u8], wanted: &[u8]) -> Option<&'a [u8]> {
    while !bytes.is_empty() {
        bytes = bytes.trim_ascii_start();
        if bytes.is_empty() {
            break;
        }
        let length = bytes
            .iter()
            .position(|b| b.is_ascii_whitespace() || *b == b'=')
            .unwrap_or(bytes.len());
        let name = &bytes[..length];
        bytes = bytes[length..].trim_ascii_start();
        if bytes.first() != Some(&b'=') {
            if length == 0 {
                bytes = &bytes[1..];
            }
            continue;
        }
        bytes = bytes[1..].trim_ascii_start();
        let (value, rest) = if let Some(&quote @ (b'\'' | b'"')) = bytes.first() {
            let end = bytes[1..].iter().position(|b| *b == quote)? + 1;
            (&bytes[1..end], &bytes[end + 1..])
        } else {
            let end = bytes
                .iter()
                .position(u8::is_ascii_whitespace)
                .unwrap_or(bytes.len());
            (&bytes[..end], &bytes[end..])
        };
        if name.eq_ignore_ascii_case(wanted) {
            return Some(value);
        }
        bytes = rest;
    }
    None
}

pub fn entity(bytes: &[u8]) -> Option<u8> {
    match bytes {
        b"amp" => Some(b'&'),
        b"lt" => Some(b'<'),
        b"gt" => Some(b'>'),
        b"quot" => Some(b'"'),
        b"apos" => Some(b'\''),
        b"nbsp" => Some(b' '),
        _ => {
            let number = core::str::from_utf8(bytes.strip_prefix(b"#")?).ok()?;
            let value = if let Some(hex) = number.strip_prefix(['x', 'X']) {
                u32::from_str_radix(hex, 16).ok()?
            } else {
                number.parse::<u32>().ok()?
            };
            if value == 160 {
                Some(b' ')
            } else {
                u8::try_from(value).ok().filter(|b| b.is_ascii())
            }
        }
    }
}

fn decoded(output: &mut Text<'_, impl Output>, bytes: &[u8]) {
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'&' {
            if let Some(end) = bytes[i..].iter().take(16).position(|b| *b == b';') {
                if let Some(byte) = entity(&bytes[i + 1..i + end]) {
                    output.bytes(&[byte]);
                    i += end + 1;
                    continue;
                }
            }
        }
        output.bytes(&bytes[i..i + 1]);
        i += 1;
    }
}

pub fn render(body: &[u8], base: &Url) {
    struct Dump;
    impl Output for Dump {
        fn line(&mut self, line: &str) {
            crate::println!("{}", line);
        }
    }
    render_to(body, base, &mut Dump);
}

pub fn render_text_to(body: &[u8], output: &mut impl Output) {
    let mut text = Text {
        line: Buffer::default(),
        space: false,
        output,
    };
    for line in body.split(|&byte| byte == b'\n') {
        text.bytes(line);
        text.newline();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Lines {
        rows: [Buffer<76>; 8],
        count: usize,
    }

    impl Output for Lines {
        fn line(&mut self, line: &str) {
            self.rows[self.count].write_str(line).unwrap();
            self.count += 1;
        }
    }

    #[test]
    fn plain_text_does_not_interpret_tags_entities_or_controls() {
        let mut output = Lines {
            rows: core::array::from_fn(|_| Buffer::default()),
            count: 0,
        };
        render_text_to(
            b"<script>literal</script> &amp;\nnext \x1b\xff",
            &mut output,
        );
        assert_eq!(output.count, 2);
        assert_eq!(output.rows[0].text(), "<script>literal</script> &amp;");
        assert_eq!(output.rows[1].text(), "next \\x1b\\xff");
    }

    #[test]
    fn plain_text_wraps_at_the_shared_render_width() {
        let mut output = Lines {
            rows: core::array::from_fn(|_| Buffer::default()),
            count: 0,
        };
        render_text_to(&[b'x'; 155], &mut output);
        assert_eq!(output.count, 3);
        assert_eq!(output.rows[0].bytes().len(), 76);
        assert_eq!(output.rows[1].bytes().len(), 76);
        assert_eq!(output.rows[2].bytes(), b"xxx");
    }
}

pub fn render_to(body: &[u8], base: &Url, output: &mut impl Output) {
    let mut text = Text {
        line: Buffer::default(),
        space: false,
        output,
    };
    let mut hidden: Option<&[u8]> = None;
    let mut link: Option<&[u8]> = None;
    let mut i = 0;
    while i < body.len() {
        if body[i..].starts_with(b"<!--") {
            i = body[i + 4..]
                .windows(3)
                .position(|w| w == b"-->")
                .map_or(body.len(), |end| i + 4 + end + 3);
            continue;
        }
        if body[i] == b'<' {
            if let Some(end) = end_tag(&body[i + 1..]) {
                let tag = body[i + 1..i + 1 + end].trim_ascii();
                let closing = tag.starts_with(b"/");
                let tag = if closing { &tag[1..] } else { tag };
                let name_len = tag
                    .iter()
                    .position(|b| !b.is_ascii_alphanumeric())
                    .unwrap_or(tag.len());
                let name = &tag[..name_len];
                if name.is_empty() && !tag.starts_with(b"!") {
                    if hidden.is_none() {
                        text.bytes(b"<");
                    }
                    i += 1;
                    continue;
                }
                if let Some(skip) = hidden {
                    if closing && name.eq_ignore_ascii_case(skip) {
                        hidden = None;
                    }
                } else if [b"script".as_slice(), b"style", b"head"]
                    .iter()
                    .any(|skip| name.eq_ignore_ascii_case(skip))
                    && !closing
                {
                    hidden = Some(name);
                } else {
                    if [
                        b"p".as_slice(),
                        b"div",
                        b"br",
                        b"hr",
                        b"li",
                        b"ul",
                        b"ol",
                        b"h1",
                        b"h2",
                        b"h3",
                        b"h4",
                        b"h5",
                        b"h6",
                        b"tr",
                        b"pre",
                        b"section",
                    ]
                    .iter()
                    .any(|block| name.eq_ignore_ascii_case(block))
                    {
                        text.newline();
                    }
                    if name.eq_ignore_ascii_case(b"a") {
                        if closing {
                            if let Some(target) = link.take() {
                                if text.output.interactive() {
                                    text.newline();
                                }
                                text.bytes(b" [");
                                if target.len() > 1100 {
                                    text.bytes(b"link exceeds 1100-byte limit");
                                } else {
                                    // Decode common URL entities before resolving relative targets.
                                    let mut decoded_url = Buffer::<1100>::default();
                                    let mut cursor = 0;
                                    while cursor < target.len() {
                                        if target[cursor] == b'&' {
                                            if let Some(end) = target[cursor..]
                                                .iter()
                                                .take(16)
                                                .position(|b| *b == b';')
                                            {
                                                if let Some(byte) =
                                                    entity(&target[cursor + 1..cursor + end])
                                                {
                                                    decoded_url
                                                        .write_char(char::from(byte))
                                                        .expect("bounded link");
                                                    cursor += end + 1;
                                                    continue;
                                                }
                                            }
                                        }
                                        let byte = target[cursor];
                                        if !byte.is_ascii() {
                                            break;
                                        }
                                        decoded_url
                                            .write_char(char::from(byte))
                                            .expect("bounded link");
                                        cursor += 1;
                                    }
                                    if cursor == target.len() {
                                        match base.resolve(decoded_url.text()) {
                                            Ok(url) => {
                                                let mut absolute = Buffer::<1100>::default();
                                                write!(absolute, "{}", url).expect("bounded URL");
                                                if let Some(number) =
                                                    text.output.link(absolute.text())
                                                {
                                                    let mut marker = Buffer::<32>::default();
                                                    write!(marker, "{}: ", number)
                                                        .expect("bounded marker");
                                                    text.bytes(marker.bytes());
                                                }
                                                text.bytes(absolute.bytes());
                                            }
                                            Err(error) => {
                                                let mut reason = Buffer::<256>::default();
                                                write!(reason, "unresolved: {}: ", error)
                                                    .expect("bounded URL error");
                                                text.bytes(reason.bytes());
                                                text.bytes(target);
                                            }
                                        }
                                    } else {
                                        text.bytes(target);
                                    }
                                }
                                text.bytes(b"]");
                                if text.output.interactive() {
                                    text.newline();
                                }
                            }
                        } else {
                            link = attribute(&tag[name_len..], b"href");
                        }
                    }
                }
                i += end + 2;
                continue;
            }
        }
        let end = match body[i..].iter().position(|b| *b == b'<') {
            Some(0) => i + 1,
            Some(end) => i + end,
            None => body.len(),
        };
        if hidden.is_none() {
            decoded(&mut text, &body[i..end]);
        }
        i = end;
    }
    text.newline();
}
