use super::*;

fn unicode_reference(name: &[u8]) -> Option<char> {
    Some(match name {
        b"copy" => '\u{a9}',
        b"deg" => '\u{b0}',
        b"middot" => '\u{b7}',
        b"iexcl" => '\u{a1}',
        b"iquest" => '\u{bf}',
        b"ndash" => '\u{2013}',
        b"mdash" => '\u{2014}',
        b"lsquo" => '\u{2018}',
        b"rsquo" => '\u{2019}',
        b"ldquo" => '\u{201c}',
        b"rdquo" => '\u{201d}',
        b"hellip" => '\u{2026}',
        b"Aacute" => '\u{c1}',
        b"Eacute" => '\u{c9}',
        b"Iacute" => '\u{cd}',
        b"Ntilde" => '\u{d1}',
        b"Oacute" => '\u{d3}',
        b"Uacute" => '\u{da}',
        b"Uuml" => '\u{dc}',
        b"aacute" => '\u{e1}',
        b"eacute" => '\u{e9}',
        b"iacute" => '\u{ed}',
        b"ntilde" => '\u{f1}',
        b"oacute" => '\u{f3}',
        b"uacute" => '\u{fa}',
        b"uuml" => '\u{fc}',
        _ => {
            let number = core::str::from_utf8(name.strip_prefix(b"#")?).ok()?;
            let (digits, radix) = if let Some(hex) = number.strip_prefix(['x', 'X']) {
                (hex, 16)
            } else {
                (number, 10)
            };
            if digits.is_empty()
                || !digits
                    .bytes()
                    .all(|b| b.is_ascii_digit() || radix == 16 && b.is_ascii_hexdigit())
            {
                return None;
            }
            return char::from_u32(u32::from_str_radix(digits, radix).ok()?);
        }
    })
}

fn tag_end(bytes: &[u8]) -> Option<usize> {
    let mut quote = 0;
    for (i, &b) in bytes.iter().enumerate() {
        if quote != 0 {
            if b == quote {
                quote = 0;
            }
        } else if b == b'\'' || b == b'"' {
            quote = b;
        } else if b == b'>' {
            return Some(i);
        }
    }
    None
}

pub fn attributes<'a>(
    mut bytes: &'a [u8],
    mut f: impl FnMut(&'a [u8], &'a [u8]) -> Result<(), Error>,
) -> Result<(), Error> {
    while !bytes.is_empty() {
        bytes = bytes.trim_ascii_start();
        if bytes.is_empty() || bytes == b"/" {
            break;
        }
        let end = bytes
            .iter()
            .position(|b| b.is_ascii_whitespace() || *b == b'=' || *b == b'/')
            .unwrap_or(bytes.len());
        if end == 0 {
            return Err(Error::Html);
        }
        let name = &bytes[..end];
        bytes = bytes[end..].trim_ascii_start();
        if bytes.first() != Some(&b'=') {
            f(name, b"")?;
            continue;
        }
        bytes = bytes[1..].trim_ascii_start();
        let value;
        if let Some(&q @ (b'\'' | b'"')) = bytes.first() {
            let end = bytes[1..].iter().position(|&b| b == q).ok_or(Error::Html)? + 1;
            value = &bytes[1..end];
            bytes = &bytes[end + 1..];
        } else {
            let end = bytes
                .iter()
                .position(u8::is_ascii_whitespace)
                .unwrap_or(bytes.len());
            value = &bytes[..end];
            bytes = &bytes[end..];
        }
        f(name, value)?;
    }
    Ok(())
}

