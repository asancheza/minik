use super::*;

pub const MODULES: usize = 16;
const PREPARED: u8 = 0;
const LINKED: u8 = 1;
const EVALUATING: u8 = 2;
const EVALUATED: u8 = 3;
const FAILED: u8 = 4;

#[derive(Clone, Copy)]
pub(super) struct Module {
    url: Span,
    first: u16,
    start: u16,
    end: u16,
    scope: u16,
    state: u8,
    error: Option<Error>,
}
impl Module {
    pub const EMPTY: Self = Self {
        url: Span { start: 0, len: 0 },
        first: NONE,
        start: 0,
        end: 0,
        scope: NONE,
        state: PREPARED,
        error: None,
    };
}

impl Parser<'_> {
    pub(super) fn check_module_binding(&self, name: Span) -> Result<(), Error> {
        let text = &self.source
            [(name.start - self.base) as usize..(name.start + name.len - self.base) as usize];
        if matches!(
            text,
            "await"
                | "yield"
                | "let"
                | "static"
                | "implements"
                | "interface"
                | "package"
                | "private"
                | "protected"
                | "public"
                | "enum"
                | "eval"
                | "arguments"
                | "break"
                | "case"
                | "catch"
                | "class"
                | "const"
                | "continue"
                | "debugger"
                | "default"
                | "delete"
                | "do"
                | "else"
                | "export"
                | "extends"
                | "false"
                | "finally"
                | "for"
                | "function"
                | "if"
                | "import"
                | "in"
                | "instanceof"
                | "new"
                | "null"
                | "return"
                | "super"
                | "switch"
                | "this"
                | "throw"
                | "true"
                | "try"
                | "typeof"
                | "var"
                | "void"
                | "while"
                | "with"
        ) {
            return Err(Error::Syntax);
        }
        Ok(())
    }
    pub(super) fn check_module_parameter(&self, mut id: u16, name: Span) -> Result<(), Error> {
        let text = &self.source
            [(name.start - self.base) as usize..(name.start + name.len - self.base) as usize];
        while id != NONE {
            let prior = self.ast[id as usize].text;
            if &self.source
                [(prior.start - self.base) as usize..(prior.start + prior.len - self.base) as usize]
                == text
            {
                return Err(Error::Syntax);
            }
            id = self.ast[id as usize].next;
        }
        Ok(())
    }
    fn module_names(&mut self, importing: bool) -> Result<u16, Error> {
        self.expect("{")?;
        let mut first = NONE;
        let mut last = NONE;
        while self.value() != "}" {
            if self.token.kind != 1 {
                return Err(Error::Syntax);
            }
            let original = self.token.text;
            self.advance()?;
            let alias = if self.eat("as")? {
                if self.token.kind != 1 {
                    return Err(Error::Syntax);
                }
                let alias = self.token.text;
                self.advance()?;
                alias
            } else {
                original
            };
            let local = if importing { alias } else { original };
            let exposed = if importing { original } else { alias };
            self.check_module_binding(local)?;
            let a = self.add(Ast {
                kind: ID,
                text: if importing { exposed } else { local },
                ..Ast::EMPTY
            })?;
            let id = self.add(Ast {
                kind: MODULE_NAME,
                text: if importing { local } else { exposed },
                a,
                ..Ast::EMPTY
            })?;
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
        self.expect("}")?;
        Ok(first)
    }
    fn specifier(&mut self) -> Result<Span, Error> {
        if self.token.kind != 3 {
            return Err(Error::Syntax);
        }
        // Escaped specifiers need JavaScript decoding, not URL interpretation.
        if self.value().contains('\\') {
            return Err(Error::Unsupported);
        }
        let source = self.token.text;
        if source.len <= 2 {
            return Err(Error::Syntax);
        }
        self.advance()?;
        Ok(Span {
            start: source.start + 1,
            len: source.len - 2,
        })
    }
    pub(super) fn module_statement(&mut self) -> Result<u16, Error> {
        if self.eat("import")? {
            let a = if self.token.kind == 3 {
                NONE
            } else {
                if self.value() != "{" {
                    return Err(Error::Unsupported);
                }
                let names = self.module_names(true)?;
                self.expect("from")?;
                names
            };
            let text = self.specifier()?;
            self.terminator()?;
            return self.add(Ast {
                kind: IMPORT,
                text,
                a,
                ..Ast::EMPTY
            });
        }
        self.expect("export")?;
        if self.value() == "{" {
            let b = self.module_names(false)?;
            self.terminator()?;
            self.add(Ast {
                kind: EXPORT,
                b,
                ..Ast::EMPTY
            })
        } else {
            if !matches!(self.value(), "let" | "const" | "function" | "async") {
                return Err(Error::Unsupported);
            }
            if self.value() == "async" && self.async_header()? != 1 {
                return Err(Error::Unsupported);
            }
            let a = self.statement()?;
            self.add(Ast {
                kind: EXPORT,
                a,
                ..Ast::EMPTY
            })
        }
    }
}

