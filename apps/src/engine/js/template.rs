use super::*;

fn hex(source: &[u8], at: &mut usize, count: usize) -> Result<u32, Error> {
    let mut value = 0;
    for _ in 0..count {
        let digit = source.get(*at).copied().ok_or(Error::Syntax)?;
        *at += 1;
        value = value * 16
            + match digit {
                b'0'..=b'9' => u32::from(digit - b'0'),
                b'a'..=b'f' => u32::from(digit - b'a' + 10),
                b'A'..=b'F' => u32::from(digit - b'A' + 10),
                _ => return Err(Error::Syntax),
            };
    }
    Ok(value)
}

fn cooked(source: &[u8], at: &mut usize) -> Result<Option<u8>, Error> {
    let byte = source.get(*at).copied().ok_or(Error::Syntax)?;
    *at += 1;
    if !byte.is_ascii() {
        return Err(Error::Unsupported);
    }
    if byte == b'\r' {
        if source.get(*at) == Some(&b'\n') {
            *at += 1;
        }
        return Ok(Some(b'\n'));
    }
    if byte != b'\\' {
        return Ok(Some(byte));
    }
    let escape = source.get(*at).copied().ok_or(Error::Syntax)?;
    *at += 1;
    let value = match escape {
        b'\n' => return Ok(None),
        b'\r' => {
            if source.get(*at) == Some(&b'\n') {
                *at += 1;
            }
            return Ok(None);
        }
        b'n' => b'\n',
        b'r' => b'\r',
        b't' => b'\t',
        b'b' => 8,
        b'f' => 12,
        b'v' => 11,
        b'0' if !source.get(*at).is_some_and(u8::is_ascii_digit) => 0,
        b'0'..=b'9' => return Err(Error::Syntax),
        b'x' | b'u' => {
            let value = if escape == b'x' {
                hex(source, at, 2)?
            } else if source.get(*at) == Some(&b'{') {
                *at += 1;
                let mut count = 0;
                let mut value = 0u32;
                while source.get(*at) != Some(&b'}') {
                    value = value.checked_mul(16).ok_or(Error::Syntax)? + hex(source, at, 1)?;
                    if value > 0x10ffff {
                        return Err(Error::Syntax);
                    }
                    count += 1;
                }
                *at += 1;
                if count == 0 || value > 0x10ffff {
                    return Err(Error::Syntax);
                }
                value
            } else {
                hex(source, at, 4)?
            };
            if value > 127 {
                return Err(Error::Unsupported);
            }
            value as u8
        }
        c if c.is_ascii() => c,
        _ => return Err(Error::Unsupported),
    };
    Ok(Some(value))
}

pub(super) fn operand_after(value: &str) -> bool {
    matches!(
        value,
        "(" | "["
            | "{"
            | "="
            | ","
            | ":"
            | ";"
            | "=>"
            | "return"
            | "+"
            | "-"
            | "*"
            | "/"
            | "/="
            | "!"
            | "&&"
            | "||"
            | "??"
            | "??="
            | "&&="
            | "||="
            | "?"
            | "=="
            | "==="
            | "!="
            | "!=="
            | "<"
            | ">"
            | "<="
            | ">="
            | "%"
            | "+="
            | "-="
    )
}

