use super::*;

pub(super) struct UrlText {
    bytes: [u8; 1100],
    pub(super) len: usize,
}
impl UrlText {
    pub(super) fn new() -> Self {
        Self {
            bytes: [0; 1100],
            len: 0,
        }
    }
    pub(super) fn text(&self) -> &str {
        core::str::from_utf8(self.bytes()).expect("validated ASCII URL")
    }
    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes[..self.len]
    }
    pub(super) fn push(&mut self, value: &str) -> Result<(), Error> {
        if self.len + value.len() > self.bytes.len() {
            return Err(Error::Url);
        }
        self.bytes[self.len..self.len + value.len()].copy_from_slice(value.as_bytes());
        self.len += value.len();
        Ok(())
    }
}
fn scheme(url: &str) -> Option<usize> {
    if url
        .get(..8)
        .is_some_and(|s| s.eq_ignore_ascii_case("https://"))
    {
        Some(8)
    } else if url
        .get(..7)
        .is_some_and(|s| s.eq_ignore_ascii_case("http://"))
    {
        Some(7)
    } else {
        None
    }
}
#[inline(never)]
fn canonical_browser(base: Option<&str>, specifier: &str) -> Result<UrlText, Error> {
    if specifier.is_empty()
        || !specifier.bytes().all(|b| (0x21..=0x7e).contains(&b))
        || specifier.contains(['#', '\\'])
    {
        return Err(Error::Url);
    }
    let mut raw = UrlText::new();
    if scheme(specifier).is_some() {
        raw.push(specifier)?;
    } else if let Some(base) = base {
        let prefix = scheme(base).ok_or(Error::Url)?;
        let origin = base[prefix..].find('/').ok_or(Error::Url)? + prefix;
        if specifier.starts_with("//") {
            raw.push(&base[..prefix - 2])?;
        } else {
            raw.push(&base[..origin])?;
            if specifier.starts_with("./") || specifier.starts_with("../") {
                let path = base[origin..].split('?').next().ok_or(Error::Url)?;
                let end = path.rfind('/').ok_or(Error::Url)? + 1;
                raw.push(&path[..end])?;
            } else if !specifier.starts_with('/') {
                return Err(Error::Url);
            }
        }
        raw.push(specifier)?;
    } else {
        return Err(Error::Url);
    }
    let input = raw.text();
    let prefix = scheme(input).ok_or(Error::Url)?;
    let end = input[prefix..]
        .find(['/', '?'])
        .map_or(input.len(), |i| prefix + i);
    let authority = &input[prefix..end];
    let (host, port) = match authority.split_once(':') {
        Some((host, "")) => (host, None),
        Some((host, port)) => {
            if !port.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Error::Url);
            }
            (host, Some(port.parse::<u16>().map_err(|_| Error::Url)?))
        }
        None => (authority, None),
    };
    if host.is_empty()
        || host.len() > 253
        || !host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
    {
        return Err(Error::Url);
    }
    let mut result = UrlText::new();
    result.push(if prefix == 8 { "https://" } else { "http://" })?;
    result.push(host)?;
    result.bytes[prefix..result.len].make_ascii_lowercase();
    if let Some(port) = port.filter(|&p| p != if prefix == 8 { 443 } else { 80 }) {
        result.push(":")?;
        let mut digits = [0u8; 5];
        let mut value = port;
        let mut begin = digits.len();
        if value == 0 {
            begin -= 1;
            digits[begin] = b'0';
        }
        while value != 0 {
            begin -= 1;
            digits[begin] = b'0' + (value % 10) as u8;
            value /= 10;
        }
        result.push(core::str::from_utf8(&digits[begin..]).map_err(|_| Error::Url)?)?;
    }
    let path_start = result.len;
    let target = &input[end..];
    if target.len() > 768 {
        return Err(Error::Url);
    }
    let (path, query) = target
        .split_once('?')
        .map_or((target, None), |(p, q)| (p, Some(q)));
    let mut ends = [0u16; 384];
    let mut depth = 0;
    for part in path.strip_prefix('/').unwrap_or(path).split('/') {
        if part
            .as_bytes()
            .windows(3)
            .any(|p| p.eq_ignore_ascii_case(b"%2e"))
        {
            return Err(Error::Url);
        }
        match part {
            "." => {}
            ".." => {
                if depth != 0 {
                    depth -= 1;
                    result.len = ends[depth] as usize;
                }
            }
            _ => {
                if depth == ends.len() {
                    return Err(Error::Url);
                }
                ends[depth] = result.len as u16;
                depth += 1;
                result.push("/")?;
                result.push(part)?;
            }
        }
    }
    if result.len == path_start
        || ((path.ends_with("/.") || path.ends_with("/..")) && !result.text().ends_with('/'))
    {
        result.push("/")?;
    }
    if let Some(query) = query {
        result.push("?")?;
        result.push(query)?;
    }
    Ok(result)
}

