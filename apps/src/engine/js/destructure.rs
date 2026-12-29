use super::*;

pub(super) struct BindingNames {
    single: Option<Span>,
    next: u16,
}
impl BindingNames {
    pub(super) fn new(node: Ast) -> Self {
        if node.d == DECL_ARRAY {
            Self {
                single: None,
                next: node.b,
            }
        } else {
            Self {
                single: Some(node.text),
                next: NONE,
            }
        }
    }
    pub(super) fn next(&mut self, ast: &[Ast]) -> Option<Span> {
        if let Some(name) = self.single.take() {
            return Some(name);
        }
        while self.next != NONE {
            let node = ast[self.next as usize];
            self.next = node.next;
            if node.kind == ID {
                return Some(node.text);
            }
        }
        None
    }
}

impl Parser<'_> {
    pub(super) fn validate_body_bindings(
        &self,
        parameters: u16,
        mut body: u16,
    ) -> Result<(), Error> {
        let first = body;
        while body != NONE {
            let node = self.ast[body as usize];
            if node.kind == DECL
                && node.c == 1
                && !matches!(node.d, DECL_FUNCTION | DECL_DEFAULT_FUNCTION)
            {
                let mut names = BindingNames::new(node);
                while let Some(name) = names.next(self.ast) {
                    let mut parameter = parameters;
                    while parameter != NONE {
                        let param = self.ast[parameter as usize];
                        if self.same_name(param.text, name) {
                            return Err(Error::Syntax);
                        }
                        parameter = param.next;
                    }
                    self.validate_body_name(first, body, name)?;
                }
            }
            body = node.next;
        }
        Ok(())
    }

    pub(super) fn declares_name(&self, node: Ast, name: Span) -> bool {
        let mut names = BindingNames::new(node);
        while let Some(candidate) = names.next(self.ast) {
            if self.same_name(candidate, name) {
                return true;
            }
        }
        false
    }

    pub(super) fn array_declaration(
        &mut self,
        lexical: bool,
        constant: bool,
    ) -> Result<u16, Error> {
        self.expect("[")?;
        let mut first = NONE;
        let mut last = NONE;
        while self.value() != "]" {
            let entry = if self.value() == "," {
                self.add(Ast {
                    kind: HOLE,
                    ..Ast::EMPTY
                })?
            } else {
                if matches!(self.value(), "..." | "[" | "{") {
                    return Err(Error::Unsupported);
                }
                if self.token.kind != 1 || self.identifier_keyword() {
                    return Err(Error::Syntax);
                }
                let text = self.token.text;
                if self.module {
                    self.check_module_binding(text)?;
                }
                if lexical {
                    let mut prior = first;
                    while prior != NONE {
                        let node = self.ast[prior as usize];
                        if node.kind == ID && self.same_name(node.text, text) {
                            return Err(Error::Syntax);
                        }
                        prior = node.next;
                    }
                }
                self.advance()?;
                let a = if self.eat("=")? {
                    self.expression(1)?
                } else {
                    NONE
                };
                self.add(Ast {
                    kind: ID,
                    text,
                    a,
                    ..Ast::EMPTY
                })?
            };
            if first == NONE {
                first = entry;
            } else {
                self.ast[last as usize].next = entry;
            }
            last = entry;
            if !self.eat(",")? {
                break;
            }
        }
        self.expect("]")?;
        self.expect("=")?;
        let a = self.expression(1)?;
        self.terminator()?;
        self.add(Ast {
            kind: DECL,
            a,
            b: first,
            c: u16::from(lexical),
            number: i32::from(constant),
            d: DECL_ARRAY,
            ..Ast::EMPTY
        })
    }
}

impl Vm<'_> {
    #[inline(never)]
    pub(super) fn destructure(&mut self, e: &mut Engine<'_>, node: Ast) -> Result<(), Error> {
        if node.c == 1 {
            let mut names = BindingNames::new(node);
            while let Some(name) = names.next(self.ast) {
                if self
                    .lookup(e, name)
                    .filter(|&i| self.bindings[i].scope == self.scope)
                    .is_none()
                {
                    self.bind(e, name, Value::Uninitialized, node.number != 0)?;
                }
            }
        }
        let source = self.eval(e, node.a)?;
        match source {
            Value::Object(id) if self.objects[id as usize].array => {}
            Value::String(span) if e.text(span).is_ascii() => {}
            Value::Null
            | Value::Undefined
            | Value::Number(_)
            | Value::Decimal(_)
            | Value::Bool(_) => return Err(Error::Type),
            _ => return Err(Error::Unsupported),
        }
        let mut entry = node.b;
        let mut index = 0;
        let mut done = false;
        while entry != NONE {
            self.tick()?;
            let part = self.ast[entry as usize];
            // Exhaustion is sticky, even if a later default appends to the source array.
            let mut value = if done {
                Value::Undefined
            } else {
                match source {
                    Value::Object(id) => {
                        if index >= self.objects[id as usize].length as u32 {
                            done = true;
                            Value::Undefined
                        } else {
                            self.property(e, id, Value::Number(index as i32))
                                .map(|i| self.properties[i].value)
                                .unwrap_or(Value::Undefined)
                        }
                    }
                    Value::String(span) => {
                        if index >= span.len {
                            done = true;
                            Value::Undefined
                        } else {
                            Value::String(Span {
                                start: span.start + index,
                                len: 1,
                            })
                        }
                    }
                    _ => return Err(Error::Unsupported),
                }
            };
            index += 1;
            if part.kind == ID {
                if value == Value::Undefined && part.a != NONE {
                    value = self.eval(e, part.a)?;
                }
                let previous = self.scope;
                if node.c == 0 {
                    while !self.function_scopes[self.scope as usize] {
                        self.scope = self.scopes[self.scope as usize];
                    }
                }
                let result =
                    self.initialize_pattern(e, part.text, value, node.c == 1, node.number != 0);
                self.scope = previous;
                result?;
            }
            entry = part.next;
        }
        Ok(())
    }

    fn initialize_pattern(
        &mut self,
        e: &Engine<'_>,
        name: Span,
        value: Value,
        lexical: bool,
        constant: bool,
    ) -> Result<(), Error> {
        if let Some(index) = self
            .lookup(e, name)
            .filter(|&i| self.bindings[i].scope == self.scope)
        {
            if lexical && self.bindings[index].value != Value::Uninitialized {
                return Err(Error::Reference);
            }
            self.bindings[index].value = value;
            Ok(())
        } else {
            self.bind(e, name, value, constant)
        }
    }
}
