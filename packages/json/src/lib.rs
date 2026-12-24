#![no_std]

use core::fmt::{self, Write};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Null,
    Bool,
    Number,
    String,
    Array,
    Object,
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    kind: Kind,
    start: usize,
    end: usize,
    next: usize,
}

impl Token {
    pub const EMPTY: Self = Self {
        kind: Kind::Null,
        start: 0,
        end: 0,
        next: 0,
    };
}

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub depth: usize,
    pub tokens: usize,
    /// Maximum encoded bytes inside any individual string.
    pub string_bytes: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            depth: 16,
            tokens: 1024,
            string_bytes: 4096,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    Syntax,
    Depth,
    Tokens,
    StringLimit,
    DuplicateKey,
    Type,
    Output,
}

pub struct Document<'a, 't> {
    input: &'a str,
    tokens: &'t [Token],
}

#[derive(Clone, Copy)]
pub struct Value<'a, 't> {
    input: &'a str,
    tokens: &'t [Token],
    index: usize,
}

pub struct Children<'a, 't> {
    value: Value<'a, 't>,
    index: usize,
    end: usize,
}

impl<'a, 't> Document<'a, 't> {
    /// Parses one complete UTF-8 JSON value with no allocation. Duplicate object
    /// keys (including differently escaped spellings) are rejected.
    pub fn parse(input: &'a str, tokens: &'t mut [Token], limits: Limits) -> Result<Self, Error> {
        let mut parser = Parser {
            input,
            tokens,
            limits,
            offset: 0,
            count: 0,
        };
        parser.value(0)?;
        parser.space();
        if parser.offset != input.len() {
            return Err(Error::Syntax);
        }
        let count = parser.count;
        Ok(Self {
            input,
            tokens: &tokens[..count],
        })
    }

    pub fn root(&self) -> Value<'a, '_> {
        Value {
            input: self.input,
            tokens: self.tokens,
            index: 0,
        }
    }
}

impl<'a, 't> Value<'a, 't> {
    pub fn kind(self) -> Kind {
        self.tokens[self.index].kind
    }

    /// Exact source lexeme; numbers are never converted to floating point.
    pub fn raw(self) -> &'a str {
        let token = self.tokens[self.index];
        &self.input[token.start..token.end]
    }

    pub fn children(self) -> Result<Children<'a, 't>, Error> {
        if !matches!(self.kind(), Kind::Array | Kind::Object) {
            return Err(Error::Type);
        }
        Ok(Children {
            value: self,
            index: self.index + 1,
            end: self.tokens[self.index].next,
        })
    }

    pub fn member(self, name: &str) -> Result<Option<Self>, Error> {
        if self.kind() != Kind::Object {
            return Err(Error::Type);
        }
        let mut children = self.children()?;
        while let Some(key) = children.next() {
            let value = children.next().ok_or(Error::Syntax)?;
            if key.string_eq(name)? {
                return Ok(Some(value));
            }
        }
        Ok(None)
    }

    pub fn string_eq(self, text: &str) -> Result<bool, Error> {
        Ok(self.chars()?.eq(text.chars()))
    }

    pub fn write_string(self, output: &mut impl Write) -> Result<(), Error> {
        for ch in self.chars()? {
            output.write_char(ch).map_err(|_| Error::Output)?;
        }
        Ok(())
    }

    pub fn chars(self) -> Result<impl Iterator<Item = char> + 'a, Error> {
        if self.kind() != Kind::String {
            return Err(Error::Type);
        }
        let raw = self.raw();
        Ok(Decoded {
            chars: raw[1..raw.len() - 1].chars(),
        })
    }

    pub fn u64(self) -> Result<u64, Error> {
        if self.kind() != Kind::Number {
            return Err(Error::Type);
        }
        self.raw().parse().map_err(|_| Error::Type)
    }
}

impl<'a, 't> Iterator for Children<'a, 't> {
    type Item = Value<'a, 't>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.index >= self.end {
            return None;
        }
        let value = Value {
            index: self.index,
            ..self.value
        };
        self.index = value.tokens[self.index].next;
        Some(value)
    }
}

struct Decoded<'a> {
    chars: core::str::Chars<'a>,
}

fn hex(chars: &mut core::str::Chars<'_>) -> Option<u32> {
    let mut value = 0;
    for _ in 0..4 {
        value = value * 16 + chars.next()?.to_digit(16)?;
    }
    Some(value)
}

