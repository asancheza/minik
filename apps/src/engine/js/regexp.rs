//! ASCII Boolean regular expressions, compiled into the existing AST arena.
use super::{Ast, Engine, Error, NONE, Parser, Span, Vm};

const STATES: usize = 128;
const PATTERN: usize = 256;
const INPUT: usize = 1024;
const BYTE: u8 = 40;
const CLASS: u8 = 41;
const ANY: u8 = 42;
const SPLIT: u8 = 43;
const JUMP: u8 = 44;
const START: u8 = 45;
const END: u8 = 46;
const WORD: u8 = 47;
const ACCEPT: u8 = 48;

#[derive(Clone, Copy)]
enum Atom {
    Byte(u8),
    Class(u8),
    Word(bool),
}
struct Cursor<'a> {
    bytes: &'a [u8],
    at: usize,
}
impl Cursor<'_> {
    fn atom(&mut self, class: bool) -> Result<Atom, Error> {
        let byte = *self.bytes.get(self.at).ok_or(Error::Syntax)?;
        self.at += 1;
        if byte != b'\\' {
            return Ok(Atom::Byte(byte));
        }
        let byte = *self.bytes.get(self.at).ok_or(Error::Syntax)?;
        self.at += 1;
        Ok(match byte {
            b'd' => Atom::Class(1),
            b'D' => Atom::Class(2),
            b'w' => Atom::Class(3),
            b'W' => Atom::Class(4),
            b's' => Atom::Class(5),
            b'S' => Atom::Class(6),
            b'b' if class => Atom::Byte(8),
            b'b' => Atom::Word(true),
            b'B' if !class => Atom::Word(false),
            b'n' => Atom::Byte(b'\n'),
            b'r' => Atom::Byte(b'\r'),
            b't' => Atom::Byte(b'\t'),
            b'v' => Atom::Byte(11),
            b'f' => Atom::Byte(12),
            b'0' => {
                if self.bytes.get(self.at).is_some_and(u8::is_ascii_digit) {
                    return Err(Error::Unsupported);
                }
                Atom::Byte(0)
            }
            b'x' | b'u' => {
                let mut value = 0u32;
                for _ in 0..if byte == b'x' { 2 } else { 4 } {
                    let digit = *self.bytes.get(self.at).ok_or(Error::Syntax)?;
                    self.at += 1;
                    value = value * 16 + (digit as char).to_digit(16).ok_or(Error::Syntax)?;
                }
                if value > 127 {
                    return Err(Error::Unsupported);
                }
                Atom::Byte(value as u8)
            }
            byte if byte.is_ascii_punctuation() => Atom::Byte(byte),
            _ => return Err(Error::Unsupported),
        })
    }
    fn class_item(&mut self) -> Result<(Atom, Option<u8>), Error> {
        let atom = self.atom(true)?;
        if self.bytes.get(self.at) == Some(&b'-') && self.at + 1 < self.bytes.len() {
            self.at += 1;
            let end = self.atom(true)?;
            let (Atom::Byte(start), Atom::Byte(end)) = (atom, end) else {
                return Err(Error::Unsupported);
            };
            if start > end {
                return Err(Error::Syntax);
            }
            Ok((atom, Some(end)))
        } else {
            Ok((atom, None))
        }
    }
}
#[derive(Clone, Copy)]
struct Fragment {
    start: u16,
    head: u16,
    tail: u16,
}
struct Compiler<'p, 'a> {
    parser: &'p mut Parser<'a>,
    text: &'a [u8],
    span: Span,
    at: usize,
    base: usize,
    depth: usize,
}
impl Compiler<'_, '_> {
    fn node(&mut self, node: Ast) -> Result<u16, Error> {
        if *self.parser.count - self.base == STATES {
            return Err(Error::RegExp);
        }
        self.parser.add(node)
    }
    fn edge(&mut self, edge: u16) -> &mut u16 {
        let node = &mut self.parser.ast[(edge / 2) as usize];
        if edge & 1 == 0 {
            &mut node.c
        } else {
            &mut node.d
        }
    }
    fn patch(&mut self, mut edge: u16, target: u16) {
        while edge != NONE {
            let next = *self.edge(edge);
            let node = &mut self.parser.ast[(edge / 2) as usize];
            if edge & 1 == 0 {
                node.a = target;
            } else {
                node.b = target;
            }
            edge = next;
        }
    }
    fn join(&mut self, left: Fragment, right: Fragment, start: u16) -> Fragment {
        *self.edge(left.tail) = right.head;
        Fragment {
            start,
            head: left.head,
            tail: right.tail,
        }
    }
    fn single(&mut self, node: Ast) -> Result<Fragment, Error> {
        let start = self.node(node)?;
        Ok(Fragment {
            start,
            head: start * 2,
            tail: start * 2,
        })
    }
    fn expression(&mut self) -> Result<Fragment, Error> {
        let mut left = self.sequence()?;
        while self.text.get(self.at) == Some(&b'|') {
            self.at += 1;
            let right = self.sequence()?;
            let start = self.node(Ast {
                kind: SPLIT,
                a: left.start,
                b: right.start,
                ..Ast::EMPTY
            })?;
            left = self.join(left, right, start);
        }
        Ok(left)
    }
    fn sequence(&mut self) -> Result<Fragment, Error> {
        let mut result: Option<Fragment> = None;
        while self.at < self.text.len() && !matches!(self.text[self.at], b'|' | b')') {
            let next = self.repeat()?;
            result = Some(if let Some(left) = result {
                self.patch(left.head, next.start);
                Fragment {
                    start: left.start,
                    ..next
                }
            } else {
                next
            });
        }
        match result {
            Some(result) => Ok(result),
            None => self.single(Ast {
                kind: JUMP,
                ..Ast::EMPTY
            }),
        }
    }
    fn repeat(&mut self) -> Result<Fragment, Error> {
        let assertion = self
            .text
            .get(self.at)
            .is_some_and(|byte| matches!(byte, b'^' | b'$'))
            || self.text[self.at..].starts_with(b"\\b")
            || self.text[self.at..].starts_with(b"\\B");
        let mut value = self.atom()?;
        if let Some(&quantifier @ (b'*' | b'+' | b'?')) = self.text.get(self.at) {
            if assertion {
                return Err(Error::Syntax);
            }
            self.at += 1;
            let split = self.node(Ast {
                kind: SPLIT,
                a: value.start,
                ..Ast::EMPTY
            })?;
            let out = Fragment {
                start: split,
                head: split * 2 + 1,
                tail: split * 2 + 1,
            };
            value = if quantifier == b'?' {
                self.join(value, out, split)
            } else {
                self.patch(value.head, split);
                Fragment {
                    start: if quantifier == b'+' {
                        value.start
                    } else {
                        split
                    },
                    ..out
                }
            };
            if self
                .text
                .get(self.at)
                .is_some_and(|byte| matches!(byte, b'*' | b'+' | b'?' | b'{'))
            {
                return Err(Error::Unsupported);
            }
        }
        if self.text.get(self.at) == Some(&b'{') {
            return Err(Error::Unsupported);
        }
        Ok(value)
    }
    fn atom(&mut self) -> Result<Fragment, Error> {
        let start = self.at;
        let byte = *self.text.get(start).ok_or(Error::Syntax)?;
        self.at += 1;
        if byte == b'(' {
            if self.depth == 16 {
                return Err(Error::RegExp);
            }
            if self.text.get(self.at) == Some(&b'?') {
                if self.text.get(self.at + 1) != Some(&b':') {
                    return Err(Error::Unsupported);
                }
                self.at += 2;
            }
            self.depth += 1;
            let result = self.expression()?;
            self.depth -= 1;
            if self.text.get(self.at) != Some(&b')') {
                return Err(Error::Syntax);
            }
            self.at += 1;
            return Ok(result);
        }
        let node = match byte {
            b'*' | b'+' | b'?' | b')' => return Err(Error::Syntax),
            b'{' | b'}' => return Err(Error::Unsupported),
            b'.' => Ast {
                kind: ANY,
                ..Ast::EMPTY
            },
            b'^' => Ast {
                kind: START,
                ..Ast::EMPTY
            },
            b'$' => Ast {
                kind: END,
                ..Ast::EMPTY
            },
            b'[' => {
                let body = self.at;
                while self.at < self.text.len() && self.text[self.at] != b']' {
                    if self.text[self.at] == b'\\' {
                        self.at += 1;
                    }
                    self.at += 1;
                }
                if self.at >= self.text.len() {
                    return Err(Error::Syntax);
                }
                let raw = &self.text[body..self.at];
                let mut cursor = Cursor {
                    bytes: raw,
                    at: usize::from(raw.first() == Some(&b'^')),
                };
                while cursor.at < raw.len() {
                    cursor.class_item()?;
                }
                let text = Span {
                    start: self.span.start + body as u32,
                    len: (self.at - body) as u32,
                };
                self.at += 1;
                Ast {
                    kind: CLASS,
                    text,
                    ..Ast::EMPTY
                }
            }
            _ => {
                let mut cursor = Cursor {
                    bytes: self.text,
                    at: start,
                };
                let atom = cursor.atom(false)?;
                self.at = cursor.at;
                match atom {
                    Atom::Byte(byte) => Ast {
                        kind: BYTE,
                        number: byte as i32,
                        ..Ast::EMPTY
                    },
                    Atom::Class(class) => Ast {
                        kind: CLASS,
                        number: class as i32,
                        ..Ast::EMPTY
                    },
                    Atom::Word(positive) => Ast {
                        kind: WORD,
                        number: i32::from(positive),
                        ..Ast::EMPTY
                    },
                }
            }
        };
        self.single(node)
    }
}
pub(super) fn literal(parser: &mut Parser<'_>) -> Result<u16, Error> {
    let start = (parser.token.text.start - parser.base) as usize + 1;
    let bytes = parser.source.as_bytes();
    let mut at = start;
    let mut escaped = false;
    let mut class = false;
    while let Some(&byte) = bytes.get(at) {
        if !byte.is_ascii() {
            return Err(Error::Unsupported);
        }
        if matches!(byte, b'\n' | b'\r') {
            return Err(Error::Syntax);
        }
        if !escaped && byte == b'/' && !class {
            break;
        }
        if !escaped {
            if byte == b'[' {
                class = true;
            }
            if byte == b']' {
                class = false;
            }
        }
        escaped = !escaped && byte == b'\\';
        at += 1;
    }
    if at == bytes.len() {
        return Err(Error::Syntax);
    }
    if at - start > PATTERN {
        return Err(Error::RegExp);
    }
    let pattern_end = at;
    at += 1;
    let mut flags = 0;
    while bytes
        .get(at)
        .is_some_and(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$'))
    {
        if bytes[at] != b'i' {
            return Err(Error::Unsupported);
        }
        if flags != 0 {
            return Err(Error::Syntax);
        }
        flags = 1;
        at += 1;
    }
    let span = Span {
        start: parser.base + start as u32,
        len: (pattern_end - start) as u32,
    };
    let base = *parser.count;
    let source = parser.source;
    let mut compiler = Compiler {
        parser,
        text: &source.as_bytes()[start..pattern_end],
        span,
        at: 0,
        base,
        depth: 0,
    };
    let fragment = compiler.expression()?;
    if compiler.at != compiler.text.len() {
        return Err(Error::Syntax);
    }
    let accept = compiler.node(Ast {
        kind: ACCEPT,
        ..Ast::EMPTY
    })?;
    compiler.patch(fragment.head, accept);
    let count = *compiler.parser.count - base;
    compiler.parser.at = at;
    compiler.parser.advance()?;
    compiler.parser.add(Ast {
        kind: super::REGEXP,
        text: span,
        a: fragment.start,
        b: base as u16,
        c: count as u16,
        d: flags,
        ..Ast::EMPTY
    })
}
fn word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}
fn primitive(class: u8, byte: u8) -> bool {
    match class {
        1 => byte.is_ascii_digit(),
        2 => !byte.is_ascii_digit(),
        3 => word(byte),
        4 => !word(byte),
        5 => matches!(byte, b'\t' | b'\n' | 11 | 12 | b'\r' | b' '),
        6 => !matches!(byte, b'\t' | b'\n' | 11 | 12 | b'\r' | b' '),
        _ => false,
    }
}
fn byte_match(expected: u8, actual: u8, insensitive: bool) -> bool {
    expected == actual || insensitive && expected.eq_ignore_ascii_case(&actual)
}
fn class_match(
    vm: &mut Vm<'_>,
    e: &Engine<'_>,
    node: Ast,
    byte: u8,
    insensitive: bool,
) -> Result<bool, Error> {
    if node.number != 0 {
        return Ok(primitive(node.number as u8, byte));
    }
    let bytes = e.text(node.text).as_bytes();
    let negated = bytes.first() == Some(&b'^');
    let mut cursor = Cursor {
        bytes,
        at: usize::from(negated),
    };
    let mut found = false;
    while cursor.at < bytes.len() {
        vm.tick()?;
        let (atom, end) = cursor.class_item()?;
        found |= match (atom, end) {
            (Atom::Byte(start), Some(end)) => {
                (start..=end).contains(&byte)
                    || insensitive
                        && ((start..=end).contains(&byte.to_ascii_lowercase())
                            || (start..=end).contains(&byte.to_ascii_uppercase()))
            }
            (Atom::Byte(expected), None) => byte_match(expected, byte, insensitive),
            (Atom::Class(class), None) => primitive(class, byte),
            _ => return Err(Error::RegExp),
        };
    }
    Ok(found != negated)
}
struct Set {
    seen: [bool; STATES],
    queue: [u16; STATES],
    len: usize,
}
impl Set {
    fn new() -> Self {
        Self {
            seen: [false; STATES],
            queue: [NONE; STATES],
            len: 0,
        }
    }
    fn clear(&mut self) {
        self.seen.fill(false);
        self.len = 0;
    }
    fn push(&mut self, program: Ast, id: u16) -> Result<(), Error> {
        let index = id.checked_sub(program.b).ok_or(Error::RegExp)? as usize;
        if index >= program.c as usize || index >= STATES {
            return Err(Error::RegExp);
        }
        if !self.seen[index] {
            self.seen[index] = true;
            self.queue[self.len] = id;
            self.len += 1;
        }
        Ok(())
    }
}
/// Each NFA state is visited at most once per input position, including empty cycles.
#[inline(never)]
pub(super) fn test(vm: &mut Vm<'_>, e: &Engine<'_>, id: u16, input: Span) -> Result<bool, Error> {
    let program = vm.ast[id as usize];
    let bytes = e.text(input).as_bytes();
    if !bytes.is_ascii() {
        return Err(Error::Unsupported);
    }
    if bytes.len() > INPUT {
        return Err(Error::RegExp);
    }
    let mut current = Set::new();
    let mut next = Set::new();
    for position in 0..=bytes.len() {
        vm.tick()?;
        current.push(program, program.a)?;
        let mut head = 0;
        while head < current.len {
            vm.tick()?;
            let state = vm.ast[current.queue[head] as usize];
            head += 1;
            let epsilon = match state.kind {
                SPLIT => {
                    current.push(program, state.b)?;
                    true
                }
                JUMP => true,
                START => position == 0,
                END => position == bytes.len(),
                WORD => {
                    ((position > 0 && word(bytes[position - 1]))
                        != bytes.get(position).is_some_and(|&byte| word(byte)))
                        == (state.number != 0)
                }
                ACCEPT => return Ok(true),
                BYTE | CLASS | ANY => false,
                _ => return Err(Error::RegExp),
            };
            if epsilon {
                current.push(program, state.a)?;
            }
        }
        let Some(&byte) = bytes.get(position) else {
            break;
        };
        for index in 0..current.len {
            vm.tick()?;
            let state = vm.ast[current.queue[index] as usize];
            let matched = match state.kind {
                BYTE => byte_match(state.number as u8, byte, program.d != 0),
                CLASS => class_match(vm, e, state, byte, program.d != 0)?,
                ANY => !matches!(byte, b'\n' | b'\r'),
                _ => false,
            };
            if matched {
                next.push(program, state.a)?;
            }
        }
        core::mem::swap(&mut current, &mut next);
        next.clear();
    }
    Ok(false)
}