impl Vm<'_> {
    pub fn module_len(&self) -> usize {
        self.module_count
    }
    pub fn module_url(&self, module: u16) -> Span {
        self.modules[module as usize].url
    }
    pub fn find_module(&self, e: &Engine<'_>, url: &str) -> Option<u16> {
        self.modules[..self.module_count]
            .iter()
            .position(|m| e.text(m.url) == url)
            .map(|i| i as u16)
    }
    pub fn prepare_module(
        &mut self,
        e: &mut Engine<'_>,
        url: &str,
        bytes: &[u8],
    ) -> Result<u16, super::super::Error> {
        if let Some(id) = self.find_module(e, url) {
            return Ok(id);
        }
        if self.module_count == MODULES {
            return Err(super::super::Error::JavaScript(Error::Modules));
        }
        let used = e.used;
        let start = self.count;
        let parsed = (|| {
            let url = e.store_script(url.as_bytes())?;
            let source = e.store_script(bytes)?;
            let first = self
                .parse_source(e, source, true)
                .map_err(|d| super::super::Error::JavaScript(d.error))?;
            Ok((url, first))
        })();
        match parsed {
            Ok((url, first)) => {
                let id = self.module_count as u16;
                self.modules[self.module_count] = Module {
                    url,
                    first,
                    start: start as u16,
                    end: self.count as u16,
                    ..Module::EMPTY
                };
                self.module_count += 1;
                Ok(id)
            }
            Err(error) => {
                e.used = used;
                self.count = start;
                Err(error)
            }
        }
    }
    pub fn prepare_inline_module(
        &mut self,
        e: &mut Engine<'_>,
        url: &str,
        source: Span,
    ) -> Result<u16, super::super::Error> {
        if self.module_count == MODULES {
            return Err(super::super::Error::JavaScript(Error::Modules));
        }
        let used = e.used;
        let start = self.count;
        let parsed = (|| {
            let url = e.store_script(url.as_bytes())?;
            let first = self
                .parse_source(e, source, true)
                .map_err(|d| super::super::Error::JavaScript(d.error))?;
            Ok((url, first))
        })();
        match parsed {
            Ok((url, first)) => {
                let id = self.module_count as u16;
                self.modules[self.module_count] = Module {
                    url,
                    first,
                    start: start as u16,
                    end: self.count as u16,
                    ..Module::EMPTY
                };
                self.module_count += 1;
                Ok(id)
            }
            Err(error) => {
                e.used = used;
                self.count = start;
                Err(error)
            }
        }
    }
    pub fn module_import_resolved(&self, import: u16) -> bool {
        self.ast[import as usize].b != NONE
    }
    pub fn module_import_target(&self, import: u16) -> Option<u16> {
        let target = self.ast[import as usize].b;
        (target != NONE).then_some(target)
    }
    pub fn next_module_import(&self, module: u16, after: u16) -> Option<(u16, Span)> {
        let mut id = if after == NONE {
            self.modules[module as usize].first
        } else {
            self.ast[after as usize].next
        };
        while id != NONE {
            let n = self.ast[id as usize];
            if n.kind == IMPORT {
                return Some((id, n.text));
            }
            id = n.next;
        }
        None
    }
    pub fn resolve_module_import(&mut self, import: u16, target: u16) -> Result<(), Error> {
        if import as usize >= self.count
            || target as usize >= self.module_count
            || self.ast[import as usize].kind != IMPORT
        {
            return Err(Error::Modules);
        }
        self.ast[import as usize].b = target;
        Ok(())
    }
    pub(super) fn own_binding(&self, e: &Engine<'_>, scope: u16, name: Span) -> Option<usize> {
        self.bindings[..self.bound]
            .iter()
            .position(|b| b.scope == scope && e.text(b.name) == e.text(name))
    }
    pub(super) fn binding_value(&mut self, mut index: usize) -> Result<Value, Error> {
        for _ in 0..BINDINGS {
            self.tick()?;
            let binding = self.bindings[index];
            if binding.alias == NONE {
                return if binding.value != Value::Uninitialized {
                    Ok(binding.value)
                } else {
                    Err(Error::Reference)
                };
            }
            index = binding.alias as usize;
        }
        Err(Error::Reference)
    }
    pub(super) fn predeclare(
        &mut self,
        e: &Engine<'_>,
        name: Span,
        constant: bool,
    ) -> Result<usize, Error> {
        if self.own_binding(e, self.scope, name).is_some() {
            return Err(Error::Syntax);
        }
        self.bind(e, name, Value::Uninitialized, constant)?;
        let id = self.bound - 1;
        Ok(id)
    }
    pub(super) fn instantiate_lexicals(
        &mut self,
        e: &mut Engine<'_>,
        mut id: u16,
    ) -> Result<(), Error> {
        self.prepared_scopes[self.scope as usize] = true;
        while id != NONE {
            self.tick()?;
            let wrapper = self.ast[id as usize];
            let n = if wrapper.kind == EXPORT && wrapper.a != NONE {
                self.ast[wrapper.a as usize]
            } else {
                wrapper
            };
            if n.kind == DECL {
                let mut names = BindingNames::new(n);
                while let Some(name) = names.next(self.ast) {
                    self.tick()?;
                    let binding = self.predeclare(e, name, n.number != 0)?;
                    if matches!(n.d, DECL_FUNCTION | DECL_DEFAULT_FUNCTION)
                        && n.a != NONE
                        && self.ast[n.a as usize].kind == FUNCTION
                    {
                        self.bindings[binding].value = self.eval(e, n.a)?;
                    }
                }
            } else if n.kind == IMPORT {
                let mut name = n.a;
                while name != NONE {
                    self.predeclare(e, self.ast[name as usize].text, true)?;
                    name = self.ast[name as usize].next;
                }
            }
            id = wrapper.next;
        }
        Ok(())
    }
    fn export_binding(&mut self, e: &Engine<'_>, module: u16, name: Span) -> Result<usize, Error> {
        let m = self.modules[module as usize];
        let mut id = m.first;
        let mut found = None;
        while id != NONE {
            self.tick()?;
            let n = self.ast[id as usize];
            if n.kind == EXPORT {
                if n.a != NONE {
                    let mut names = BindingNames::new(self.ast[n.a as usize]);
                    while let Some(local) = names.next(self.ast) {
                        self.tick()?;
                        if e.text(local) == e.text(name) {
                            if found.is_some() {
                                return Err(Error::Syntax);
                            }
                            found = self.own_binding(e, m.scope, local);
                        }
                    }
                }
                let mut item = n.b;
                while item != NONE {
                    self.tick()?;
                    let exposed = self.ast[item as usize];
                    if e.text(exposed.text) == e.text(name) {
                        if found.is_some() {
                            return Err(Error::Syntax);
                        }
                        found = Some(
                            self.own_binding(e, m.scope, self.ast[exposed.a as usize].text)
                                .ok_or(Error::Reference)?,
                        );
                    }
                    item = exposed.next;
                }
            }
            id = n.next;
        }
        found.ok_or(Error::Reference)
    }
    fn validate_list(&mut self, e: &Engine<'_>, mut id: u16, params: u16) -> Result<(), Error> {
        while id != NONE {
            self.tick()?;
            let n = self.ast[id as usize];
            if n.kind == DECL {
                let mut names = BindingNames::new(n);
                while let Some(name) = names.next(self.ast) {
                    let mut other = n.next;
                    while other != NONE {
                        self.tick()?;
                        let candidate = self.ast[other as usize];
                        if candidate.kind == DECL {
                            let mut candidates = BindingNames::new(candidate);
                            while let Some(candidate) = candidates.next(self.ast) {
                                self.tick()?;
                                if e.text(candidate) == e.text(name) {
                                    return Err(Error::Syntax);
                                }
                            }
                        }
                        other = candidate.next;
                    }
                    let mut param = params;
                    while param != NONE {
                        self.tick()?;
                        if e.text(self.ast[param as usize].text) == e.text(name) {
                            return Err(Error::Syntax);
                        }
                        param = self.ast[param as usize].next;
                    }
                }
            }
            id = n.next;
        }
        Ok(())
    }
    pub fn link_module_graph(&mut self, e: &mut Engine<'_>, root: u16) -> Result<(), Error> {
        if root as usize >= self.module_count {
            return Err(Error::Modules);
        }
        self.operations = OPS;
        self.depth = 0;
        let bound = self.bound;
        let scopes = self.scope_count;
        let previous = self.scope;
        let mut reachable = [false; MODULES];
        reachable[root as usize] = true;
        let mut fresh = [false; MODULES];
        let result = (|| {
            for _ in 0..MODULES {
                for module in 0..self.module_count {
                    if !reachable[module] {
                        continue;
                    }
                    if self.modules[module].state == FAILED {
                        return Err(self.modules[module].error.unwrap_or(Error::Reference));
                    }
                    let mut after = NONE;
                    while let Some((import, _)) = self.next_module_import(module as u16, after) {
                        self.tick()?;
                        let target = self.ast[import as usize].b;
                        if target as usize >= self.module_count {
                            return Err(Error::Modules);
                        }
                        reachable[target as usize] = true;
                        after = import;
                    }
                }
            }
            for module in 0..self.module_count {
                if !reachable[module] || self.modules[module].state != PREPARED {
                    continue;
                }
                fresh[module] = true;
                let m = self.modules[module];
                for id in m.start..m.end {
                    let n = self.ast[id as usize];
                    if n.kind == BLOCK {
                        self.validate_list(e, n.a, NONE)?;
                    }
                    if n.kind == FUNCTION {
                        self.validate_list(e, n.b, n.a)?;
                    }
                    let body = match n.kind {
                        IF | WHILE => n.b,
                        FOR => n.d,
                        _ => NONE,
                    };
                    if body != NONE && self.ast[body as usize].kind == DECL {
                        return Err(Error::Syntax);
                    }
                    if n.kind == IF && n.c != NONE && self.ast[n.c as usize].kind == DECL {
                        return Err(Error::Syntax);
                    }
                }
                self.scope = self.new_scope(0, true)?;
                self.modules[module].scope = self.scope;
                self.instantiate_lexicals(e, m.first)?;
            }
            for module in 0..self.module_count {
                if !fresh[module] {
                    continue;
                }
                let m = self.modules[module];
                let mut id = m.first;
                while id != NONE {
                    let n = self.ast[id as usize];
                    if n.kind == IMPORT {
                        let mut name = n.a;
                        while name != NONE {
                            self.tick()?;
                            let item = self.ast[name as usize];
                            let target =
                                self.export_binding(e, n.b, self.ast[item.a as usize].text)?;
                            let binding = self
                                .own_binding(e, m.scope, item.text)
                                .ok_or(Error::Reference)?;
                            self.bindings[binding].alias = target as u16;
                            name = item.next;
                        }
                    } else if n.kind == EXPORT {
                        if n.a != NONE {
                            let mut names = BindingNames::new(self.ast[n.a as usize]);
                            while let Some(name) = names.next(self.ast) {
                                self.tick()?;
                                self.export_binding(e, module as u16, name)?;
                            }
                        }
                        let mut name = n.b;
                        while name != NONE {
                            self.export_binding(e, module as u16, self.ast[name as usize].text)?;
                            name = self.ast[name as usize].next;
                        }
                    }
                    id = n.next;
                }
            }
            // Resolve alias-only cycles before any module body can run.
            for binding in bound..self.bound {
                let mut index = binding;
                for depth in 0..BINDINGS {
                    self.tick()?;
                    if self.bindings[index].alias == NONE {
                        break;
                    }
                    if depth == BINDINGS - 1 {
                        return Err(Error::Reference);
                    }
                    index = self.bindings[index].alias as usize;
                }
            }
            Ok(())
        })();
        self.scope = previous;
        if let Err(error) = result {
            self.bound = bound;
            self.scope_count = scopes;
            for module in 0..self.module_count {
                if fresh[module] {
                    self.modules[module].scope = NONE;
                }
            }
            self.modules[root as usize].state = FAILED;
            self.modules[root as usize].error = Some(error);
            return Err(error);
        }
        for module in 0..self.module_count {
            if fresh[module] {
                self.modules[module].state = LINKED;
            }
        }
        Ok(())
    }
    pub fn evaluate_module(&mut self, e: &mut Engine<'_>, root: u16) -> Result<(), Error> {
        if let Some(error) = self.promise_fault {
            return Err(error);
        }
        if root as usize >= self.module_count {
            return Err(Error::Modules);
        }
        if self.modules[root as usize].state == EVALUATED {
            return Ok(());
        }
        if self.modules[root as usize].state == FAILED {
            return Err(self.modules[root as usize]
                .error
                .unwrap_or(Error::Reference));
        }
        if self.modules[root as usize].state != LINKED {
            return Err(Error::Modules);
        }
        let mut stack = [NONE; MODULES];
        let mut imports = [NONE; MODULES];
        let mut depth = 1;
        stack[0] = root;
        self.modules[root as usize].state = EVALUATING;
        let result = (|| {
            while depth != 0 {
                let module = stack[depth - 1];
                if let Some((import, _)) = self.next_module_import(module, imports[depth - 1]) {
                    imports[depth - 1] = import;
                    let target = self.ast[import as usize].b;
                    match self.modules[target as usize].state {
                        LINKED => {
                            if depth == MODULES {
                                return Err(Error::Modules);
                            }
                            self.modules[target as usize].state = EVALUATING;
                            stack[depth] = target;
                            imports[depth] = NONE;
                            depth += 1;
                        }
                        EVALUATING | EVALUATED => {}
                        FAILED => {
                            return Err(self.modules[target as usize]
                                .error
                                .unwrap_or(Error::Reference))
                        }
                        _ => return Err(Error::Modules),
                    }
                    continue;
                }
                let previous = self.scope;
                self.scope = self.modules[module as usize].scope;
                self.operations = OPS;
                self.depth = 0;
                let evaluated = self.statements(e, self.modules[module as usize].first);
                self.scope = previous;
                if evaluated?.is_some() {
                    return Err(Error::Syntax);
                }
                self.modules[module as usize].state = EVALUATED;
                depth -= 1;
            }
            Ok(())
        })();
        let checkpoint = self.checkpoint(e);
        let result = result.and(checkpoint);
        if let Err(error) = result {
            for &module in &stack[..depth] {
                self.modules[module as usize].state = FAILED;
                self.modules[module as usize].error = Some(error);
            }
        }
        result
    }
}