impl Iterator for Decoded<'_> {
    type Item = char;

    fn next(&mut self) -> Option<char> {
        let ch = self.chars.next()?;
        if ch != '\\' {
            return Some(ch);
        }
        Some(match self.chars.next()? {
            '"' => '"',
            '\\' => '\\',
            '/' => '/',
            'b' => '\u{8}',
            'f' => '\u{c}',
            'n' => '\n',
            'r' => '\r',
            't' => '\t',
            'u' => {
                let mut value = hex(&mut self.chars)?;
                if (0xd800..=0xdbff).contains(&value) {
                    if self.chars.next()? != '\\' || self.chars.next()? != 'u' {
                        return None;
                    }
                    let low = hex(&mut self.chars)?;
                    if !(0xdc00..=0xdfff).contains(&low) {
                        return None;
                    }
                    value = 0x10000 + ((value - 0xd800) << 10) + low - 0xdc00;
                }
                char::from_u32(value)?
            }
            _ => return None,
        })
    }
}

struct Parser<'a, 't> {
    input: &'a str,
    tokens: &'t mut [Token],
    limits: Limits,
    offset: usize,
    count: usize,
}

impl Parser<'_, '_> {
    fn byte(&self) -> Option<u8> {
        self.input.as_bytes().get(self.offset).copied()
    }

    fn space(&mut self) {
        while matches!(self.byte(), Some(b' ' | b'\r' | b'\n' | b'\t')) {
            self.offset += 1;
        }
    }

    fn take(&mut self, byte: u8) -> Result<(), Error> {
        if self.byte() != Some(byte) {
            return Err(Error::Syntax);
        }
        self.offset += 1;
        Ok(())
    }

    fn value(&mut self, depth: usize) -> Result<(), Error> {
        self.space();
        if depth > self.limits.depth.min(32) {
            return Err(Error::Depth);
        }
        if self.count >= self.tokens.len().min(self.limits.tokens) {
            return Err(Error::Tokens);
        }
        let index = self.count;
        self.count += 1;
        let start = self.offset;
        let kind = match self.byte().ok_or(Error::Syntax)? {
            b'{' => {
                self.container(depth, index, true)?;
                Kind::Object
            }
            b'[' => {
                self.container(depth, index, false)?;
                Kind::Array
            }
            b'"' => {
                self.string()?;
                Kind::String
            }
            b'n' => {
                self.literal("null")?;
                Kind::Null
            }
            b't' => {
                self.literal("true")?;
                Kind::Bool
            }
            b'f' => {
                self.literal("false")?;
                Kind::Bool
            }
            b'-' | b'0'..=b'9' => {
                self.number()?;
                Kind::Number
            }
            _ => return Err(Error::Syntax),
        };
        self.tokens[index] = Token {
            kind,
            start,
            end: self.offset,
            next: self.count,
        };
        Ok(())
    }

    fn literal(&mut self, text: &str) -> Result<(), Error> {
        if !self.input[self.offset..].starts_with(text) {
            return Err(Error::Syntax);
        }
        self.offset += text.len();
        Ok(())
    }

    fn container(&mut self, depth: usize, index: usize, object: bool) -> Result<(), Error> {
        self.offset += 1;
        self.space();
        let close = if object { b'}' } else { b']' };
        if self.byte() == Some(close) {
            self.offset += 1;
            return Ok(());
        }
        loop {
            if object {
                self.space();
                if self.byte() != Some(b'"') {
                    return Err(Error::Syntax);
                }
                let key = self.count;
                self.value(depth + 1)?;
                let token = self.tokens[key];
                let current = Decoded {
                    chars: self.input[token.start + 1..token.end - 1].chars(),
                };
                let mut previous = index + 1;
                while previous < key {
                    let token = self.tokens[previous];
                    if (Decoded {
                        chars: self.input[token.start + 1..token.end - 1].chars(),
                    })
                    .eq(Decoded {
                        chars: current.chars.clone(),
                    }) {
                        return Err(Error::DuplicateKey);
                    }
                    previous = self.tokens[previous + 1].next;
                }
                self.space();
                self.take(b':')?;
            }
            self.value(depth + 1)?;
            self.space();
            if self.byte() == Some(close) {
                self.offset += 1;
                break;
            }
            self.take(b',')?;
        }
        Ok(())
    }