impl Engine<'_> {
    pub fn set_scripting(&mut self, enabled: bool) {
        self.scripting = enabled;
    }
    pub fn parse(
        &mut self,
        bytes: &[u8],
        plain: bool,
        entity: fn(&[u8]) -> Option<u8>,
    ) -> Result<(), Error> {
        self.parse_inner(bytes, plain, entity, true)
    }
    /// Hosts compile styles separately so CSS failures cannot truncate HTML parsing.
    pub fn parse_markup(
        &mut self,
        bytes: &[u8],
        plain: bool,
        entity: fn(&[u8]) -> Option<u8>,
    ) -> Result<(), Error> {
        self.parse_inner(bytes, plain, entity, false)
    }
    fn parse_inner(
        &mut self,
        bytes: &[u8],
        plain: bool,
        entity: fn(&[u8]) -> Option<u8>,
        register_styles: bool,
    ) -> Result<(), Error> {
        self.count = 0;
        self.attribute_count = 0;
        self.used = 0;
        self.rule_count = 0;
        self.font_face_count = 0;
        self.font_face_error = None;
        self.paint_count = 0;
        self.content_width = 0;
        self.scroll_x = 0;
        self.css_ignored = 0;
        self.external_omitted = 0;
        self.script_error = None;
        let root = self.store(b"body")?;
        self.element(root)?;
        core::str::from_utf8(bytes).map_err(|_| Error::Encoding)?;
        if plain {
            let tag = self.store(b"pre")?;
            let node = self.element(tag)?;
            self.append(0, node)?;
            let text = self.store(bytes)?;
            self.set_text(node, text)?;
            return Ok(());
        }
        let mut stack = [0u16; 32];
        let mut depth = 1;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i..].starts_with(b"<!--") {
                let end = bytes[i + 4..]
                    .windows(3)
                    .position(|s| s == b"-->")
                    .ok_or(Error::Html)?;
                i += end + 7;
                continue;
            }
            if bytes[i] != b'<' {
                let end = bytes[i..]
                    .iter()
                    .position(|&b| b == b'<')
                    .unwrap_or(bytes.len() - i)
                    + i;
                let text = self.decode(&bytes[i..end], entity)?;
                let node = self.element(Span::default())?;
                self.nodes[node as usize].text = text;
                self.append(stack[depth - 1], node)?;
                i = end;
                continue;
            }
            let tag_start = i;
            let end = tag_end(&bytes[i + 1..]).ok_or(Error::Html)? + i + 1;
            let raw = bytes[i + 1..end].trim_ascii();
            i = end + 1;
            if raw.starts_with(b"!") || raw.starts_with(b"?") {
                continue;
            }
            let close = raw.starts_with(b"/");
            let raw = if close { &raw[1..] } else { raw };
            let name_end = raw
                .iter()
                .position(|b| b.is_ascii_whitespace() || *b == b'/')
                .unwrap_or(raw.len());
            let name = &raw[..name_end];
            if name.is_empty() {
                return Err(Error::Html);
            }
            if close {
                for d in (1..depth).rev() {
                    if self
                        .text(self.nodes[stack[d] as usize].tag)
                        .as_bytes()
                        .eq_ignore_ascii_case(name)
                    {
                        depth = d;
                        break;
                    }
                }
                continue;
            }
            // The bounded parser implements common implicit p/li closes, not HTML5 tree reconstruction.
            if depth > 1
                && (name.eq_ignore_ascii_case(b"p") || name.eq_ignore_ascii_case(b"li"))
                && self
                    .text(self.nodes[stack[depth - 1] as usize].tag)
                    .as_bytes()
                    .eq_ignore_ascii_case(name)
            {
                depth -= 1;
            }
            let new_cell = name.eq_ignore_ascii_case(b"td") || name.eq_ignore_ascii_case(b"th");
            if new_cell || name.eq_ignore_ascii_case(b"tr") {
                for d in (1..depth).rev() {
                    let ancestor = self.text(self.nodes[stack[d] as usize].tag);
                    if ancestor == "table" || new_cell && ancestor == "tr" {
                        break;
                    }
                    if new_cell && matches!(ancestor, "td" | "th") || !new_cell && ancestor == "tr"
                    {
                        depth = d;
                        break;
                    }
                }
            }
            let tag = self.store(name)?;
            self.strings[tag.start as usize..(tag.start + tag.len) as usize].make_ascii_lowercase();
            let id = self.element(tag)?;
            self.append(stack[depth - 1], id)?;
            self.retain_attributes(id, &raw[name_end..], entity)?;
            let mut stylesheet_rel = false;
            let mut stylesheet_allowed = true;
            let is_script = name.eq_ignore_ascii_case(b"script");
            let mut script_type = None;
            let mut script_language = None;
            let mut script_src = false;
            let mut attribute_index = 0;
            attributes(&raw[name_end..], |key, value| {
                let saved = self
                    .attribute_records(id)
                    .nth(attribute_index)
                    .map(|a| a.value);
                attribute_index += 1;
                if is_script {
                    if key.eq_ignore_ascii_case(b"type") {
                        if script_type.is_none() {
                            let decoded = self.decode(value, entity)?;
                            script_type =
                                Some(js::ScriptKind::from_type(self.text(decoded).as_bytes()));
                        }
                        return Ok(());
                    }
                    if key.eq_ignore_ascii_case(b"language") {
                        if script_language.is_none() {
                            let decoded = self.decode(value, entity)?;
                            script_language =
                                Some(js::ScriptKind::from_language(self.text(decoded).as_bytes()));
                        }
                        return Ok(());
                    }
                    if key.eq_ignore_ascii_case(b"async") {
                        self.nodes[id as usize].script.asynchronous = true;
                        return Ok(());
                    }
                    if key.eq_ignore_ascii_case(b"defer") {
                        self.nodes[id as usize].script.deferred = true;
                        return Ok(());
                    }
                    if key.eq_ignore_ascii_case(b"nomodule") {
                        self.nodes[id as usize].script.nomodule = true;
                        return Ok(());
                    }
                    if key.eq_ignore_ascii_case(b"href") {
                        return Ok(());
                    }
                    if key.eq_ignore_ascii_case(b"src") {
                        if !script_src {
                            self.nodes[id as usize].href = self.decode(value, entity)?;
                            self.nodes[id as usize].script.external = true;
                            script_src = true;
                        }
                        return Ok(());
                    }
                }
                if key.eq_ignore_ascii_case(b"rel") {
                    stylesheet_rel = value
                        .split(u8::is_ascii_whitespace)
                        .any(|word| word.eq_ignore_ascii_case(b"stylesheet"))
                        && !value
                            .split(u8::is_ascii_whitespace)
                            .any(|word| word.eq_ignore_ascii_case(b"alternate"));
                    return Ok(());
                }
                if key.eq_ignore_ascii_case(b"disabled") {
                    stylesheet_allowed = false;
                    return Ok(());
                }
                if key.eq_ignore_ascii_case(b"media") {
                    if name.eq_ignore_ascii_case(b"source")
                        || name.eq_ignore_ascii_case(b"link")
                        || name.eq_ignore_ascii_case(b"style")
                    {
                        self.nodes[id as usize].image.media = self.decode(value, entity)?;
                    }
                    let media = value.trim_ascii();
                    stylesheet_allowed &= !matches!(
                        media,
                        b"print" | b"braille" | b"embossed" | b"speech" | b"tty"
                    );
                    return Ok(());
                }
                if ![
                    b"id".as_slice(),
                    b"class",
                    b"style",
                    b"href",
                    b"onclick",
                    b"src",
                    b"controls",
                    b"muted",
                    b"width",
                    b"height",
                    b"srcset",
                    b"sizes",
                    b"type",
                ]
                .iter()
                .any(|name| key.eq_ignore_ascii_case(name))
                {
                    return Ok(());
                }
                let s = if let Some(saved) = saved {
                    saved
                } else {
                    self.decode(value, entity)?
                };
                let n = &mut self.nodes[id as usize];
                if key.eq_ignore_ascii_case(b"id") {
                    n.id = s;
                } else if key.eq_ignore_ascii_case(b"class") {
                    n.class = s;
                } else if key.eq_ignore_ascii_case(b"style") {
                    n.inline = s;
                } else if key.eq_ignore_ascii_case(b"href") {
                    n.href = s;
                } else if key.eq_ignore_ascii_case(b"onclick") {
                    n.handler = s;
                } else if key.eq_ignore_ascii_case(b"src") {
                    n.href = s;
                } else if key.eq_ignore_ascii_case(b"srcset") {
                    n.image.srcset = s;
                } else if key.eq_ignore_ascii_case(b"sizes") {
                    n.image.sizes = s;
                } else if key.eq_ignore_ascii_case(b"type") {
                    n.image.mime = s;
                } else if key.eq_ignore_ascii_case(b"controls") {
                    n.controls = true;
                } else if key.eq_ignore_ascii_case(b"muted") {
                    n.muted = true;
                } else if key.eq_ignore_ascii_case(b"width") || key.eq_ignore_ascii_case(b"height")
                {
                    if name.eq_ignore_ascii_case(b"img") && key.eq_ignore_ascii_case(b"width") {
                        if let Ok(value) = core::str::from_utf8(value) {
                            if value.strip_suffix('%').is_some_and(|v| {
                                v.parse::<u16>().is_ok_and(|n| (1..=100).contains(&n))
                            }) {
                                self.set_style(id, "width", value)?;
                                return Ok(());
                            }
                        }
                    }
                    if let Ok(size) = core::str::from_utf8(value).unwrap_or("").parse::<i32>() {
                        if (1..=16384).contains(&size) {
                            self.nodes[id as usize].image.natural
                                [usize::from(key.eq_ignore_ascii_case(b"height"))] = size as u32;
                            if name.eq_ignore_ascii_case(b"img")
                                || name.eq_ignore_ascii_case(b"svg")
                            {
                                self.nodes[id as usize].image.hints
                                    [usize::from(key.eq_ignore_ascii_case(b"height"))] =
                                    size as u16;
                                return Ok(());
                            }
                            let key = if key.eq_ignore_ascii_case(b"width") {
                                "width"
                            } else {
                                "height"
                            };
                            self.set_style(
                                id,
                                key,
                                core::str::from_utf8(value).map_err(|_| Error::Html)?,
                            )?;
                        }
                    }
                }
                Ok(())
            })?;
            self.nodes[id as usize].script.kind = script_type
                .or(script_language)
                .unwrap_or(js::ScriptKind::Classic);
            if name.eq_ignore_ascii_case(b"svg") {
                let end = bytes[i..]
                    .windows(6)
                    .position(|s| s.eq_ignore_ascii_case(b"</svg>"))
                    .ok_or(Error::Html)?
                    + i
                    + 6;
                self.nodes[id as usize].image.vector = self.store(&bytes[tag_start..end])?;
            }
            self.nodes[id as usize].stylesheet =
                (stylesheet_rel || name.eq_ignore_ascii_case(b"style")) && stylesheet_allowed;
            if name.eq_ignore_ascii_case(b"link")
                || (is_script
                    && self.nodes[id as usize].script.external
                    && self.nodes[id as usize].script.kind != js::ScriptKind::Data)
            {
                self.external_omitted += 1;
            }
            if is_script
                || name.eq_ignore_ascii_case(b"style")
                || self.scripting && name.eq_ignore_ascii_case(b"noscript")
            {
                let rest = &bytes[i..];
                let end = rest
                    .windows(name.len() + 2)
                    .position(|s| s.starts_with(b"</") && s[2..].eq_ignore_ascii_case(name))
                    .ok_or(Error::Html)?;
                let source = if is_script {
                    self.store_script(&rest[..end])?
                } else {
                    self.store(&rest[..end])?
                };
                self.nodes[id as usize].text = source;
                if name.eq_ignore_ascii_case(b"style") && register_styles && stylesheet_allowed {
                    self.stylesheet(source)?;
                }
                i += end;
                continue;
            }
            if [
                b"br".as_slice(),
                b"hr",
                b"img",
                b"input",
                b"meta",
                b"link",
                b"base",
                b"source",
            ]
            .iter()
            .any(|n| name.eq_ignore_ascii_case(n))
                || raw.ends_with(b"/")
            {
                continue;
            }
            if depth == stack.len() {
                return Err(Error::Depth);
            }
            stack[depth] = id;
            depth += 1;
        }
        Ok(())
    }
    fn retain_attributes(
        &mut self,
        node: u16,
        bytes: &[u8],
        entity: fn(&[u8]) -> Option<u8>,
    ) -> Result<(), Error> {
        if self.attributes.is_empty() {
            return Ok(());
        }
        let mut count = 0;
        attributes(bytes, |_, _| {
            count += 1;
            Ok(())
        })?;
        if count > self.attributes.len() - self.attribute_count {
            // Overflow stays readable in the existing string pool, not a larger eager arena.
            self.nodes[node as usize].attributes.start = self.used as u32 | PACKED_ATTRIBUTES;
        }
        attributes(bytes, |name, value| {
            self.record_attribute(node, name, value, entity)
        })
    }
    fn record_attribute(
        &mut self,
        node: u16,
        name: &[u8],
        value: &[u8],
        entity: fn(&[u8]) -> Option<u8>,
    ) -> Result<(), Error> {
        let packed = self.nodes[node as usize].attributes.start & PACKED_ATTRIBUTES != 0;
        let header = self.used;
        if packed {
            if self.strings.len() - self.used < 8 {
                return Err(Error::Strings);
            }
            self.used += 8;
        }
        let name = self.store(name)?;
        self.strings[name.start as usize..(name.start + name.len) as usize].make_ascii_lowercase();
        let value = self.decode(value, entity)?;
        if packed {
            self.strings[header..header + 4].copy_from_slice(&name.len.to_le_bytes());
            self.strings[header + 4..header + 8].copy_from_slice(&value.len.to_le_bytes());
            let span = &mut self.nodes[node as usize].attributes;
            span.len = self.used as u32 - (span.start & !PACKED_ATTRIBUTES);
            return Ok(());
        }
        let n = &mut self.nodes[node as usize];
        if n.attributes.len == 0 {
            n.attributes.start = self.attribute_count as u32;
        }
        n.attributes.len += 1;
        self.attributes[self.attribute_count] = Attribute { node, name, value };
        self.attribute_count += 1;
        Ok(())
    }
    fn decode(&mut self, bytes: &[u8], entity: fn(&[u8]) -> Option<u8>) -> Result<Span, Error> {
        let start = self.used;
        let mut i = 0;
        while i < bytes.len() {
            if bytes[i] == b'&' {
                if let Some(end) = bytes[i..].iter().take(16).position(|&b| b == b';') {
                    let name = &bytes[i + 1..i + end];
                    if let Some(character) = entity(name)
                        .map(char::from)
                        .or_else(|| unicode_reference(name))
                    {
                        let mut encoded = [0; 4];
                        self.store(character.encode_utf8(&mut encoded).as_bytes())?;
                        i += end + 1;
                        continue;
                    }
                }
            }
            let end = bytes[i + 1..]
                .iter()
                .position(|&b| b == b'&')
                .map(|n| i + 1 + n)
                .unwrap_or(bytes.len());
            self.store(&bytes[i..end])?;
            i = end;
        }
        Ok(Span {
            start: start as u32,
            len: (self.used - start) as u32,
        })
    }
}