impl Parser<'_> {
    fn template_text(&mut self) -> Result<(Span, usize), Error> {
        let start = self.at;
        let bytes = self.source.as_bytes();
        let mut len = 0;
        while self.at < bytes.len()
            && bytes[self.at] != b'`'
            && bytes.get(self.at..self.at + 2) != Some(b"${")
        {
            if cooked(bytes, &mut self.at)?.is_some() {
                len += 1;
                if len > 1024 {
                    return Err(Error::String);
                }
            }
        }
        if self.at == bytes.len() {
            return Err(Error::Syntax);
        }
        Ok((
            Span {
                start: self.base + start as u32,
                len: (self.at - start) as u32,
            },
            len,
        ))
    }

    pub(super) fn template(&mut self) -> Result<u16, Error> {
        let mut first = NONE;
        let mut last = NONE;
        let mut total = 0;
        loop {
            let (text, len) = self.template_text()?;
            total += len;
            if total > 1024 {
                return Err(Error::String);
            }
            let part = self.add(Ast {
                kind: TEMPLATE_TEXT,
                text,
                ..Ast::EMPTY
            })?;
            if first == NONE {
                first = part;
            } else {
                self.ast[last as usize].next = part;
            }
            last = part;
            if self.source.as_bytes()[self.at] == b'`' {
                self.at += 1;
                self.advance()?;
                break;
            }
            self.at += 2;
            self.advance()?;
            let expression = self.expression(1)?;
            if self.value() == "," {
                return Err(Error::Unsupported);
            }
            if self.value() != "}" {
                return Err(Error::Syntax);
            }
            let part = self.add(Ast {
                kind: EXPR,
                a: expression,
                ..Ast::EMPTY
            })?;
            self.ast[last as usize].next = part;
            last = part;
            // The lexer already consumed '}', but must not lex the following raw text.
        }
        self.add(Ast {
            kind: TEMPLATE,
            a: first,
            ..Ast::EMPTY
        })
    }

    pub(super) fn skip_template(&mut self) -> Result<(), Error> {
        self.depth += 1;
        let result = if self.depth > 32 {
            Err(Error::Recursion)
        } else {
            self.skip_template_inner()
        };
        self.depth -= 1;
        result
    }

    fn skip_template_inner(&mut self) -> Result<(), Error> {
        loop {
            self.template_text()?;
            if self.source.as_bytes()[self.at] == b'`' {
                self.at += 1;
                return self.advance();
            }
            self.at += 2;
            self.advance()?;
            let mut braces = 1;
            let mut operand = true;
            loop {
                if self.token.kind == 0 {
                    return Err(Error::Syntax);
                }
                if self.value() == "`" {
                    self.skip_template()?;
                    operand = false;
                    continue;
                }
                if operand && matches!(self.value(), "/" | "/=") {
                    regexp::literal(self)?;
                    operand = false;
                    continue;
                }
                match self.value() {
                    "{" => braces += 1,
                    "}" => {
                        braces -= 1;
                        if braces == 0 {
                            break;
                        }
                    }
                    _ => {}
                }
                operand = operand_after(self.value());
                self.advance()?;
            }
        }
    }
}

#[inline(never)]
pub(super) fn append(e: &mut Engine<'_>, left: Span, right: Span) -> Result<Span, Error> {
    let len = (left.len + right.len) as usize;
    if len > 1024 {
        return Err(Error::String);
    }
    let mut bytes = [0; 1024];
    bytes[..left.len as usize].copy_from_slice(e.text(left).as_bytes());
    bytes[left.len as usize..len].copy_from_slice(e.text(right).as_bytes());
    e.store_script(&bytes[..len]).map_err(|_| Error::String)
}

impl Vm<'_> {
    #[inline(never)]
    fn template_cooked(&self, e: &mut Engine<'_>, text: Span) -> Result<Span, Error> {
        let mut bytes = [0; 1024];
        let mut at = 0;
        let mut len = 0;
        while at < text.len as usize {
            if let Some(byte) = cooked(e.text(text).as_bytes(), &mut at)? {
                if len == bytes.len() {
                    return Err(Error::String);
                }
                bytes[len] = byte;
                len += 1;
            }
        }
        e.store_script(&bytes[..len]).map_err(|_| Error::String)
    }

    #[inline(never)]
    pub(super) fn evaluate_template(
        &mut self,
        e: &mut Engine<'_>,
        mut part: u16,
    ) -> Result<Value, Error> {
        let mut result = e.store(b"").map_err(|_| Error::String)?;
        while part != NONE {
            self.tick()?;
            let node = self.ast[part as usize];
            let value = if node.kind == TEMPLATE_TEXT {
                for _ in 0..node.text.len {
                    self.tick()?;
                }
                self.template_cooked(e, node.text)?
            } else {
                let value = self.eval(e, node.a)?;
                let value = match value {
                    Value::Decimal(n) if n == 0.0 => Value::Number(0),
                    Value::Decimal(n) if n.abs() < 0.000001 => return Err(Error::Unsupported),
                    Value::Number(_)
                    | Value::Decimal(_)
                    | Value::Bool(_)
                    | Value::String(_)
                    | Value::Null
                    | Value::Undefined => value,
                    _ => return Err(Error::Unsupported),
                };
                self.string(e, value)?
            };
            // Scratch lives only during append/cooking, never across recursive interpolation.
            result = append(e, result, value)?;
            part = node.next;
        }
        Ok(Value::String(result))
    }
}