fn validate(input: &str) -> Result<(), Error> {
    if !input.bytes().all(|b| (0x21..=0x7e).contains(&b))
        || input.contains(['\\', '"', '\'', '<', '>', '`', '{', '}', '^'])
    {
        return Err(Error::Unsupported);
    }
    let path = input.split(['?', '#']).next().ok_or(Error::Url)?;
    if path
        .as_bytes()
        .windows(3)
        .any(|p| p.eq_ignore_ascii_case(b"%2e"))
    {
        return Err(Error::Unsupported);
    }
    let authority = if let Some(prefix) = scheme(input) {
        &input[prefix..]
    } else if let Some(rest) = input.strip_prefix("//") {
        rest
    } else {
        if path.split('/').next().is_some_and(|s| s.contains(':')) {
            return Err(Error::Unsupported);
        }
        return Ok(());
    };
    let authority = authority.split(['/', '?', '#']).next().ok_or(Error::Url)?;
    if authority.is_empty() {
        return Err(if input.contains("///") {
            Error::Unsupported
        } else {
            Error::Url
        });
    }
    if authority.contains(['@', '[', ']', '%']) {
        return Err(Error::Unsupported);
    }
    let host = authority.split(':').next().ok_or(Error::Url)?;
    if !host
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
        || host
            .split('.')
            .any(|p| p.get(..4).is_some_and(|s| s.eq_ignore_ascii_case("xn--")))
    {
        return Err(Error::Unsupported);
    }
    let last = host
        .trim_end_matches('.')
        .rsplit('.')
        .next()
        .ok_or(Error::Url)?;
    if last.starts_with("0x") || last.starts_with("0X") {
        return Err(Error::Unsupported);
    }
    if last.bytes().all(|b| b.is_ascii_digit()) {
        let mut count = 0;
        for part in host.split('.') {
            if part.len() > 1 && part.starts_with('0') {
                return Err(Error::Unsupported);
            }
            if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
                return Err(Error::Unsupported);
            }
            part.parse::<u8>().map_err(|_| Error::Url)?;
            count += 1;
        }
        if count != 4 {
            return Err(Error::Unsupported);
        }
    }
    Ok(())
}

#[inline(never)]
pub(super) fn resolve(input: &str, base: Option<&str>) -> Result<UrlText, Error> {
    validate(input)?;
    let base = if let Some(base) = base {
        validate(base)?;
        Some(
            canonical_browser(None, base.split('#').next().ok_or(Error::Url)?)
                .map_err(|_| Error::Url)?,
        )
    } else {
        None
    };
    let (input, fragment) = input
        .split_once('#')
        .map_or((input, None), |(p, f)| (p, Some(f)));
    let mut spec = UrlText::new();
    if input.is_empty() || input.starts_with('?') {
        let base = base.as_ref().ok_or(Error::Url)?;
        spec.push(base.text()).map_err(|_| Error::String)?;
        if input.starts_with('?') {
            spec.len = spec.text().find('?').unwrap_or(spec.len);
            spec.push(input).map_err(|_| Error::String)?;
        }
    } else {
        if scheme(input).is_none() && !input.starts_with('/') {
            spec.push("./").map_err(|_| Error::String)?;
        }
        spec.push(input).map_err(|_| Error::String)?;
    }
    let mut result =
        canonical_browser(base.as_ref().map(UrlText::text), spec.text()).map_err(|_| Error::Url)?;
    if let Some(fragment) = fragment {
        result.push("#").map_err(|_| Error::String)?;
        result.push(fragment).map_err(|_| Error::String)?;
    }
    if result.bytes().len() > 1024 {
        return Err(Error::String);
    }
    Ok(result)
}

