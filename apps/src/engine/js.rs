//! A source-parsed, bounded integer JavaScript/DOM subset, not a pattern evaluator.
use super::media::{MediaAction, MediaActionKind, MediaEvent, MediaSnapshot, ACTIONS};
use super::{Engine, Span, NONE};
mod dom;
mod modules;
pub use modules::MODULES;

pub const ASTS: usize = 2048;
pub const BINDINGS: usize = 128;
pub const OBJECTS: usize = 64;
pub const PROPERTIES: usize = 256;
pub const TIMERS: usize = 16;
pub const LISTENERS: usize = 32;
pub const EVENTS: usize = 32;
const OPS: usize = 20000;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ScriptKind {
    Classic,
    Module,
    Data,
}
impl ScriptKind {
    pub fn from_type(value: &[u8]) -> Self {
        let value = value.trim_ascii();
        if value.eq_ignore_ascii_case(b"module") {
            Self::Module
        } else if value.is_empty() || javascript_mime(value) {
            Self::Classic
        } else {
            Self::Data
        }
    }
    pub fn from_language(value: &[u8]) -> Self {
        if value.is_empty()
            || [
                b"javascript".as_slice(),
                b"javascript1.0",
                b"javascript1.1",
                b"javascript1.2",
                b"javascript1.3",
                b"javascript1.4",
                b"javascript1.5",
                b"jscript",
                b"livescript",
                b"ecmascript",
                b"x-ecmascript",
                b"x-javascript",
            ]
            .iter()
            .any(|mime| value.eq_ignore_ascii_case(mime))
        {
            Self::Classic
        } else {
            Self::Data
        }
    }
}
pub fn javascript_mime(value: &[u8]) -> bool {
    [
        b"application/ecmascript".as_slice(),
        b"application/javascript",
        b"application/x-ecmascript",
        b"application/x-javascript",
        b"text/ecmascript",
        b"text/javascript",
        b"text/javascript1.0",
        b"text/javascript1.1",
        b"text/javascript1.2",
        b"text/javascript1.3",
        b"text/javascript1.4",
        b"text/javascript1.5",
        b"text/jscript",
        b"text/livescript",
        b"text/x-ecmascript",
        b"text/x-javascript",
    ]
    .iter()
    .any(|mime| value.eq_ignore_ascii_case(mime))
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Script {
    pub kind: ScriptKind,
    pub external: bool,
    pub asynchronous: bool,
    pub deferred: bool,
    pub nomodule: bool,
}
impl Script {
    pub const EMPTY: Self = Self {
        kind: ScriptKind::Classic,
        external: false,
        asynchronous: false,
        deferred: false,
        nomodule: false,
    };
    pub fn deferred_classic(self) -> bool {
        self.kind == ScriptKind::Classic && self.external && self.deferred && !self.asynchronous
    }
    pub fn supported(self) -> Result<(), Error> {
        if self.kind == ScriptKind::Module
            || (self.kind == ScriptKind::Classic && self.external && self.asynchronous)
        {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
}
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
    Objects,
    Properties,
    Timers,
    Listeners,
    Events,
    Media,
    Gesture,
    Modules,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Diagnostic {
    pub error: Error,
    pub offset: u32,
    pub ast_nodes: usize,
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
            Self::Objects => "object budget exceeded",
            Self::Properties => "property budget exceeded",
            Self::Timers => "timer budget exceeded",
            Self::Listeners => "listener budget exceeded",
            Self::Events => "event queue budget exceeded",
            Self::Media => "media action/state limit",
            Self::Gesture => "media play requires user gesture",
            Self::Modules => "module graph budget exceeded",
        })
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    Undefined,
    Null,
    Bool(bool),
    Number(i32),
    Decimal(f64),
    String(Span),
    Dom(u16),
    Document,
    Style(u16),
    Function(u16, u16, u32),
    Builtin(u8, u16),
    Object(u16),
    NodeList(u16),
    ClassList(u16),
    Event(u16, Span, u32),
    MediaError(u8),
}
impl Value {
    fn truth(self) -> bool {
        !matches!(
            self,
            Self::Undefined | Self::Null | Self::Bool(false) | Self::Number(0)
        ) && !matches!(self, Self::String(Span { len: 0, .. }))
            && !matches!(self, Self::Decimal(n) if n == 0.0)
    }
}
#[derive(Clone, Copy)]
enum Reference {
    Binding(usize),
    Member(Value, Value),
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
    alias: u16,
    initialized: bool,
}
impl Binding {
    pub const EMPTY: Self = Self {
        name: Span { start: 0, len: 0 },
        value: Value::Undefined,
        scope: 0,
        constant: false,
        alias: NONE,
        initialized: true,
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
const OBJECT: u8 = 18;
const ARRAY: u8 = 19;
const PROPERTY: u8 = 20;
const INDEX: u8 = 21;
const IMPORT: u8 = 22;
const EXPORT: u8 = 23;
const MODULE_NAME: u8 = 24;

#[derive(Clone, Copy)]
pub struct Object {
    array: bool,
    length: u16,
}
impl Object {
    pub const EMPTY: Self = Self {
        array: false,
        length: 0,
    };
}
#[derive(Clone, Copy)]
pub struct Property {
    owner: u16,
    key: Value,
    value: Value,
}
impl Property {
    pub const EMPTY: Self = Self {
        owner: NONE,
        key: Value::Undefined,
        value: Value::Undefined,
    };
}
#[derive(Clone, Copy)]
pub struct Timer {
    id: u32,
    due: u32,
    callback: Value,
    animation: bool,
}
impl Timer {
    pub const EMPTY: Self = Self {
        id: 0,
        due: 0,
        callback: Value::Undefined,
        animation: false,
    };
}
#[derive(Clone, Copy)]
pub struct Listener {
    node: u16,
    name: Span,
    callback: Value,
    identity: u32,
}
impl Listener {
    pub const EMPTY: Self = Self {
        node: NONE,
        name: Span { start: 0, len: 0 },
        callback: Value::Undefined,
        identity: 0,
    };
}
/// Caller-owned arenas, never copied onto the native 64 KiB call stack.
pub struct Storage<'a> {
    objects: &'a mut [Object],
    properties: &'a mut [Property],
    timers: &'a mut [Timer],
    listeners: &'a mut [Listener],
    events: &'a mut [(u16, Span)],
    actions: &'a mut [MediaAction],
}
impl<'a> Storage<'a> {
    pub fn new(
        objects: &'a mut [Object],
        properties: &'a mut [Property],
        timers: &'a mut [Timer],
        listeners: &'a mut [Listener],
        events: &'a mut [(u16, Span)],
        actions: &'a mut [MediaAction],
    ) -> Result<Self, Error> {
        if objects.len() != OBJECTS
            || properties.len() != PROPERTIES
            || timers.len() != TIMERS
            || listeners.len() != LISTENERS
            || events.len() != EVENTS
            || actions.len() != ACTIONS
        {
            return Err(Error::Bindings);
        }
        objects.fill(Object::EMPTY);
        properties.fill(Property::EMPTY);
        timers.fill(Timer::EMPTY);
        listeners.fill(Listener::EMPTY);
        events.fill((NONE, Span::default()));
        actions.fill(MediaAction::EMPTY);
        Ok(Self {
            objects,
            properties,
            timers,
            listeners,
            events,
            actions,
        })
    }
}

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
    module: bool,
    functions: usize,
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
                if b.get(self.at) == Some(&b'.')
                    && b.get(self.at + 1).is_some_and(u8::is_ascii_digit)
                {
                    self.at += 1;
                    while self.at < b.len() && b[self.at].is_ascii_digit() {
                        self.at += 1;
                    }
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
                            | b"=>"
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
        if self.module && matches!(self.value(), "import" | "export") {
            if self.depth != 1 {
                return Err(Error::Syntax);
            }
            return self.module_statement();
        }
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
            if self.module && self.value() == "var" {
                return Err(Error::Unsupported);
            }
            let constant = self.value() == "const";
            let lexical = self.value() != "var";
            self.advance()?;
            if self.token.kind != 1 {
                return Err(Error::Syntax);
            }
            let text = self.token.text;
            if self.module {
                self.check_module_binding(text)?;
            }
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
            if self.module {
                self.check_module_binding(name)?;
            }
            self.advance()?;
            let a = self.function()?;
            return self.add(Ast {
                kind: DECL,
                text: name,
                a,
                c: 1,
                d: 1,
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
        let return_end = self.token.text.start + self.token.text.len;
        if self.eat("return")? {
            if self.module && self.functions == 0 {
                return Err(Error::Syntax);
            }
            let newline = self.source
                [(return_end - self.base) as usize..(self.token.text.start - self.base) as usize]
                .contains(['\n', '\r', '\u{2028}', '\u{2029}']);
            let a = if newline || matches!(self.value(), ";" | "}" | "") {
                NONE
            } else {
                self.expression(1)?
            };
            if !newline {
                self.terminator()?;
            }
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
                if self.module {
                    self.check_module_parameter(first, self.token.text)?;
                    self.check_module_binding(self.token.text)?;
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
        self.functions += 1;
        let result = self.statements(true);
        self.functions -= 1;
        let b = result?;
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
        if self.arrow_head()? {
            if minimum != 1 {
                return Err(Error::Syntax);
            }
            return self.arrow();
        }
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
        } else if self.value() == "{" || self.value() == "[" {
            let array = self.eat("[")?;
            if !array {
                self.expect("{")?;
            }
            let close = if array { "]" } else { "}" };
            let mut first = NONE;
            let mut last = NONE;
            while self.value() != close {
                let id = if array {
                    self.expression(1)?
                } else {
                    if self.token.kind != 1 && self.token.kind != 3 {
                        return Err(Error::Syntax);
                    }
                    let key = self.token;
                    self.advance()?;
                    self.expect(":")?;
                    let a = self.expression(1)?;
                    self.add(Ast {
                        kind: PROPERTY,
                        text: if key.kind == 3 {
                            Span {
                                start: key.text.start + 1,
                                len: key.text.len - 2,
                            }
                        } else {
                            key.text
                        },
                        a,
                        ..Ast::EMPTY
                    })?
                };
                if first == NONE {
                    first = id;
                } else {
                    self.ast[last as usize].next = id;
                }
                last = id;
                if !self.eat(",")? {
                    break;
                }
            }
            self.expect(close)?;
            left = self.add(Ast {
                kind: if array { ARRAY } else { OBJECT },
                a: first,
                ..Ast::EMPTY
            })?;
        } else {
            left = match token.kind {
                1 => self.add(Ast {
                    kind: ID,
                    text: token.text,
                    ..Ast::EMPTY
                })?,
                2 => self.add(Ast {
                    kind: NUM,
                    number: if self.value().contains('.') {
                        0
                    } else {
                        self.value().parse().map_err(|_| Error::Arithmetic)?
                    },
                    text: token.text,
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
            if self.eat("[")? {
                let b = self.expression(1)?;
                self.expect("]")?;
                left = self.add(Ast {
                    kind: INDEX,
                    a: left,
                    b,
                    ..Ast::EMPTY
                })?;
                continue;
            }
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
    fn arrow_head(&mut self) -> Result<bool, Error> {
        if self.token.kind != 1 && self.value() != "(" {
            return Ok(false);
        }
        let at = self.at;
        let token = self.token;
        let result = (|| {
            if self.value() == "(" {
                self.advance()?;
                while self.token.kind == 1 && self.value() != "function" {
                    self.advance()?;
                    if !self.eat(",")? {
                        break;
                    }
                }
                if self.value() == ")" {
                    self.advance()?;
                    return Ok(self.value() == "=>");
                }
                // Only unsupported parameter patterns need balanced lookahead.
                // Grouped calls/functions must be parsed normally, not lexed in full here.
                if !matches!(self.value(), "=" | "{" | "[" | "." | ",") {
                    return Ok(false);
                }
                let mut depth = 1;
                while depth != 0 {
                    if self.token.kind == 0 {
                        return Ok(false);
                    }
                    match self.value() {
                        "(" => {
                            depth += 1;
                            if depth > 32 {
                                return Err(Error::Recursion);
                            }
                        }
                        ")" => depth -= 1,
                        _ => {}
                    }
                    self.advance()?;
                }
            } else {
                self.advance()?;
            }
            Ok(self.value() == "=>")
        })();
        if result.is_ok() {
            self.at = at;
            self.token = token;
        }
        result
    }
    #[inline(never)]
    fn arrow(&mut self) -> Result<u16, Error> {
        let parenthesized = self.eat("(")?;
        let mut first = NONE;
        let mut last = NONE;
        let mut parameter_end = self.token.text.start;
        if !parenthesized || self.value() != ")" {
            loop {
                if self.token.kind != 1 {
                    return Err(Error::Unsupported);
                }
                self.check_module_binding(self.token.text)?;
                self.check_module_parameter(first, self.token.text)?;
                parameter_end = self.token.text.start + self.token.text.len;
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
                if !parenthesized || !self.eat(",")? || self.value() == ")" {
                    break;
                }
            }
        }
        if parenthesized {
            if self.value() != ")" {
                return Err(Error::Unsupported);
            }
            parameter_end = self.token.text.start + self.token.text.len;
            self.advance()?;
        }
        let gap = &self.source
            [(parameter_end - self.base) as usize..(self.token.text.start - self.base) as usize];
        if gap.contains(['\n', '\r', '\u{2028}', '\u{2029}']) {
            return Err(Error::Syntax);
        }
        self.expect("=>")?;
        let start = *self.count;
        self.functions += 1;
        let result = if self.eat("{")? {
            self.statements(true)
        } else {
            self.expression(1).and_then(|a| {
                self.add(Ast {
                    kind: RETURN,
                    a,
                    ..Ast::EMPTY
                })
            })
        };
        self.functions -= 1;
        let b = result?;
        for node in &self.ast[start..*self.count] {
            if node.kind == ID {
                let name = &self.source[(node.text.start - self.base) as usize
                    ..(node.text.start + node.text.len - self.base) as usize];
                if matches!(name, "this" | "arguments" | "super" | "await" | "yield") {
                    return Err(Error::Unsupported);
                }
            }
        }
        self.add(Ast {
            kind: FUNCTION,
            a: first,
            b,
            ..Ast::EMPTY
        })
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
    objects: &'a mut [Object],
    object_count: usize,
    properties: &'a mut [Property],
    timers: &'a mut [Timer],
    next_timer: u32,
    now: u32,
    listeners: &'a mut [Listener],
    events: &'a mut [(u16, Span)],
    event_count: usize,
    event_names: [Span; 7],
    actions: &'a mut [MediaAction],
    action_count: usize,
    media: MediaSnapshot,
    source: Span,
    generation: u32,
    gesture: bool,
    next_function: u32,
    requested_volume: u16,
    requested_muted: bool,
    modules: [modules::Module; MODULES],
    module_count: usize,
    dispatches: [dom::Dispatch; EVENTS],
    next_event: u32,
    next_listener: u32,
}
impl<'a> Vm<'a> {
    pub fn new(ast: &'a mut [Ast], bindings: &'a mut [Binding], storage: Storage<'a>) -> Self {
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
            objects: storage.objects,
            object_count: 0,
            properties: storage.properties,
            timers: storage.timers,
            next_timer: 1,
            now: 0,
            listeners: storage.listeners,
            events: storage.events,
            event_count: 0,
            event_names: [Span::default(); 7],
            actions: storage.actions,
            action_count: 0,
            media: MediaSnapshot::EMPTY,
            source: Span::default(),
            generation: 1,
            gesture: false,
            next_function: 1,
            requested_volume: 1000,
            requested_muted: false,
            modules: [modules::Module::EMPTY; MODULES],
            module_count: 0,
            dispatches: [dom::Dispatch::EMPTY; EVENTS],
            next_event: 1,
            next_listener: 1,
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
        self.object_count = 0;
        self.properties.fill(Property::EMPTY);
        self.timers.fill(Timer::EMPTY);
        self.listeners.fill(Listener::EMPTY);
        self.event_count = 0;
        self.event_names.fill(Span::default());
        self.action_count = 0;
        self.media = MediaSnapshot::EMPTY;
        self.source = Span::default();
        self.generation = self.generation.wrapping_add(1);
        self.gesture = false;
        self.next_function = 1;
        self.requested_volume = 1000;
        self.requested_muted = false;
        self.modules.fill(modules::Module::EMPTY);
        self.module_count = 0;
        self.dispatches.fill(dom::Dispatch::EMPTY);
        self.next_event = 1;
        self.next_listener = 1;
    }
    fn tick(&mut self) -> Result<(), Error> {
        if self.operations == 0 {
            return Err(Error::Operations);
        }
        self.operations -= 1;
        Ok(())
    }
    fn decimal(n: f64) -> Result<Value, Error> {
        if !n.is_finite() || n < i32::MIN as f64 || n > i32::MAX as f64 {
            Err(Error::Arithmetic)
        } else {
            Ok(Value::Decimal(n))
        }
    }
    fn numeric(value: Value) -> Result<f64, Error> {
        match value {
            Value::Number(n) => Ok(n as f64),
            Value::Decimal(n) => Ok(n),
            _ => Err(Error::Type),
        }
    }
    fn event_name(&mut self, e: &mut Engine<'_>, name: &str) -> Result<Span, Error> {
        let names = [
            "click",
            "loadedmetadata",
            "play",
            "pause",
            "timeupdate",
            "ended",
            "error",
        ];
        let i = names
            .iter()
            .position(|n| *n == name)
            .ok_or(Error::Unsupported)?;
        if self.event_names[i].len == 0 {
            self.event_names[i] = e.store(name.as_bytes()).map_err(|_| Error::String)?;
        }
        Ok(self.event_names[i])
    }
    fn key_equal(e: &Engine<'_>, a: Value, b: Value) -> bool {
        match (a, b) {
            (Value::String(a), Value::String(b)) => e.text(a) == e.text(b),
            (Value::String(s), Value::Number(n)) | (Value::Number(n), Value::String(s)) => {
                n >= 0
                    && n <= u16::MAX as i32
                    && (s.len == 1 || !e.text(s).starts_with('0'))
                    && e.text(s).parse::<u16>().ok() == Some(n as u16)
            }
            _ => a == b,
        }
    }
    fn property(&self, e: &Engine<'_>, object: u16, key: Value) -> Option<usize> {
        self.properties
            .iter()
            .position(|p| p.owner == object && Self::key_equal(e, p.key, key))
    }
    fn put(&mut self, e: &Engine<'_>, object: u16, key: Value, value: Value) -> Result<(), Error> {
        if !matches!(key, Value::String(_) | Value::Number(_)) {
            return Err(Error::Type);
        }
        if matches!(key, Value::Number(n) if n < 0) {
            return Err(Error::Type);
        }
        let array = self.objects[object as usize].array;
        let index = match key {
            Value::Number(n) if n >= 0 => Some(n as usize),
            Value::String(s) => {
                if array && e.text(s) == "length" {
                    return Err(Error::Unsupported);
                }
                if s.len == 1 || !e.text(s).starts_with('0') {
                    e.text(s).parse::<usize>().ok()
                } else {
                    None
                }
            }
            _ => None,
        };
        if array && index.is_some_and(|i| i >= PROPERTIES) {
            return Err(Error::Properties);
        }
        let slot = self
            .property(e, object, key)
            .or_else(|| self.properties.iter().position(|p| p.owner == NONE))
            .ok_or(Error::Properties)?;
        self.properties[slot] = Property {
            owner: object,
            key,
            value,
        };
        if array {
            if let Some(index) = index {
                self.objects[object as usize].length =
                    self.objects[object as usize].length.max(index as u16 + 1);
            }
        }
        Ok(())
    }
    #[inline(never)]
    fn object_literal(&mut self, e: &mut Engine<'_>, n: Ast) -> Result<Value, Error> {
        if self.object_count == OBJECTS {
            return Err(Error::Objects);
        }
        let object = self.object_count as u16;
        self.objects[self.object_count] = Object {
            array: n.kind == ARRAY,
            length: 0,
        };
        self.object_count += 1;
        let mut item = n.a;
        let mut index = 0;
        while item != NONE {
            let entry = self.ast[item as usize];
            let key = if n.kind == ARRAY {
                Value::Number(index)
            } else {
                self.literal(e, entry.text)?
            };
            let value = self.eval(e, if n.kind == ARRAY { item } else { entry.a })?;
            self.put(e, object, key, value)?;
            item = entry.next;
            index += 1;
        }
        Ok(Value::Object(object))
    }
    #[inline(never)]
    fn evaluate_call(&mut self, e: &mut Engine<'_>, n: Ast) -> Result<Value, Error> {
        // Arguments are scratch for calls only, not a local in every recursive eval frame.
        let function = self.eval(e, n.a)?;
        let mut args = [Value::Undefined; 8];
        let mut count = 0;
        let mut arg = n.b;
        while arg != NONE {
            if count == args.len() {
                return Err(Error::Type);
            }
            args[count] = self.eval(e, arg)?;
            count += 1;
            arg = self.ast[arg as usize].next;
        }
        self.call(e, function, &args[..count])
    }
    fn index(&mut self, e: &mut Engine<'_>, base: Value, key: Value) -> Result<Value, Error> {
        if let Value::String(name) = key {
            return self.member(e, base, name);
        }
        match (base, key) {
            (Value::Object(id) | Value::NodeList(id), Value::Number(_)) => Ok(self
                .property(e, id, key)
                .map(|i| self.properties[i].value)
                .unwrap_or(Value::Undefined)),
            (Value::String(s), Value::Number(n)) if n >= 0 => {
                if n as u32 >= s.len {
                    return Ok(Value::Undefined);
                }
                let mut unit = 0;
                for (offset, character) in e.text(s).char_indices() {
                    self.tick()?;
                    let units = character.len_utf16() as i32;
                    if n < unit + units {
                        if units != 1 {
                            return Err(Error::Unsupported);
                        }
                        return Ok(Value::String(Span {
                            start: s.start + offset as u32,
                            len: character.len_utf8() as u32,
                        }));
                    }
                    unit += units;
                }
                Ok(Value::Undefined)
            }
            _ => Err(Error::Type),
        }
    }
    /// Drain immediately and copy/authorize source spans at the host boundary.
    pub fn take_media_action(&mut self) -> Option<MediaAction> {
        if self.action_count == 0 {
            return None;
        }
        let action = self.actions[0];
        self.action_count -= 1;
        self.actions.copy_within(1..self.action_count + 1, 0);
        Some(action)
    }
    pub fn media_snapshot(&self) -> MediaSnapshot {
        self.media
    }
    pub fn generation(&self) -> u32 {
        self.generation
    }
    fn select_media(&mut self, e: &Engine<'_>, node: u16) -> Result<(), Error> {
        if node as usize >= e.count || e.text(e.nodes[node as usize].tag) != "video" {
            return Err(Error::Type);
        }
        if self.media.node != NONE && self.media.node != node {
            return Err(Error::Media);
        }
        if self.media.node == NONE {
            self.media = MediaSnapshot {
                generation: self.generation,
                node,
                muted: e.nodes[node as usize].muted,
                ..MediaSnapshot::EMPTY
            };
            self.requested_volume = self.media.volume_milli;
            self.requested_muted = self.media.muted;
            self.source = e.nodes[node as usize].href;
            if self.source.len == 0 {
                let mut child = e.nodes[node as usize].first;
                while child != NONE {
                    let n = e.nodes[child as usize];
                    if e.text(n.tag) == "source" && n.href.len > 0 {
                        self.source = n.href;
                        break;
                    }
                    child = n.next;
                }
            }
        }
        Ok(())
    }
    fn enqueue_action(
        &mut self,
        kind: MediaActionKind,
        time_ms: u32,
        volume_milli: u16,
        muted: bool,
    ) -> Result<(), Error> {
        if self.action_count == ACTIONS {
            return Err(Error::Media);
        }
        self.actions[self.action_count] = MediaAction {
            generation: self.generation,
            node: self.media.node,
            kind,
            source: self.source,
            time_ms,
            volume_milli,
            muted,
        };
        self.action_count += 1;
        Ok(())
    }
    fn reload_media(&mut self) -> Result<(), Error> {
        if self.source.len == 0 {
            return Err(Error::Media);
        }
        // Retire queued commands and completions for the previous source.
        self.generation = self.generation.wrapping_add(1);
        self.action_count = 0;
        self.event_count = 0;
        self.media = MediaSnapshot {
            generation: self.generation,
            node: self.media.node,
            volume_milli: self.media.volume_milli,
            muted: self.media.muted,
            ..MediaSnapshot::EMPTY
        };
        self.enqueue_action(
            MediaActionKind::Load,
            0,
            self.requested_volume,
            self.requested_muted,
        )
    }
    /// For real native controls only. Page scripts cannot grant themselves a gesture.
    pub fn media_control(
        &mut self,
        e: &Engine<'_>,
        node: u16,
        kind: MediaActionKind,
        time_ms: u32,
        volume_milli: u16,
        muted: bool,
    ) -> Result<(), Error> {
        if volume_milli > 1000 {
            return Err(Error::Media);
        }
        self.select_media(e, node)?;
        if matches!(kind, MediaActionKind::Load | MediaActionKind::Play) && self.source.len == 0 {
            return Err(Error::Media);
        }
        if kind == MediaActionKind::Load {
            self.reload_media()
        } else {
            self.enqueue_action(kind, time_ms, volume_milli, muted)
        }
    }
    /// False means a stale completion from a retired document/source was discarded.
    pub fn update_media(
        &mut self,
        e: &mut Engine<'_>,
        snapshot: MediaSnapshot,
        event: MediaEvent,
    ) -> Result<bool, Error> {
        if snapshot.generation != self.generation || snapshot.node != self.media.node {
            return Ok(false);
        }
        if snapshot.ready_state > 4 || snapshot.error > 4 || snapshot.volume_milli > 1000 {
            return Err(Error::Media);
        }
        if self.event_count == EVENTS {
            return Err(Error::Events);
        }
        let name = self.event_name(e, event.name())?;
        self.media = snapshot;
        self.events[self.event_count] = (snapshot.node, name);
        self.event_count += 1;
        Ok(true)
    }
    /// One bounded event-loop turn; callbacks scheduled during this turn wait for the next.
    pub fn pump(&mut self, e: &mut Engine<'_>, now_ms: u32) -> Result<(), Error> {
        self.set_clock(now_ms)?;
        self.operations = OPS;
        self.depth = 0;
        let events = self.event_count;
        let cutoff = self.next_timer;
        for _ in 0..events {
            if self.event_count == 0 {
                break;
            }
            let (node, name) = self.events[0];
            self.event_count -= 1;
            self.events.copy_within(1..self.event_count + 1, 0);
            let generation = self.generation;
            for i in 0..LISTENERS {
                if self.generation != generation {
                    break;
                }
                let listener = self.listeners[i];
                if listener.node == node
                    && e.text(listener.name) == e.text(name)
                    && e.connected(node)
                {
                    self.dispatch(e, node, name, false, false, NONE)?;
                    break;
                }
            }
        }
        for i in 0..TIMERS {
            let timer = self.timers[i];
            if timer.id > 0 && timer.id < cutoff && timer.due <= now_ms {
                self.timers[i] = Timer::EMPTY;
                if timer.animation {
                    self.call(e, timer.callback, &[Self::decimal(now_ms as f64)?])?;
                } else {
                    self.call(e, timer.callback, &[])?;
                }
            }
        }
        Ok(())
    }
    /// Synchronize entry time without dispatching callbacks inside a script or input event.
    pub fn set_clock(&mut self, now_ms: u32) -> Result<(), Error> {
        if now_ms < self.now {
            return Err(Error::Arithmetic);
        }
        self.now = now_ms;
        Ok(())
    }
    pub fn ready_turn(&self) -> bool {
        self.event_count != 0 || self.timers.iter().any(|t| t.id != 0 && t.due <= self.now)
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
    #[inline(never)]
    fn parse_source(
        &mut self,
        e: &Engine<'_>,
        source: Span,
        module: bool,
    ) -> Result<u16, Diagnostic> {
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
            module,
            functions: 0,
        };
        let parsed = p.advance().and_then(|_| p.statements(false));
        let offset = p.token.text.start - source.start;
        let ast_nodes = self.count - count;
        let first = match parsed {
            Ok(first) => first,
            Err(err) => {
                self.count = count;
                return Err(Diagnostic {
                    error: err,
                    offset,
                    ast_nodes,
                });
            }
        };
        Ok(first)
    }
    /// Check the own grammar without executing or retaining temporary AST nodes.
    pub fn check_source(&mut self, e: &Engine<'_>, source: Span) -> Result<usize, Diagnostic> {
        let count = self.count;
        let result = self.parse_source(e, source, false);
        let ast_nodes = self.count - count;
        self.count = count;
        result.map(|_| ast_nodes)
    }
    #[cfg(test)]
    pub fn check_module_source(
        &mut self,
        e: &Engine<'_>,
        source: Span,
    ) -> Result<usize, Diagnostic> {
        let count = self.count;
        let result = self.parse_source(e, source, true);
        let ast_nodes = self.count - count;
        self.count = count;
        result.map(|_| ast_nodes)
    }
    pub fn run(&mut self, e: &mut Engine<'_>, source: Span) -> Result<(), Error> {
        self.operations = OPS;
        self.depth = 0;
        let first = self
            .parse_source(e, source, false)
            .map_err(|diagnostic| diagnostic.error)?;
        if self.statements(e, first)?.is_some() {
            return Err(Error::Syntax);
        }
        Ok(())
    }
    /// Own this fresh external copy so only a proven pre-effect parse failure
    /// can retire it. Parsed source may already be rooted by runtime effects.
    pub fn run_external_classic(
        &mut self,
        e: &mut Engine<'_>,
        bytes: &[u8],
    ) -> Result<(), super::Error> {
        let used = e.used;
        let source = e.store_script(bytes)?;
        self.operations = OPS;
        self.depth = 0;
        let first = match self.parse_source(e, source, false) {
            Ok(first) => first,
            Err(diagnostic) => {
                e.used = used;
                return Err(super::Error::JavaScript(diagnostic.error));
            }
        };
        if self
            .statements(e, first)
            .map_err(super::Error::JavaScript)?
            .is_some()
        {
            return Err(super::Error::JavaScript(Error::Syntax));
        }
        Ok(())
    }
    /// Data blocks remain DOM data; module/async semantics cannot use classic evaluation.
    pub fn run_script(
        &mut self,
        e: &mut Engine<'_>,
        script: Script,
        source: Span,
    ) -> Result<(), Error> {
        script.supported()?;
        if script.kind == ScriptKind::Data {
            return Ok(());
        }
        self.run(e, source)
    }
    /// Invoke an inline handler only after a native user-input activation.
    pub fn run_user_script(&mut self, e: &mut Engine<'_>, source: Span) -> Result<(), Error> {
        self.gesture = true;
        let result = self.run(e, source);
        self.gesture = false;
        result
    }
    pub fn callback(&mut self, e: &mut Engine<'_>, function: u16, node: u16) -> Result<(), Error> {
        self.callback_event(e, function, node).map(|_| ())
    }
    pub fn callback_event(
        &mut self,
        e: &mut Engine<'_>,
        function: u16,
        node: u16,
    ) -> Result<bool, Error> {
        self.operations = OPS;
        self.depth = 0;
        self.gesture = true;
        let result = (|| {
            let name = self.event_name(e, "click")?;
            self.dispatch(e, node, name, true, true, function)
        })();
        self.gesture = false;
        result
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
            alias: NONE,
            initialized: true,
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
                if lexical && self.module_scope() {
                    if let Err(error) = self.instantiate_lexicals(e, n.a) {
                        self.scope = previous;
                        return Err(error);
                    }
                }
                let result = self.statements(e, n.a);
                self.scope = previous;
                result
            }
            DECL => {
                let module_binding = if self.module_scope() {
                    self.own_binding(e, self.scope, n.text)
                } else {
                    None
                };
                if let Some(binding) = module_binding {
                    if n.d == 1
                        && n.a != NONE
                        && self.ast[n.a as usize].kind == FUNCTION
                        && self.bindings[binding].initialized
                    {
                        return Ok(None);
                    }
                }
                let value = if n.a == NONE {
                    Value::Undefined
                } else {
                    self.eval(e, n.a)?
                };
                if let Some(binding) = module_binding {
                    self.bindings[binding].value = value;
                    self.bindings[binding].initialized = true;
                    return Ok(None);
                }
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
            IMPORT => Ok(None),
            EXPORT => {
                if n.a == NONE {
                    Ok(None)
                } else {
                    self.statement(e, n.a)
                }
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
                        let declaration = self.ast[n.a as usize];
                        if self.module_scope() && declaration.kind == DECL {
                            self.predeclare(e, declaration.text, declaration.number != 0)?;
                        }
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
            NUM => {
                if e.text(n.text).contains('.') {
                    Self::decimal(e.text(n.text).parse().map_err(|_| Error::Arithmetic)?)
                } else {
                    Ok(Value::Number(n.number))
                }
            }
            STR => self.literal(e, n.text),
            ID => {
                if let Some(binding) = self.lookup(e, n.text) {
                    self.binding_value(binding)
                } else {
                    match e.text(n.text) {
                        "true" => Ok(Value::Bool(true)),
                        "false" => Ok(Value::Bool(false)),
                        "null" => Ok(Value::Null),
                        "undefined" => Ok(Value::Undefined),
                        "document" => Ok(Value::Document),
                        "setTimeout" => Ok(Value::Builtin(10, 0)),
                        "clearTimeout" => Ok(Value::Builtin(11, 0)),
                        "requestAnimationFrame" => Ok(Value::Builtin(12, 0)),
                        "cancelAnimationFrame" => Ok(Value::Builtin(11, 0)),
                        _ => self
                            .lookup(e, n.text)
                            .ok_or(Error::Reference)
                            .and_then(|i| self.binding_value(i)),
                    }
                }
            }
            FUNCTION => {
                let identity = self.next_function;
                self.next_function = identity.checked_add(1).ok_or(Error::Bindings)?;
                Ok(Value::Function(id, self.scope, identity))
            }
            OBJECT | ARRAY => self.object_literal(e, n),
            INDEX => {
                let base = self.eval(e, n.a)?;
                let key = self.eval(e, n.b)?;
                self.index(e, base, key)
            }
            MEMBER => {
                let base = self.eval(e, n.a)?;
                self.member(e, base, n.text)
            }
            CALL => self.evaluate_call(e, n),
            UNARY => {
                let v = self.eval(e, n.a)?;
                match e.text(n.text) {
                    "!" => Ok(Value::Bool(!v.truth())),
                    "+" => match v {
                        Value::Number(_) | Value::Decimal(_) => Ok(v),
                        _ => Err(Error::Type),
                    },
                    "-" => match v {
                        Value::Number(v) => {
                            v.checked_neg().map(Value::Number).ok_or(Error::Arithmetic)
                        }
                        Value::Decimal(v) => Self::decimal(-v),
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
            ASSIGN => self.evaluate_assignment(e, n),
            POST => self.evaluate_post(e, n),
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
                (Value::Number(a), Value::Decimal(b)) | (Value::Decimal(b), Value::Number(a)) => {
                    a as f64 == b
                }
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
        if matches!(a, Value::Decimal(_)) || matches!(b, Value::Decimal(_)) {
            let a = Self::numeric(a)?;
            let b = Self::numeric(b)?;
            return match text {
                "+" => Self::decimal(a + b),
                "-" => Self::decimal(a - b),
                "*" => Self::decimal(a * b),
                "/" => Self::decimal(a / b),
                "%" => Self::decimal(a % b),
                "<" => Ok(Value::Bool(a < b)),
                ">" => Ok(Value::Bool(a > b)),
                "<=" => Ok(Value::Bool(a <= b)),
                ">=" => Ok(Value::Bool(a >= b)),
                _ => Err(Error::Unsupported),
            };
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
            Value::Decimal(n) => write!(text, "{}", n).map_err(|_| Error::String)?,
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
    fn member(&mut self, e: &mut Engine<'_>, base: Value, name: Span) -> Result<Value, Error> {
        let key = e.text(name);
        match base {
            Value::Object(id) => {
                if let Some(i) = self.property(e, id, Value::String(name)) {
                    return Ok(self.properties[i].value);
                }
                if self.objects[id as usize].array {
                    match key {
                        "length" => {
                            return Ok(Value::Number(self.objects[id as usize].length as i32))
                        }
                        "push" => return Ok(Value::Builtin(30, id)),
                        "pop" => return Ok(Value::Builtin(31, id)),
                        _ => {}
                    }
                }
                Ok(Value::Undefined)
            }
            Value::ClassList(node) => match key {
                "contains" => Ok(Value::Builtin(48, node)),
                "add" => Ok(Value::Builtin(49, node)),
                "remove" => Ok(Value::Builtin(50, node)),
                "toggle" => Ok(Value::Builtin(51, node)),
                _ => Err(Error::Unsupported),
            },
            Value::NodeList(object) => match key {
                "length" => Ok(Value::Number(self.objects[object as usize].length as i32)),
                "forEach" => Ok(Value::Builtin(54, object)),
                _ => Err(Error::Unsupported),
            },
            Value::Event(node, event, identity) => match key {
                "target" => Ok(Value::Dom(node)),
                "type" => Ok(Value::String(event)),
                "currentTarget" => {
                    let slot = self.event_slot(identity)?;
                    Ok(if self.dispatches[slot].current == NONE {
                        Value::Null
                    } else {
                        Value::Dom(self.dispatches[slot].current)
                    })
                }
                "defaultPrevented" => Ok(Value::Bool(
                    self.dispatches[self.event_slot(identity)?].flags & 1 != 0,
                )),
                "preventDefault" => Ok(Value::Builtin(52, self.event_slot(identity)? as u16)),
                "stopPropagation" => Ok(Value::Builtin(53, self.event_slot(identity)? as u16)),
                _ => self.member(e, Value::Dom(node), name),
            },
            Value::MediaError(code) if key == "code" => Ok(Value::Number(code as i32)),
            Value::Document => match key {
                "getElementById" => Ok(Value::Builtin(1, 0)),
                "querySelector" => Ok(Value::Builtin(2, 0)),
                "createElement" => Ok(Value::Builtin(3, 0)),
                "body" | "documentElement" => Ok(Value::Dom(
                    e.nodes[..e.count]
                        .iter()
                        .position(|n| e.text(n.tag) == if key == "body" { "body" } else { "html" })
                        .unwrap_or(0) as u16,
                )),
                "querySelectorAll" => Ok(Value::Builtin(45, 0)),
                "addEventListener" => Ok(Value::Builtin(5, 0)),
                "removeEventListener" => Ok(Value::Builtin(6, 0)),
                _ => Err(Error::Unsupported),
            },
            Value::Dom(id) => {
                let n = e.nodes[id as usize];
                if e.text(n.tag) == "video"
                    && matches!(
                        key,
                        "src"
                            | "currentSrc"
                            | "play"
                            | "pause"
                            | "load"
                            | "currentTime"
                            | "duration"
                            | "volume"
                            | "muted"
                            | "paused"
                            | "ended"
                            | "readyState"
                            | "error"
                            | "controls"
                    )
                {
                    self.select_media(e, id)?;
                    return match e.text(name) {
                        "src" => Ok(Value::String(n.href)),
                        "currentSrc" => Ok(Value::String(self.source)),
                        "play" => Ok(Value::Builtin(20, id)),
                        "pause" => Ok(Value::Builtin(21, id)),
                        "load" => Ok(Value::Builtin(22, id)),
                        "currentTime" => Self::decimal(self.media.current_time_ms as f64 / 1000.0),
                        "duration" => {
                            if self.media.duration_ms == 0 {
                                Ok(Value::Undefined)
                            } else {
                                Self::decimal(self.media.duration_ms as f64 / 1000.0)
                            }
                        }
                        "volume" => Self::decimal(self.media.volume_milli as f64 / 1000.0),
                        "muted" => Ok(Value::Bool(self.media.muted)),
                        "paused" => Ok(Value::Bool(self.media.paused)),
                        "ended" => Ok(Value::Bool(self.media.ended)),
                        "readyState" => Ok(Value::Number(self.media.ready_state as i32)),
                        "controls" => Ok(Value::Bool(n.controls)),
                        "error" => {
                            if self.media.error == 0 {
                                Ok(Value::Null)
                            } else {
                                Ok(Value::MediaError(self.media.error))
                            }
                        }
                        _ => Err(Error::Unsupported),
                    };
                }
                match key {
                    "style" => Ok(Value::Style(id)),
                    "classList" => Ok(Value::ClassList(id)),
                    "getAttribute" => Ok(Value::Builtin(40, id)),
                    "setAttribute" => Ok(Value::Builtin(41, id)),
                    "hasAttribute" => Ok(Value::Builtin(42, id)),
                    "matches" => Ok(Value::Builtin(43, id)),
                    "closest" => Ok(Value::Builtin(44, id)),
                    "querySelectorAll" => Ok(Value::Builtin(45, id)),
                    "querySelector" => Ok(Value::Builtin(46, id)),
                    "removeAttribute" => Ok(Value::Builtin(47, id)),
                    "id" => Ok(Value::String(n.id)),
                    "className" => Ok(Value::String(n.class)),
                    "tagName" => Ok(Value::String(n.tag)),
                    "appendChild" => Ok(Value::Builtin(4, id)),
                    "addEventListener" => Ok(Value::Builtin(5, id)),
                    "removeEventListener" => Ok(Value::Builtin(6, id)),
                    "textContent" => {
                        if e.text(n.tag) == "script" && n.first == NONE {
                            return Ok(Value::String(n.text));
                        }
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
            Value::String(s) if key == "length" => {
                let mut length = 0;
                for character in e.text(s).chars() {
                    self.tick()?;
                    length += character.len_utf16() as i32;
                }
                Ok(Value::Number(length))
            }
            _ => Err(Error::Type),
        }
    }
    #[inline(never)]
    fn evaluate_assignment(&mut self, e: &mut Engine<'_>, n: Ast) -> Result<Value, Error> {
        let target = self.reference(e, n.a)?;
        let old = if e.text(n.text) != "=" {
            Some(self.read_reference(e, target)?)
        } else {
            None
        };
        let mut value = self.eval(e, n.b)?;
        if let Some(old) = old {
            value = self.binary(e, Span { len: 1, ..n.text }, old, value)?;
        }
        self.assign(e, target, value)?;
        Ok(value)
    }
    #[inline(never)]
    fn evaluate_post(&mut self, e: &mut Engine<'_>, n: Ast) -> Result<Value, Error> {
        let target = self.reference(e, n.a)?;
        let old = self.read_reference(e, target)?;
        let value = match old {
            Value::Number(v) => Value::Number(
                if e.text(n.text) == "++" {
                    v.checked_add(1)
                } else {
                    v.checked_sub(1)
                }
                .ok_or(Error::Arithmetic)?,
            ),
            Value::Decimal(v) => {
                Self::decimal(v + if e.text(n.text) == "++" { 1.0 } else { -1.0 })?
            }
            _ => return Err(Error::Type),
        };
        self.assign(e, target, value)?;
        Ok(old)
    }
    fn reference(&mut self, e: &mut Engine<'_>, id: u16) -> Result<Reference, Error> {
        let n = self.ast[id as usize];
        if n.kind == ID {
            return self
                .lookup(e, n.text)
                .map(Reference::Binding)
                .ok_or(Error::Reference);
        }
        if n.kind != MEMBER && n.kind != INDEX {
            return Err(Error::Type);
        }
        let base = self.eval(e, n.a)?;
        let key = if n.kind == INDEX {
            self.eval(e, n.b)?
        } else {
            Value::String(n.text)
        };
        Ok(Reference::Member(base, key))
    }
    fn read_reference(&mut self, e: &mut Engine<'_>, target: Reference) -> Result<Value, Error> {
        match target {
            Reference::Binding(i) => self.binding_value(i),
            Reference::Member(base, key) => self.index(e, base, key),
        }
    }
    #[inline(never)]
    fn assign(&mut self, e: &mut Engine<'_>, target: Reference, value: Value) -> Result<(), Error> {
        if let Reference::Binding(i) = target {
            if !self.bindings[i].initialized {
                return Err(Error::Reference);
            }
            if self.bindings[i].constant {
                return Err(Error::Type);
            }
            self.bindings[i].value = value;
            return Ok(());
        }
        let Reference::Member(base, key) = target else {
            return Err(Error::Type);
        };
        if let Value::Object(object) = base {
            return self.put(e, object, key, value);
        }
        let Value::String(name) = key else {
            return Err(Error::Type);
        };
        let n = Ast {
            text: name,
            ..Ast::EMPTY
        };
        let base = if let Value::Event(node, _, _) = base {
            Value::Dom(node)
        } else {
            base
        };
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
            if e.text(e.nodes[id as usize].tag) == "video" {
                match e.text(n.text) {
                    "src" => {
                        let Value::String(source) = value else {
                            return Err(Error::Type);
                        };
                        self.select_media(e, id)?;
                        if source.len == 0 {
                            return Err(Error::Media);
                        }
                        if self.action_count == ACTIONS {
                            return Err(Error::Media);
                        }
                        e.nodes[id as usize].href = source;
                        self.source = source;
                        return self.reload_media();
                    }
                    "currentTime" => {
                        self.select_media(e, id)?;
                        let seconds = Self::numeric(value)?;
                        let ms = seconds * 1000.0;
                        let rounded = (ms + 0.5) as u32;
                        if !ms.is_finite()
                            || ms < 0.0
                            || ms > u32::MAX as f64
                            || (rounded as f64 - ms).abs() > f64::EPSILON * ms.abs().max(1.0) * 4.0
                        {
                            return Err(Error::Arithmetic);
                        }
                        return self.enqueue_action(
                            MediaActionKind::Seek,
                            rounded,
                            self.requested_volume,
                            self.requested_muted,
                        );
                    }
                    "volume" | "muted" => {
                        self.select_media(e, id)?;
                        let (volume, muted) = if e.text(n.text) == "volume" {
                            let n = Self::numeric(value)? * 1000.0;
                            let rounded = (n + 0.5) as u16;
                            if !(0.0..=1000.0).contains(&n)
                                || (rounded as f64 - n).abs()
                                    > f64::EPSILON * n.abs().max(1.0) * 4.0
                            {
                                return Err(Error::Arithmetic);
                            }
                            (rounded, self.requested_muted)
                        } else {
                            let Value::Bool(muted) = value else {
                                return Err(Error::Type);
                            };
                            (self.requested_volume, muted)
                        };
                        self.enqueue_action(MediaActionKind::Volume, 0, volume, muted)?;
                        self.requested_volume = volume;
                        self.requested_muted = muted;
                        return Ok(());
                    }
                    "controls" => {
                        let Value::Bool(controls) = value else {
                            return Err(Error::Type);
                        };
                        e.nodes[id as usize].controls = controls;
                        return Ok(());
                    }
                    _ => {}
                }
            }
            match e.text(n.text) {
                "textContent" => {
                    let s = self.string(e, value)?;
                    e.set_text(id, s).map_err(|_| Error::Dom)
                }
                "id" | "className" => {
                    let s = self.string(e, value)?;
                    let name = Span {
                        len: if e.text(n.text) == "id" { 2 } else { 5 },
                        ..n.text
                    };
                    self.dom_call(e, 41, id, &[Value::String(name), Value::String(s)])
                        .map(|_| ())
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
    fn reclaim_call(
        &mut self,
        e: &Engine<'_>,
        scopes: usize,
        bindings: usize,
        result: &Result<Value, Error>,
    ) {
        let captures =
            |value: Value| matches!(value, Value::Function(_, env, _) if env as usize >= scopes);
        let escaped = result.as_ref().is_ok_and(|value| captures(*value))
            || self.bindings[..bindings].iter().any(|b| captures(b.value))
            || self
                .properties
                .iter()
                .any(|p| p.owner != NONE && captures(p.value))
            || self
                .timers
                .iter()
                .any(|t| t.id != 0 && captures(t.callback))
            || self
                .listeners
                .iter()
                .any(|l| l.node != NONE && captures(l.callback))
            || e.nodes[..e.count]
                .iter()
                .any(|n| n.callback as usize >= bindings && (n.callback as usize) < self.bound);
        if !escaped {
            // Only retire call-local records when no externally retained closure can reach them.
            self.scope_count = scopes;
            self.bound = bindings;
        }
    }
    fn call(&mut self, e: &mut Engine<'_>, value: Value, args: &[Value]) -> Result<Value, Error> {
        self.tick()?;
        match value {
            Value::Function(id, env, _) => {
                let previous = self.scope;
                let scopes = self.scope_count;
                let bindings = self.bound;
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
                    if self.module_scope() {
                        self.instantiate_lexicals(e, n.b)?;
                    }
                    Ok(self.statements(e, n.b)?.unwrap_or(Value::Undefined))
                })();
                self.scope = previous;
                self.reclaim_call(e, scopes, bindings, &result);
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
                        return self.dom_call(e, 46, 0, args);
                    }
                    if s.len == 0 || !e.text(s).bytes().all(|b| b.is_ascii_alphanumeric()) {
                        return Err(Error::Dom);
                    }
                    e.element(s).map(Value::Dom).map_err(|_| Error::Dom)
                }
                4 => {
                    if let [Value::Dom(child)] = args {
                        if matches!(
                            e.text(e.nodes[*child as usize].tag),
                            "script" | "style" | "link"
                        ) {
                            return Err(Error::Unsupported);
                        }
                        e.append(node, *child).map_err(|_| Error::Dom)?;
                        Ok(Value::Dom(*child))
                    } else {
                        Err(Error::Type)
                    }
                }
                5 | 6 => {
                    if let [Value::String(name), callback] = args {
                        if name.len == 0 || name.len > 64 {
                            return Err(Error::Type);
                        }
                        if !matches!(callback, Value::Function(..)) {
                            return Err(Error::Type);
                        }
                        let existing = self.listeners.iter().position(|l| {
                            l.node == node
                                && e.text(l.name) == e.text(*name)
                                && l.callback == *callback
                        });
                        if method == 6 {
                            if let Some(i) = existing {
                                self.listeners[i] = Listener::EMPTY;
                            }
                        } else if existing.is_none() {
                            let i = self
                                .listeners
                                .iter()
                                .position(|l| l.node == NONE)
                                .ok_or(Error::Listeners)?;
                            self.listeners[i] = Listener {
                                node,
                                name: *name,
                                callback: *callback,
                                identity: self.next_listener,
                            };
                            self.next_listener =
                                self.next_listener.checked_add(1).ok_or(Error::Listeners)?;
                            if e.text(*name) == "click" && e.nodes[node as usize].callback == NONE {
                                e.nodes[node as usize].callback = NONE - 1;
                            }
                        }
                        Ok(Value::Undefined)
                    } else {
                        Err(Error::Type)
                    }
                }
                10 | 12 => {
                    let (callback, delay) = match (method, args) {
                        (10, [callback, Value::Number(delay)]) if *delay >= 0 => {
                            (*callback, *delay as u32)
                        }
                        (10, [callback]) => (*callback, 0),
                        (12, [callback]) => (*callback, 16),
                        _ => return Err(Error::Type),
                    };
                    if !matches!(callback, Value::Function(..)) {
                        return Err(Error::Type);
                    }
                    let slot = self
                        .timers
                        .iter()
                        .position(|t| t.id == 0)
                        .ok_or(Error::Timers)?;
                    let due = self.now.checked_add(delay).ok_or(Error::Arithmetic)?;
                    if self.next_timer > i32::MAX as u32 {
                        return Err(Error::Timers);
                    }
                    let id = self.next_timer;
                    self.next_timer += 1;
                    self.timers[slot] = Timer {
                        id,
                        due,
                        callback,
                        animation: method == 12,
                    };
                    Ok(Value::Number(id as i32))
                }
                11 => {
                    let [Value::Number(id)] = args else {
                        return Err(Error::Type);
                    };
                    if let Some(timer) = self
                        .timers
                        .iter_mut()
                        .find(|t| t.id > 0 && t.id as i32 == *id)
                    {
                        *timer = Timer::EMPTY;
                    }
                    Ok(Value::Undefined)
                }
                40..=54 => self.dom_call(e, method, node, args),
                20 | 21 | 22 => {
                    if !args.is_empty() {
                        return Err(Error::Type);
                    }
                    self.select_media(e, node)?;
                    if method == 20 && !self.gesture {
                        return Err(Error::Gesture);
                    }
                    if matches!(method, 20 | 22) && self.source.len == 0 {
                        return Err(Error::Media);
                    }
                    if method == 22 {
                        self.reload_media()?;
                    } else {
                        self.enqueue_action(
                            if method == 20 {
                                MediaActionKind::Play
                            } else {
                                MediaActionKind::Pause
                            },
                            0,
                            self.requested_volume,
                            self.requested_muted,
                        )?;
                    }
                    Ok(Value::Undefined)
                }
                30 => {
                    let length = self.objects[node as usize].length as usize;
                    if length + args.len() > PROPERTIES
                        || args.len() > self.properties.iter().filter(|p| p.owner == NONE).count()
                    {
                        return Err(Error::Properties);
                    }
                    for (i, value) in args.iter().enumerate() {
                        self.put(e, node, Value::Number((length + i) as i32), *value)?;
                    }
                    Ok(Value::Number(self.objects[node as usize].length as i32))
                }
                31 => {
                    if !args.is_empty() {
                        return Err(Error::Type);
                    }
                    let length = self.objects[node as usize].length;
                    if length == 0 {
                        return Ok(Value::Undefined);
                    }
                    let key = Value::Number(length as i32 - 1);
                    let value = if let Some(i) = self.property(e, node, key) {
                        let value = self.properties[i].value;
                        self.properties[i] = Property::EMPTY;
                        value
                    } else {
                        Value::Undefined
                    };
                    self.objects[node as usize].length -= 1;
                    Ok(value)
                }
                _ => Err(Error::Unsupported),
            },
            _ => Err(Error::Type),
        }
    }
}