    fn string(&mut self) -> Result<(), Error> {
        self.take(b'"')?;
        let start = self.offset;
        loop {
            let byte = self.byte().ok_or(Error::Syntax)?;
            if byte == b'"' {
                if self.offset - start > self.limits.string_bytes {
                    return Err(Error::StringLimit);
                }
                self.offset += 1;
                return Ok(());
            }
            if byte < 0x20 {
                return Err(Error::Syntax);
            }
            if byte == b'\\' {
                self.offset += 1;
                match self.byte().ok_or(Error::Syntax)? {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {
                        self.offset += 1;
                    }
                    b'u' => {
                        self.offset += 1;
                        let high = self.codepoint()?;
                        if (0xd800..=0xdbff).contains(&high) {
                            self.take(b'\\')?;
                            self.take(b'u')?;
                            if !(0xdc00..=0xdfff).contains(&self.codepoint()?) {
                                return Err(Error::Syntax);
                            }
                        } else if (0xdc00..=0xdfff).contains(&high) {
                            return Err(Error::Syntax);
                        }
                    }
                    _ => return Err(Error::Syntax),
                }
            } else {
                self.offset += 1;
            }
        }
    }

    fn codepoint(&mut self) -> Result<u32, Error> {
        let mut chars = self.input[self.offset..].chars();
        let code = hex(&mut chars).ok_or(Error::Syntax)?;
        self.offset += 4;
        Ok(code)
    }

    fn digits(&mut self) -> Result<(), Error> {
        let start = self.offset;
        while self.byte().is_some_and(|b| b.is_ascii_digit()) {
            self.offset += 1;
        }
        if self.offset == start {
            return Err(Error::Syntax);
        }
        Ok(())
    }

    fn number(&mut self) -> Result<(), Error> {
        if self.byte() == Some(b'-') {
            self.offset += 1;
        }
        if self.byte() == Some(b'0') {
            self.offset += 1;
        } else {
            self.digits()?;
        }
        if self.byte() == Some(b'.') {
            self.offset += 1;
            self.digits()?;
        }
        if matches!(self.byte(), Some(b'e' | b'E')) {
            self.offset += 1;
            if matches!(self.byte(), Some(b'+' | b'-')) {
                self.offset += 1;
            }
            self.digits()?;
        }
        Ok(())
    }
}

impl fmt::Display for Error {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(out, "JSON {:?}", self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nested_and_lexemes() {
        let mut tokens = [Token::EMPTY; 32];
        let doc = Document::parse(
            r#"{"a":[true,null,-123456789012345678901.20e+100],"s":"\ud83d\ude00\n"}"#,
            &mut tokens,
            Limits::default(),
        )
        .unwrap();
        let value = doc.root().member("a").unwrap().unwrap();
        assert_eq!(
            value.children().unwrap().nth(2).unwrap().raw(),
            "-123456789012345678901.20e+100"
        );
        assert!(doc
            .root()
            .member("s")
            .unwrap()
            .unwrap()
            .string_eq("😀\n")
            .unwrap());
    }

    #[test]
    fn rejects_invalid_and_escaped_duplicate_keys() {
        for input in [
            "",
            "01",
            "-",
            "[1,]",
            "{\"x\":}",
            "true false",
            "\"\n\"",
            r#""\ud800""#,
            r#""\udc00""#,
            r#""\ud800\u0000""#,
            r#"{"a":1,"\u0061":2}"#,
            r#"{"x":[],"x":{}}"#,
            "1e",
            "1.",
        ] {
            let mut tokens = [Token::EMPTY; 64];
            assert!(
                Document::parse(input, &mut tokens, Limits::default()).is_err(),
                "{input}"
            );
        }
    }

    #[test]
    fn enforces_each_budget() {
        let limits = Limits {
            depth: 1,
            tokens: 8,
            string_bytes: 3,
        };
        let mut tokens = [Token::EMPTY; 8];
        assert!(matches!(
            Document::parse("[[0]]", &mut tokens, limits),
            Err(Error::Depth)
        ));
        assert!(matches!(
            Document::parse(r#""abcd""#, &mut tokens, limits),
            Err(Error::StringLimit)
        ));
        assert!(matches!(
            Document::parse("[0,1,2,3,4,5,6,7]", &mut tokens, limits),
            Err(Error::Tokens)
        ));
    }
}