impl Parser<'_> {
    pub(super) fn url_constructor(&mut self) -> Result<u16, Error> {
        self.expect("new")?;
        if self.token.kind != 1 || !matches!(self.value(), "URL" | "Set" | "Promise") {
            return Err(Error::Unsupported);
        }
        let name = self.token.text;
        self.advance()?;
        if self.value() == "?." {
            return Err(Error::Syntax);
        }
        let target = self.add(Ast {
            kind: ID,
            text: name,
            ..Ast::EMPTY
        })?;
        let mut first = NONE;
        let mut last = NONE;
        let mut count = 0;
        if self.eat("(")? {
            if self.value() != ")" {
                loop {
                    let argument = self.expression(1)?;
                    if first == NONE {
                        first = argument;
                    } else {
                        self.ast[last as usize].next = argument;
                    }
                    last = argument;
                    count += 1;
                    if count > 8 {
                        return Err(Error::Unsupported);
                    }
                    if !self.eat(",")? || self.value() == ")" {
                        break;
                    }
                }
            }
            self.expect(")")?;
        }
        self.add(Ast {
            kind: CONSTRUCT,
            a: target,
            b: first,
            ..Ast::EMPTY
        })
    }
}

impl Vm<'_> {
    fn url_string(&self, e: &mut Engine<'_>, value: Value) -> Result<Span, Error> {
        match value {
            Value::Decimal(n) if n == 0.0 => self.string(e, Value::Number(0)),
            Value::Decimal(n) if n.abs() < 0.000001 => Err(Error::Unsupported),
            Value::Object(id) if self.objects[id as usize].url.len != 0 => {
                if self.properties.iter().any(|p|p.owner==id && matches!(p.key,Value::String(s) if matches!(e.text(s),"toString"|"valueOf"))) {
                    return Err(Error::Unsupported);
                }
                Ok(self.objects[id as usize].url)
            }
            Value::Builtin(81, _) if self.location.len != 0 => Ok(self.location),
            Value::Number(_)
            | Value::Decimal(_)
            | Value::Bool(_)
            | Value::String(_)
            | Value::Null
            | Value::Undefined => self.string(e, value),
            _ => Err(Error::Unsupported),
        }
    }
    #[inline(never)]
    pub(super) fn construct_url(&mut self, e: &mut Engine<'_>, node: Ast) -> Result<Value, Error> {
        let constructor = self.eval(e, node.a)?;
        let mut args = [Value::Undefined; 8];
        let mut count = 0;
        let mut argument = node.b;
        while argument != NONE {
            if count == args.len() {
                return Err(Error::Unsupported);
            }
            args[count] = self.eval(e, argument)?;
            count += 1;
            argument = self.ast[argument as usize].next;
        }
        match constructor {
            Value::Builtin(84, 0) => return self.construct_promise(e, args[0]),
            Value::Builtin(83, 0) => return self.construct_set(e, args[0]),
            Value::Builtin(82, 0) => {}
            _ => return Err(Error::Unsupported),
        }
        if count == 0 {
            return Err(Error::Url);
        }
        let input = self.url_string(e, args[0])?;
        let base = if count > 1 && args[1] != Value::Undefined {
            Some(self.url_string(e, args[1])?)
        } else {
            None
        };
        self.finish_url(e, input, base)
    }
    #[inline(never)]
    fn finish_url(
        &mut self,
        e: &mut Engine<'_>,
        input: Span,
        base: Option<Span>,
    ) -> Result<Value, Error> {
        let result = resolve(e.text(input), base.map(|b| e.text(b)))?;
        if self.object_count == OBJECTS {
            return Err(Error::Objects);
        }
        let href = e.store_script(result.bytes()).map_err(|_| Error::String)?;
        let id = self.object_count as u16;
        self.objects[self.object_count] = Object {
            url: href,
            ..Object::EMPTY
        };
        self.object_count += 1;
        Ok(Value::Object(id))
    }
}
