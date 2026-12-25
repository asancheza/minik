//! A source-parsed, bounded integer JavaScript/DOM subset, not a pattern evaluator.
use super::{Engine, Span, NONE};

pub const ASTS: usize = 2048;
pub const BINDINGS: usize = 128;
const OPS: usize = 20000;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Error {
    Syntax,
    Unsupported,
    Operations,
    Recursion,
    Ast,
    Bindings,
    Scopes,
    String,
    Type,
    Reference,
    Arithmetic,
    Dom,
}
impl core::fmt::Display for Error {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::Syntax => "syntax error",
            Self::Unsupported => "unsupported syntax/API",
            Self::Operations => "operation budget exceeded",
            Self::Recursion => "recursion budget exceeded",
            Self::Ast => "AST budget exceeded",
            Self::Bindings => "binding budget exceeded",
            Self::Scopes => "scope budget exceeded",
            Self::String => "string budget exceeded",
            Self::Type => "type error",
            Self::Reference => "unknown identifier",
            Self::Arithmetic => "integer arithmetic limit",
            Self::Dom => "DOM operation failed",
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(i32),
    String(Span),
    Dom(u16),
    Document,
    Style(u16),
    Function(u16, u16),
    Builtin(u8, u16),
}
impl Value {
    fn truth(self) -> bool {
        !matches!(
            self,
            Self::Undefined | Self::Null | Self::Bool(false) | Self::Number(0)
        ) && !matches!(self, Self::String(Span { len: 0, .. }))
    }
}
#[derive(Clone, Copy)]
pub struct Ast {
    kind: u8,
    text: Span,
    number: i32,
    a: u16,
    b: u16,
    c: u16,
    d: u16,
    next: u16,
}
impl Ast {
    pub const EMPTY: Self = Self {
        kind: 0,
        text: Span { start: 0, len: 0 },
        number: 0,
        a: NONE,
        b: NONE,
        c: NONE,
        d: NONE,
        next: NONE,
    };
}
#[derive(Clone, Copy)]
pub struct Binding {
    name: Span,
    value: Value,
    scope: u16,
    constant: bool,
}
impl Binding {
    pub const EMPTY: Self = Self {
        name: Span { start: 0, len: 0 },
        value: Value::Undefined,
        scope: 0,
        constant: false,
    };
}
// Expression and statement kinds.
const NUM: u8 = 1;
const STR: u8 = 2;
const ID: u8 = 3;
const MEMBER: u8 = 4;
const CALL: u8 = 5;
const BINARY: u8 = 6;
const ASSIGN: u8 = 7;
const UNARY: u8 = 8;
const FUNCTION: u8 = 9;
const BLOCK: u8 = 10;
const DECL: u8 = 11;
const IF: u8 = 12;
const WHILE: u8 = 13;
const FOR: u8 = 14;
const RETURN: u8 = 15;
const EXPR: u8 = 16;
const POST: u8 = 17;

#[derive(Clone, Copy)]
struct Token {
    kind: u8,
    text: Span,
}
struct Parser<'a> {
    source: &'a str,
    base: u32,
    at: usize,
    token: Token,
    ast: &'a mut [Ast],
    count: &'a mut usize,
    depth: usize,
}
impl Parser<'_> {
    fn value(&self) -> &str {
        let start = (self.token.text.start - self.base) as usize;
        &self.source[start..start + self.token.text.len as usize]
    }
    fn advance(&mut self) -> Result<(), Error> {
        let b = self.source.as_bytes();
        loop {
            while self.at < b.len() && b[self.at].is_ascii_whitespace() {
                self.at += 1;
            }
            if b.get(self.at..self.at + 2) == Some(b"//") {
                while self.at < b.len() && b[self.at] != b'\n' {
                    self.at += 1;
                }
            } else if b.get(self.at..self.at + 2) == Some(b"/*") {
                let end = self.source[self.at + 2..].find("*/").ok_or(Error::Syntax)?;
                self.at += end + 4;
            } else {
                break;
            }
        }
        let start = self.at;
        let mut kind = 0;
        if self.at < b.len() {
            let c = b[self.at];
            self.at += 1;
            if c.is_ascii_alphabetic() || c == b'_' || c == b'$' {
                kind = 1;
                while self.at < b.len()
                    && (b[self.at].is_ascii_alphanumeric() || b"_$".contains(&b[self.at]))
                {
                    self.at += 1;
                }
            } else if c.is_ascii_digit() {
                kind = 2;
                while self.at < b.len() && b[self.at].is_ascii_digit() {
                    self.at += 1;
                }
            } else if c == b'\'' || c == b'"' {
                kind = 3;
                while self.at < b.len() && b[self.at] != c {
                    if b[self.at] == b'\\' {
                        self.at += 1;
                    }
                    if self.at >= b.len() || b[self.at] == b'\n' || b[self.at] == b'\r' {
                        return Err(Error::Syntax);
                    }
                    self.at += 1;
                }
                if self.at == b.len() {
                    return Err(Error::Syntax);
                }
                self.at += 1;
            } else {
                kind = 4;
                if self.at < b.len()
                    && matches!(
                        &b[start..self.at + 1],
                        b"=="
                            | b"!="
                            | b"<="
                            | b">="
                            | b"&&"
                            | b"||"
                            | b"++"
                            | b"--"
                            | b"+="
                            | b"-="
                    )
                {
                    self.at += 1;
                    if self.at < b.len()
                        && b[self.at] == b'='
                        && matches!(&b[start..self.at], b"==" | b"!=")
                    {
                        self.at += 1;
                    }
                }
            }
        }
        self.token = Token {
            kind,
            text: Span {
                start: self.base + start as u32,
                len: (self.at - start) as u32,
            },
        };
        Ok(())
    }
    fn eat(&mut self, s: &str) -> Result<bool, Error> {
        if self.value() == s {
            self.advance()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn expect(&mut self, s: &str) -> Result<(), Error> {
        if self.eat(s)? {
            Ok(())
        } else {
            Err(Error::Syntax)
        }
    }
    fn add(&mut self, node: Ast) -> Result<u16, Error> {
        if *self.count == self.ast.len() {
            return Err(Error::Ast);
        }
        let id = *self.count as u16;
        self.ast[*self.count] = node;
        *self.count += 1;
        Ok(id)
    }
    fn statements(&mut self, close: bool) -> Result<u16, Error> {
        let mut first = NONE;
        let mut last = NONE;
        while self.token.kind != 0 && (!close || self.value() != "}") {
            let id = self.statement()?;
            if first == NONE {
                first = id;
            } else {
                self.ast[last as usize].next = id;
            }
            last = id;
        }
        if close {
            self.expect("}")?;
        }
        Ok(first)
    }
    fn statement(&mut self) -> Result<u16, Error> {
        self.depth += 1;
        if self.depth > 32 {
            return Err(Error::Recursion);
        }
        let result = self.statement_inner();
        self.depth -= 1;
        result
    }
    fn statement_inner(&mut self) -> Result<u16, Error> {
        if self.eat(";")? {
            return self.add(Ast {
                kind: BLOCK,
                ..Ast::EMPTY
            });
        }
        if self.eat("{")? {
            let a = self.statements(true)?;
            return self.add(Ast {
                kind: BLOCK,
                a,
                ..Ast::EMPTY
            });
        }
        if matches!(self.value(), "let" | "const" | "var") {
            let constant = self.value() == "const";
            let lexical = self.value() != "var";
            self.advance()?;
            if self.token.kind != 1 {
                return Err(Error::Syntax);
            }
            let text = self.token.text;
            self.advance()?;
            let a = if self.eat("=")? {
                self.expression(1)?
            } else {
                NONE
            };
            if constant && a == NONE {
                return Err(Error::Syntax);
            }
            self.terminator()?;
            return self.add(Ast {
                kind: DECL,
                text,
                a,
                c: u16::from(lexical),
                number: i32::from(constant),
                ..Ast::EMPTY
            });
        }
        if self.eat("function")? {
            if self.token.kind != 1 {
                return Err(Error::Syntax);
            }
            let name = self.token.text;
            self.advance()?;
            let a = self.function()?;
            return self.add(Ast {
                kind: DECL,
                text: name,
                a,
                c: 1,
                ..Ast::EMPTY
            });
        }
        if self.eat("if")? {
            self.expect("(")?;
            let a = self.expression(1)?;
            self.expect(")")?;
            let b = self.statement()?;
            let c = if self.eat("else")? {
                self.statement()?
            } else {
                NONE
            };
            return self.add(Ast {
                kind: IF,
                a,
                b,
                c,
                ..Ast::EMPTY
            });
        }
        if self.eat("while")? {
            self.expect("(")?;
            let a = self.expression(1)?;
            self.expect(")")?;
            let b = self.statement()?;
            return self.add(Ast {
                kind: WHILE,
                a,
                b,
                ..Ast::EMPTY
            });
        }
        if self.eat("for")? {
            self.expect("(")?;
            let a = if matches!(self.value(), "let" | "const" | "var") {
                self.statement()?
            } else if self.eat(";")? {
                NONE
            } else {
                let a = self.expression(1)?;
                self.expect(";")?;
                self.add(Ast {
                    kind: EXPR,
                    a,
                    ..Ast::EMPTY
                })?
            };
            let b = if self.value() == ";" {
                NONE
            } else {
                self.expression(1)?
            };
            self.expect(";")?;
            let c = if self.value() == ")" {
                NONE
            } else {
                self.expression(1)?
            };
            self.expect(")")?;
            let d = self.statement()?;
            return self.add(Ast {
                kind: FOR,
                a,
                b,
                c,
                d,
                ..Ast::EMPTY
            });
        }
        if self.eat("return")? {
            let a = if matches!(self.value(), ";" | "}" | "") {
                NONE
            } else {
                self.expression(1)?
            };
            self.terminator()?;
            return self.add(Ast {
                kind: RETURN,
                a,
                ..Ast::EMPTY
            });
        }
        if matches!(
            self.value(),
            "class"
                | "new"
                | "switch"
                | "try"
                | "throw"
                | "break"
                | "continue"
                | "import"
                | "export"
                | "async"
        ) {
            return Err(Error::Unsupported);
        }
        let a = self.expression(1)?;
        self.terminator()?;
        self.add(Ast {
            kind: EXPR,
            a,
            ..Ast::EMPTY
        })
    }
    fn terminator(&mut self) -> Result<(), Error> {
        if self.eat(";")? || self.value() == "}" || self.token.kind == 0 {
            Ok(())
        } else {
            Err(Error::Syntax)
        }
    }
    fn function(&mut self) -> Result<u16, Error> {
        self.expect("(")?;
        let mut first = NONE;
        let mut last = NONE;
        if self.value() != ")" {
            loop {
                if self.token.kind != 1 {
                    return Err(Error::Syntax);
                }
                let id = self.add(Ast {
                    kind: ID,
                    text: self.token.text,
                    ..Ast::EMPTY
                })?;
                if first == NONE {
                    first = id;
                } else {
                    self.ast[last as usize].next = id;
                }
                last = id;
                self.advance()?;
                if !self.eat(",")? {
                    break;
                }
            }
        }
        self.expect(")")?;
        self.expect("{")?;
        let b = self.statements(true)?;
        self.add(Ast {
            kind: FUNCTION,
            a: first,
            b,
            ..Ast::EMPTY
        })
    }
    fn expression(&mut self, minimum: u8) -> Result<u16, Error> {
        self.depth += 1;
        if self.depth > 32 {
            return Err(Error::Recursion);
        }
        let result = self.expression_inner(minimum);
        self.depth -= 1;
        result
    }
    fn expression_inner(&mut self, minimum: u8) -> Result<u16, Error> {
        let token = self.token;
        let mut left;
        if matches!(self.value(), "!" | "-" | "+") {
            self.advance()?;
            let a = self.expression(9)?;
            left = self.add(Ast {
                kind: UNARY,
                text: token.text,
                a,
                ..Ast::EMPTY
            })?;
        } else if self.eat("(")? {
            left = self.expression(1)?;
            self.expect(")")?;
        } else if self.eat("function")? {
            left = self.function()?;
        } else {
            left = match token.kind {
                1 => self.add(Ast {
                    kind: ID,
                    text: token.text,
                    ..Ast::EMPTY
                })?,
                2 => self.add(Ast {
                    kind: NUM,
                    number: self.value().parse().map_err(|_| Error::Arithmetic)?,
                    ..Ast::EMPTY
                })?,
                3 => self.add(Ast {
                    kind: STR,
                    text: Span {
                        start: token.text.start + 1,
                        len: token.text.len - 2,
                    },
                    ..Ast::EMPTY
                })?,
                _ => return Err(Error::Syntax),
            };
            self.advance()?;
        }
        loop {
            if self.eat(".")? {
                if self.token.kind != 1 {
                    return Err(Error::Syntax);
                }
                let text = self.token.text;
                self.advance()?;
                left = self.add(Ast {
                    kind: MEMBER,
                    text,
                    a: left,
                    ..Ast::EMPTY
                })?;
                continue;
            }
            if self.eat("(")? {
                let mut first = NONE;
                let mut last = NONE;
                let mut count = 0;
                if self.value() != ")" {
                    loop {
                        let id = self.expression(1)?;
                        if first == NONE {
                            first = id;
                        } else {
                            self.ast[last as usize].next = id;
                        }
                        last = id;
                        count += 1;
                        if count > 8 {
                            return Err(Error::Unsupported);
                        }
                        if !self.eat(",")? {
                            break;
                        }
                    }
                }
                self.expect(")")?;
                left = self.add(Ast {
                    kind: CALL,
                    a: left,
                    b: first,
                    ..Ast::EMPTY
                })?;
                continue;
            }
            if matches!(self.value(), "++" | "--") {
                let text = self.token.text;
                self.advance()?;
                left = self.add(Ast {
                    kind: POST,
                    a: left,
                    text,
                    ..Ast::EMPTY
                })?;
                continue;
            }
            let precedence = match self.value() {
                "=" | "+=" | "-=" => 1,
                "||" => 2,
                "&&" => 3,
                "==" | "!=" | "===" | "!==" => 4,
                "<" | ">" | "<=" | ">=" => 5,
                "+" | "-" => 6,
                "*" | "/" | "%" => 7,
                _ => 0,
            };
            if precedence < minimum || precedence == 0 {
                break;
            }
            let text = self.token.text;
            self.advance()?;
            let right = self.expression(if precedence == 1 {
                precedence
            } else {
                precedence + 1
            })?;
            left = self.add(Ast {
                kind: if precedence == 1 { ASSIGN } else { BINARY },
                text,
                a: left,
                b: right,
                ..Ast::EMPTY
            })?;
        }
        Ok(left)
    }
}

pub struct Vm<'a> {
    ast: &'a mut [Ast],
    bindings: &'a mut [Binding],
    count: usize,
    bound: usize,
    scope: u16,
    scopes: [u16; 128],
    scope_count: usize,
    function_scopes: [bool; 128],
    operations: usize,
    depth: usize,
}
impl<'a> Vm<'a> {
    pub fn new(ast: &'a mut [Ast], bindings: &'a mut [Binding]) -> Self {
        let mut function_scopes = [false; 128];
        function_scopes[0] = true;
        Self {
            ast,
            bindings,
            count: 0,
            bound: 0,
            scope: 0,
            scopes: [NONE; 128],
            scope_count: 1,
            function_scopes,
            operations: OPS,
            depth: 0,
        }
    }
    pub fn reset(&mut self) {
        self.count = 0;
        self.bound = 0;
        self.scope = 0;
        self.scope_count = 1;
        self.scopes.fill(NONE);
        self.operations = OPS;
        self.depth = 0;
        self.function_scopes.fill(false);
        self.function_scopes[0] = true;
    }
    fn tick(&mut self) -> Result<(), Error> {
        if self.operations == 0 {
            return Err(Error::Operations);
        }
        self.operations -= 1;
        Ok(())
    }
    fn new_scope(&mut self, parent: u16, function: bool) -> Result<u16, Error> {
        if self.scope_count == self.scopes.len() {
            return Err(Error::Scopes);
        }
        let id = self.scope_count as u16;
        self.scopes[self.scope_count] = parent;
        self.function_scopes[self.scope_count] = function;
        self.scope_count += 1;
        Ok(id)
    }
    pub fn run(&mut self, e: &mut Engine<'_>, source: Span) -> Result<(), Error> {
        self.operations = OPS;
        self.depth = 0;
        let count = self.count;
        let mut p = Parser {
            source: e.text(source),
            base: source.start,
            at: 0,
            token: Token {
                kind: 0,
                text: source,
            },
            ast: self.ast,
            count: &mut self.count,
            depth: 0,
        };
        p.advance()?;
        let parsed = p.statements(false);
        let first = match parsed {
            Ok(first) => first,
            Err(err) => {
                self.count = count;
                return Err(err);
            }
        };
        if self.statements(e, first)?.is_some() {
            return Err(Error::Syntax);
        }
        Ok(())
    }
    pub fn callback(&mut self, e: &mut Engine<'_>, function: u16, node: u16) -> Result<(), Error> {
        self.operations = OPS;
        self.depth = 0;
        let binding = self
            .bindings
            .get(function as usize)
            .ok_or(Error::Reference)?
            .value;
        self.call(e, binding, &[Value::Dom(node)])?;
        Ok(())
    }
    fn bind(
        &mut self,
        e: &Engine<'_>,
        name: Span,
        value: Value,
        constant: bool,
    ) -> Result<(), Error> {
        if self.bound == self.bindings.len() {
            return Err(Error::Bindings);
        }
        if self.bindings[..self.bound]
            .iter()
            .any(|b| b.scope == self.scope && e.text(b.name) == e.text(name))
        {
            return Err(Error::Reference);
        }
        self.bindings[self.bound] = Binding {
            name,
            value,
            scope: self.scope,
            constant,
        };
        self.bound += 1;
        Ok(())
    }
    fn lookup(&self, e: &Engine<'_>, name: Span) -> Option<usize> {
        let mut scope = self.scope;
        for _ in 0..self.scope_count {
            if let Some(i) = self.bindings[..self.bound]
                .iter()
                .rposition(|b| b.scope == scope && e.text(b.name) == e.text(name))
            {
                return Some(i);
            }
            if scope == 0 {
                break;
            }
            scope = self.scopes[scope as usize];
        }
        None
    }
    fn statements(&mut self, e: &mut Engine<'_>, mut id: u16) -> Result<Option<Value>, Error> {
        while id != NONE {
            if let Some(value) = self.statement(e, id)? {
                return Ok(Some(value));
            }
            id = self.ast[id as usize].next;
        }
        Ok(None)
    }
    fn statement(&mut self, e: &mut Engine<'_>, id: u16) -> Result<Option<Value>, Error> {
        self.tick()?;
        self.depth += 1;
        if self.depth > 32 {
            self.depth -= 1;
            return Err(Error::Recursion);
        }
        let result = self.statement_inner(e, id);
        self.depth -= 1;
        result
    }
    fn statement_inner(&mut self, e: &mut Engine<'_>, id: u16) -> Result<Option<Value>, Error> {
        let n = self.ast[id as usize];
        match n.kind {
            BLOCK => {
                let previous = self.scope;
                let mut child = n.a;
                let mut lexical = false;
                while child != NONE {
                    let node = self.ast[child as usize];
                    if node.kind == DECL && node.c == 1 {
                        lexical = true;
                        break;
                    }
                    child = node.next;
                }
                if lexical {
                    self.scope = self.new_scope(previous, false)?;
                }
                let result = self.statements(e, n.a);
                self.scope = previous;
                result
            }
            DECL => {
                let value = if n.a == NONE {
                    Value::Undefined
                } else {
                    self.eval(e, n.a)?
                };
                let previous = self.scope;
                if n.c == 0 {
                    while !self.function_scopes[self.scope as usize] {
                        self.scope = self.scopes[self.scope as usize];
                    }
                    if let Some(i) = self
                        .lookup(e, n.text)
                        .filter(|&i| self.bindings[i].scope == self.scope)
                    {
                        if n.a != NONE {
                            self.bindings[i].value = value;
                        }
                        self.scope = previous;
                        return Ok(None);
                    }
                }
                let result = self.bind(e, n.text, value, n.number != 0);
                self.scope = previous;
                result?;
                Ok(None)
            }
            EXPR => {
                self.eval(e, n.a)?;
                Ok(None)
            }
            RETURN => Ok(Some(if n.a == NONE {
                Value::Undefined
            } else {
                self.eval(e, n.a)?
            })),
            IF => {
                if self.eval(e, n.a)?.truth() {
                    self.statement(e, n.b)
                } else if n.c != NONE {
                    self.statement(e, n.c)
                } else {
                    Ok(None)
                }
            }
            WHILE => {
                while self.eval(e, n.a)?.truth() {
                    if let Some(v) = self.statement(e, n.b)? {
                        return Ok(Some(v));
                    }
                }
                Ok(None)
            }
            FOR => {
                let previous = self.scope;
                self.scope = self.new_scope(previous, false)?;
                let result = (|| {
                    if n.a != NONE {
                        self.statement(e, n.a)?;
                    }
                    while n.b == NONE || self.eval(e, n.b)?.truth() {
                        self.tick()?;
                        if let Some(v) = self.statement(e, n.d)? {
                            return Ok(Some(v));
                        }
                        if n.c != NONE {
                            self.eval(e, n.c)?;
                        }
                    }
                    Ok(None)
                })();
                self.scope = previous;
                result
            }
            _ => Err(Error::Syntax),
        }
    }
    fn eval(&mut self, e: &mut Engine<'_>, id: u16) -> Result<Value, Error> {
        self.tick()?;
        self.depth += 1;
        if self.depth > 32 {
            self.depth -= 1;
            return Err(Error::Recursion);
        }
        let result = self.eval_inner(e, id);
        self.depth -= 1;
        result
    }
    #[inline(never)]
    fn literal(&self, e: &mut Engine<'_>, text: Span) -> Result<Value, Error> {
        // Keep string scratch out of every recursive evaluation frame on the 64 KiB stack.
        let mut bytes = [0u8; 1024];
        let mut out = 0;
        let mut escape = false;
        for b in e.text(text).bytes() {
            if out == bytes.len() {
                return Err(Error::String);
            }
            if escape {
                bytes[out] = match b {
                    b'n' => b'\n',
                    b't' => b'\t',
                    b'r' => b'\r',
                    b'\\' | b'\'' | b'"' => b,
                    _ => return Err(Error::Unsupported),
                };
                escape = false;
                out += 1;
            } else if b == b'\\' {
                escape = true;
            } else {
                bytes[out] = b;
                out += 1;
            }
        }
        Ok(Value::String(
            e.store(&bytes[..out]).map_err(|_| Error::String)?,
        ))
    }
    #[inline(never)]
    fn eval_inner(&mut self, e: &mut Engine<'_>, id: u16) -> Result<Value, Error> {
        let n = self.ast[id as usize];
        match n.kind {
            NUM => Ok(Value::Number(n.number)),
            STR => self.literal(e, n.text),
            ID => match e.text(n.text) {
                "true" => Ok(Value::Bool(true)),
                "false" => Ok(Value::Bool(false)),
                "null" => Ok(Value::Null),
                "undefined" => Ok(Value::Undefined),
                "document" => Ok(Value::Document),
                _ => self
                    .lookup(e, n.text)
                    .map(|i| self.bindings[i].value)
                    .ok_or(Error::Reference),
            },
            FUNCTION => Ok(Value::Function(id, self.scope)),
            MEMBER => {
                let base = self.eval(e, n.a)?;
                self.member(e, base, n.text)
            }
            CALL => {
                let function = self.eval(e, n.a)?;
                let mut args = [Value::Undefined; 8];
                let mut count = 0;
                let mut arg = n.b;
                while arg != NONE {
                    args[count] = self.eval(e, arg)?;
                    count += 1;
                    arg = self.ast[arg as usize].next;
                }
                self.call(e, function, &args[..count])
            }
            UNARY => {
                let v = self.eval(e, n.a)?;
                match e.text(n.text) {
                    "!" => Ok(Value::Bool(!v.truth())),
                    "+" => match v {
                        Value::Number(_) => Ok(v),
                        _ => Err(Error::Type),
                    },
                    "-" => match v {
                        Value::Number(v) => {
                            v.checked_neg().map(Value::Number).ok_or(Error::Arithmetic)
                        }
                        _ => Err(Error::Type),
                    },
                    _ => Err(Error::Unsupported),
                }
            }
            BINARY => {
                let a = self.eval(e, n.a)?;
                if e.text(n.text) == "&&" && !a.truth() || e.text(n.text) == "||" && a.truth() {
                    return Ok(a);
                }
                let b = self.eval(e, n.b)?;
                self.binary(e, n.text, a, b)
            }
            ASSIGN => {
                let mut v = self.eval(e, n.b)?;
                if e.text(n.text) != "=" {
                    let old = self.eval(e, n.a)?;
                    v = self.binary(e, Span { len: 1, ..n.text }, old, v)?;
                }
                self.assign(e, n.a, v)?;
                Ok(v)
            }
            POST => {
                let old = self.eval(e, n.a)?;
                if let Value::Number(v) = old {
                    let v = if e.text(n.text) == "++" {
                        v.checked_add(1)
                    } else {
                        v.checked_sub(1)
                    }
                    .ok_or(Error::Arithmetic)?;
                    self.assign(e, n.a, Value::Number(v))?;
                    Ok(old)
                } else {
                    Err(Error::Type)
                }
            }
            _ => Err(Error::Syntax),
        }
    }
    #[inline(never)]
    fn binary(&mut self, e: &mut Engine<'_>, op: Span, a: Value, b: Value) -> Result<Value, Error> {
        let text = e.text(op);
        if text == "==" || text == "!=" {
            return Err(Error::Unsupported);
        }
        if matches!(text, "==" | "===" | "!=" | "!==") {
            let equal = match (a, b) {
                (Value::String(a), Value::String(b)) => e.text(a) == e.text(b),
                _ => a == b,
            };
            return Ok(Value::Bool(if text.starts_with('!') {
                !equal
            } else {
                equal
            }));
        }
        if text == "&&" || text == "||" {
            return Ok(b);
        }
        if text == "+" && (matches!(a, Value::String(_)) || matches!(b, Value::String(_))) {
            let a = self.string(e, a)?;
            let b = self.string(e, b)?;
            if a.len + b.len > 1024 {
                return Err(Error::String);
            }
            let mut bytes = [0u8; 1024];
            bytes[..a.len as usize].copy_from_slice(e.text(a).as_bytes());
            bytes[a.len as usize..(a.len + b.len) as usize].copy_from_slice(e.text(b).as_bytes());
            return Ok(Value::String(
                e.store(&bytes[..(a.len + b.len) as usize])
                    .map_err(|_| Error::String)?,
            ));
        }
        if let (Value::Number(a), Value::Number(b)) = (a, b) {
            match text {
                "+" => a.checked_add(b).map(Value::Number).ok_or(Error::Arithmetic),
                "-" => a.checked_sub(b).map(Value::Number).ok_or(Error::Arithmetic),
                "*" => a.checked_mul(b).map(Value::Number).ok_or(Error::Arithmetic),
                "/" => {
                    if a.checked_rem(b) == Some(0) {
                        a.checked_div(b).map(Value::Number).ok_or(Error::Arithmetic)
                    } else {
                        Err(Error::Arithmetic)
                    }
                }
                "%" => a.checked_rem(b).map(Value::Number).ok_or(Error::Arithmetic),
                "<" => Ok(Value::Bool(a < b)),
                ">" => Ok(Value::Bool(a > b)),
                "<=" => Ok(Value::Bool(a <= b)),
                ">=" => Ok(Value::Bool(a >= b)),
                _ => Err(Error::Unsupported),
            }
        } else {
            Err(Error::Type)
        }
    }
    fn string(&self, e: &mut Engine<'_>, v: Value) -> Result<Span, Error> {
        use core::fmt::Write;
        struct Text {
            bytes: [u8; 32],
            len: usize,
        }
        impl core::fmt::Write for Text {
            fn write_str(&mut self, s: &str) -> core::fmt::Result {
                if self.len + s.len() > self.bytes.len() {
                    return Err(core::fmt::Error);
                }
                self.bytes[self.len..self.len + s.len()].copy_from_slice(s.as_bytes());
                self.len += s.len();
                Ok(())
            }
        }
        if let Value::String(s) = v {
            return Ok(s);
        }
        let mut text = Text {
            bytes: [0; 32],
            len: 0,
        };
        match v {
            Value::Number(n) => write!(text, "{}", n).map_err(|_| Error::String)?,
            Value::Bool(b) => text
                .write_str(if b { "true" } else { "false" })
                .map_err(|_| Error::String)?,
            Value::Null => text.write_str("null").map_err(|_| Error::String)?,
            Value::Undefined => text.write_str("undefined").map_err(|_| Error::String)?,
            _ => return Err(Error::Type),
        }
        e.store(&text.bytes[..text.len]).map_err(|_| Error::String)
    }
    #[inline(never)]
    fn member(&self, e: &mut Engine<'_>, base: Value, name: Span) -> Result<Value, Error> {
        let key = e.text(name);
        match base {
            Value::Document => match key {
                "getElementById" => Ok(Value::Builtin(1, 0)),
                "querySelector" => Ok(Value::Builtin(2, 0)),
                "createElement" => Ok(Value::Builtin(3, 0)),
                "body" => Ok(Value::Dom(0)),
                _ => Err(Error::Unsupported),
            },
            Value::Dom(id) => {
                let n = e.nodes[id as usize];
                match key {
                    "style" => Ok(Value::Style(id)),
                    "id" => Ok(Value::String(n.id)),
                    "className" => Ok(Value::String(n.class)),
                    "tagName" => Ok(Value::String(n.tag)),
                    "appendChild" => Ok(Value::Builtin(4, id)),
                    "addEventListener" => Ok(Value::Builtin(5, id)),
                    "textContent" => {
                        let mut bytes = [0u8; 1024];
                        let mut len = 0;
                        let mut current = e.nodes[id as usize].first;
                        let mut pending = [NONE; 32];
                        let mut depth = 0;
                        while current != NONE {
                            let node = e.nodes[current as usize];
                            if node.tag.len == 0 {
                                let s = e.text(node.text).as_bytes();
                                if len + s.len() > bytes.len() {
                                    return Err(Error::String);
                                }
                                bytes[len..len + s.len()].copy_from_slice(s);
                                len += s.len();
                            }
                            if node.first != NONE {
                                if depth == pending.len() {
                                    return Err(Error::Recursion);
                                }
                                pending[depth] = node.next;
                                depth += 1;
                                current = node.first;
                            } else {
                                current = node.next;
                                while current == NONE && depth > 0 {
                                    depth -= 1;
                                    current = pending[depth];
                                }
                            }
                        }
                        Ok(Value::String(
                            e.store(&bytes[..len]).map_err(|_| Error::String)?,
                        ))
                    }
                    _ => Err(Error::Unsupported),
                }
            }
            Value::String(s) if key == "length" => Ok(Value::Number(s.len as i32)),
            _ => Err(Error::Type),
        }
    }
    #[inline(never)]
    fn assign(&mut self, e: &mut Engine<'_>, id: u16, value: Value) -> Result<(), Error> {
        let n = self.ast[id as usize];
        if n.kind == ID {
            let i = self.lookup(e, n.text).ok_or(Error::Reference)?;
            if self.bindings[i].constant {
                return Err(Error::Type);
            }
            self.bindings[i].value = value;
            return Ok(());
        }
        if n.kind != MEMBER {
            return Err(Error::Type);
        }
        let base = self.eval(e, n.a)?;
        if let Value::Style(id) = base {
            let key = match e.text(n.text) {
                "backgroundColor" => "background-color",
                "fontSize" => "font-size",
                "borderColor" => "border-color",
                "borderWidth" => "border-width",
                "marginTop" => "margin-top",
                "marginLeft" => "margin-left",
                "paddingTop" => "padding-top",
                "paddingLeft" => "padding-left",
                "color" => "color",
                "background" => "background",
                "width" => "width",
                "height" => "height",
                "margin" => "margin",
                "padding" => "padding",
                "border" => "border",
                "display" => "display",
                _ => return Err(Error::Unsupported),
            };
            let span = self.string(e, value)?;
            if span.len > 1024 {
                return Err(Error::String);
            }
            let mut bytes = [0u8; 1024];
            bytes[..span.len as usize].copy_from_slice(e.text(span).as_bytes());
            e.set_style(
                id,
                key,
                core::str::from_utf8(&bytes[..span.len as usize]).map_err(|_| Error::String)?,
            )
            .map_err(|_| Error::Dom)?;
            return Ok(());
        }
        if let Value::Dom(id) = base {
            match e.text(n.text) {
                "textContent" => {
                    let s = self.string(e, value)?;
                    e.set_text(id, s).map_err(|_| Error::Dom)
                }
                "id" => {
                    let s = self.string(e, value)?;
                    e.nodes[id as usize].id = s;
                    Ok(())
                }
                "className" => {
                    let s = self.string(e, value)?;
                    e.nodes[id as usize].class = s;
                    Ok(())
                }
                "onclick" => self.register(e, id, value),
                _ => Err(Error::Unsupported),
            }
        } else {
            Err(Error::Type)
        }
    }
    fn register(&mut self, e: &mut Engine<'_>, id: u16, value: Value) -> Result<(), Error> {
        if !matches!(value, Value::Function(..)) {
            return Err(Error::Type);
        }
        if self.bound == self.bindings.len() {
            return Err(Error::Bindings);
        }
        e.nodes[id as usize].callback = self.bound as u16;
        self.bindings[self.bound] = Binding {
            value,
            ..Binding::EMPTY
        };
        self.bound += 1;
        Ok(())
    }
    fn call(&mut self, e: &mut Engine<'_>, value: Value, args: &[Value]) -> Result<Value, Error> {
        self.tick()?;
        match value {
            Value::Function(id, env) => {
                let previous = self.scope;
                self.scope = self.new_scope(env, true)?;
                let result = (|| {
                    let n = self.ast[id as usize];
                    let mut param = n.a;
                    let mut i = 0;
                    while param != NONE {
                        self.bind(
                            e,
                            self.ast[param as usize].text,
                            args.get(i).copied().unwrap_or(Value::Undefined),
                            false,
                        )?;
                        param = self.ast[param as usize].next;
                        i += 1;
                    }
                    Ok(self.statements(e, n.b)?.unwrap_or(Value::Undefined))
                })();
                self.scope = previous;
                result
            }
            Value::Builtin(method, node) => match method {
                1 | 2 | 3 => {
                    if args.len() != 1 {
                        return Err(Error::Type);
                    }
                    let Value::String(s) = args[0] else {
                        return Err(Error::Type);
                    };
                    if method == 1 {
                        return Ok(e.find_id(e.text(s)).map(Value::Dom).unwrap_or(Value::Null));
                    }
                    if method == 2 {
                        return Ok((0..e.count)
                            .find(|&i| {
                                e.connected(i as u16) && e.selector(i as u16, e.text(s)).is_some()
                            })
                            .map(|i| Value::Dom(i as u16))
                            .unwrap_or(Value::Null));
                    }
                    if s.len == 0 || !e.text(s).bytes().all(|b| b.is_ascii_alphanumeric()) {
                        return Err(Error::Dom);
                    }
                    e.element(s).map(Value::Dom).map_err(|_| Error::Dom)
                }
                4 => {
                    if let [Value::Dom(child)] = args {
                        e.append(node, *child).map_err(|_| Error::Dom)?;
                        Ok(Value::Dom(*child))
                    } else {
                        Err(Error::Type)
                    }
                }
                5 => {
                    if let [Value::String(name), callback] = args {
                        if e.text(*name) != "click" {
                            return Err(Error::Unsupported);
                        }
                        self.register(e, node, *callback)?;
                        Ok(Value::Undefined)
                    } else {
                        Err(Error::Type)
                    }
                }
                _ => Err(Error::Unsupported),
            },
            _ => Err(Error::Type),
        }
    }
}
