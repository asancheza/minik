//! Flat async bodies suspend only at complete statement boundaries.
use super::*;

pub(super) const AWAIT: u8 = 37;

#[derive(Clone, Copy)]
pub(super) struct Activation {
    epoch: u32,
    ticket: u32,
    pub env: u16,
    cursor: u16,
    target: u16,
    result: u16,
    scopes: u16,
    bindings: u16,
    mode: u8,
    state: u8,
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::engine::tests::{script, with_engine};

    fn value(e: &Engine<'_>, v: &Vm<'_>, name: &str) -> Value {
        v.bindings[..v.bound]
            .iter()
            .find(|b| e.text(b.name) == name)
            .unwrap()
            .value
    }
    fn text(e: &Engine<'_>, v: &Vm<'_>, name: &str) -> std::string::String {
        let Value::String(s) = value(e, v, name) else {
            panic!("string")
        };
        e.text(s).into()
    }
    #[test]
    fn prefix_once_sequential_await_and_fifo() {
        with_engine(|e, v| {
            script(e,v,b"let log='';let calls=0;async function f(x){log+='P';calls++;const y=await x;log+=y;await Promise.resolve();log+='R';return y+1;}let p=f(3);log+='S';p.then(x=>log+=x);Promise.resolve().then(()=>log+='B');").unwrap();
            assert_eq!(text(e, v, "log"), "PS3BR4");
            assert_eq!(value(e, v, "calls"), Value::Number(1));
            assert!(v.activations.iter().all(|a| !a.live()));
        });
    }
    #[test]
    fn pending_interleaved_creators_and_result_closures() {
        with_engine(|e, v| {
            script(e,v,b"let log='';function make(x){async function f(){const y=await new Promise(r=>setTimeout(()=>r(x),1));return ()=>y;}return f();}let a=make(7);let b=make(8);a.then(f=>log+=f());b.then(f=>log+=f());").unwrap();
            assert_eq!(text(e, v, "log"), "");
            assert!(v.activations.iter().all(|a| a.live()));
            v.pump(e, 1).unwrap();
            assert_eq!(text(e, v, "log"), "78");
            assert!(v.activations.iter().all(|a| !a.live()));
        });
    }
    #[test]
    fn rejection_identity_final_adoption_and_self_resolution() {
        with_engine(|e, v| {
            script(e,v,b"let reason={x:1};let same=false;async function f(){await Promise.reject(reason);missing();}f().catch(e=>same=e===reason);let out=0;async function g(){return Promise.resolve(9);}g().then(v=>out=v);let own;async function h(){await 1;return own;}own=h();let name='';own.catch(e=>name=e.name);").unwrap();
            assert_eq!(value(e, v, "same"), Value::Bool(true));
            assert_eq!(value(e, v, "out"), Value::Number(9));
            assert_eq!(text(e, v, "name"), "TypeError");
        });
    }
    #[test]
    fn tdz_const_and_runtime_errors_reject_real_promises() {
        with_engine(|e, v| {
            script(e,v,b"let name='';async function f(){const x=await x;return x;}f().catch(e=>name=e.name);let other='';async function g(){const x=await 1;x=2;}g().catch(e=>other=e.name);").unwrap();
            assert_eq!(text(e, v, "name"), "ReferenceError");
            assert_eq!(text(e, v, "other"), "TypeError");
        });
    }
    #[test]
    fn unsupported_forms_fail_before_effects() {
        for source in [
            "async function f(x=1){}",
            "async function f(x,x){}",
            "async\nfunction f(){}",
            "async function f(...x){}",
            "async function f(){if(false){await 1;}}",
            "async function f(){while(false){}}",
            "async function f(){let x=1+(await 2);}",
            "async function f(){return (await 1).x;}",
            "async function f(){x=await 1;}",
            "async function f(){var x=await 1;}",
            "async function f(){try{}catch{}}",
            "async function f(){await import('x');}",
            "let f=async()=>1;",
            "async function f(){let {x}=await 1;}",
            "async function f(){let await=1;}",
            "async function f(){let x={await};}",
            "async function f(){return ()=>await 1;}",
        ] {
            with_engine(|e, v| {
                let program = std::format!("let prior=1;{source}");
                assert!(script(e, v, program.as_bytes()).is_err(), "{source}");
                assert_eq!(script(e, v, b"prior;"), Err(Error::Reference), "{source}");
            });
        }
    }
    #[test]
    fn tickets_reject_aba_and_reset_and_capacity_is_explicit() {
        with_engine(|e, v| {
            script(e,v,b"let resolve;async function f(){return await new Promise(r=>resolve=r);}let p=f();").unwrap();
            let old = v.activations[0].ticket;
            script(e, v, b"resolve(1);").unwrap();
            script(e, v, b"let q=f();").unwrap();
            assert_ne!(old, v.activations[0].ticket);
            assert_eq!(
                v.resume_async(e, 0, old, Value::Number(9), false),
                Err(Error::Stale)
            );
            let current = v.activations[0].ticket;
            v.reset();
            assert_eq!(
                v.resume_async(e, 0, current, Value::Undefined, false),
                Err(Error::Stale)
            );
        });
        with_engine(|e, v| {
            assert_eq!(
                script(
                    e,
                    v,
                    b"let n=0;async function f(){n++;await new Promise(r=>{});}f();f();f();"
                ),
                Err(Error::Activations)
            );
            assert_eq!(value(e, v, "n"), Value::Number(2));
        });
    }
    #[test]
    fn no_await_is_sync_but_reactions_are_not_and_recursion_stays_bounded() {
        with_engine(|e, v| {
            script(e,v,b"let log='';async function f(){log+='A';return 3;}let p=f();log+='B';p.then(v=>log+=v);").unwrap();
            assert_eq!(text(e, v, "log"), "AB3");
        });
        with_engine(|e, v| {
            script(e,v,b"function deep(){return deep();}async function f(){await 1;return deep();}let name='';f().catch(e=>name=e.name);").unwrap();
            assert_eq!(text(e, v, "name"), "RangeError");
        });
    }
    #[test]
    fn ordinary_nested_function_defaults_keep_their_own_await_context() {
        with_engine(|e, v| {
            script(e,v,b"let await=7;let out=0;async function f(){return (function(a=await){return a;})();}f().then(x=>out=x);").unwrap();
            assert_eq!(value(e, v, "out"), Value::Number(7));
        });
    }
    #[test]
    fn async_arrows_and_anonymous_expressions_reuse_real_fifo_execution() {
        with_engine(|e, v| {
            script(e,v,b"let log='';let f=async x=>{log+='P';const y=await x;log+=y;await 1;return y+1;};let p=f(3);log+='S';p.then(x=>log+=x);Promise.resolve().then(()=>log+='B');").unwrap();
            assert_eq!(text(e, v, "log"), "PS3B4");
            let Value::Function(id, _, _) = value(e, v, "f") else {
                panic!("function")
            };
            assert_eq!(v.ast[id as usize].kind, ARROW);
            assert_eq!(v.ast[id as usize].c, 2);
        });
        with_engine(|e, v| {
            script(e,v,b"let log='';(async()=>{const x=await 4;return x;})().then(x=>log+=x);(async function(){return await 5;})().then(x=>log+=x);").unwrap();
            assert_eq!(text(e, v, "log"), "45");
        });
    }
    #[test]
    fn entry_creator_captures_lexical_arguments_and_preserves_identity() {
        with_engine(|e, v| {
            script(e,v,b"let log='';function make(x){let arguments=x;return async()=>{const y=await new Promise(r=>setTimeout(()=>r(1),1));return ()=>arguments+y;};}let a=make(7);let b=make(8);let distinct=a!==b;let alias=a;a().then(f=>log+=f());b().then(f=>log+=f());").unwrap();
            assert_eq!(value(e, v, "distinct"), Value::Bool(true));
            assert_eq!(value(e, v, "alias"), value(e, v, "a"));
            v.pump(e, 1).unwrap();
            assert_eq!(text(e, v, "log"), "89");
        });
    }
    #[test]
    fn async_identifier_and_ordinary_arrow_ambiguities_remain_ordinary() {
        with_engine(|e, v| {
            script(e,v,b"let async=function(x){return x+1;};async(1);let ordinary=async=>async+1;let out=0;let f=async(x)=>{return await x;};f(async(2)+ordinary(3)).then(x=>out=x);").unwrap();
            assert_eq!(value(e, v, "out"), Value::Number(7));
        });
    }
    #[test]
    fn unsupported_entry_headers_and_bodies_fail_before_effects() {
        for source in [
            "let f=async(x=1)=>{};",
            "let f=async(...x)=>{};",
            "let f=async x=>x;",
            "let f=async(x)=>{if(false){await 1;}};",
            "let f=async()=>{return this;};",
            "let f=async function named(){};",
            "let f=async function(x=1){};",
            "let f=async\n(x)=>{};",
            "let f=async x\n=>{};",
            "let f=async(x)\n=>{};",
            "let f=async /*\n*/ x=>{};",
            "let f=async(await)=>{};",
        ] {
            with_engine(|e, v| {
                let source = std::format!("let prior=1;{source}");
                assert!(script(e, v, source.as_bytes()).is_err(), "{source}");
                assert_eq!(script(e, v, b"prior;"), Err(Error::Reference));
            });
        }
        with_engine(|e, v| {
            script(e,v,b"let name='';let f=async()=>{await 1;return arguments;};f().catch(e=>name=e.name);").unwrap();
            assert_eq!(text(e, v, "name"), "UnsupportedError");
        });
    }
    #[test]
    fn entry_tickets_limits_and_reset_reuse_the_same_safe_activation_pool() {
        with_engine(|e, v| {
            script(
                e,
                v,
                b"let resolve;let f=async()=>{return await new Promise(r=>resolve=r);};let p=f();",
            )
            .unwrap();
            let old = v.activations[0].ticket;
            script(e, v, b"resolve(1);let next=f();").unwrap();
            assert_eq!(
                v.resume_async(e, 0, old, Value::Number(9), false),
                Err(Error::Stale)
            );
            v.reset();
            assert_eq!(
                v.resume_async(e, 0, old, Value::Undefined, false),
                Err(Error::Stale)
            );
        });
        with_engine(|e, v| {
            assert_eq!(
                script(
                    e,
                    v,
                    b"let f=async function(){await new Promise(r=>{});};f();f();f();"
                ),
                Err(Error::Activations)
            );
        });
    }
}
impl Activation {
    pub const EMPTY: Self = Self {
        epoch: 0,
        ticket: 0,
        env: NONE,
        cursor: NONE,
        target: NONE,
        result: NONE,
        scopes: 0,
        bindings: 0,
        mode: 0,
        state: 0,
    };
    pub fn live(&self) -> bool {
        self.state != 0
    }
}

impl Parser<'_> {
    pub(super) fn async_header(&mut self) -> Result<u8, Error> {
        let at = self.at;
        let token = self.token;
        let result = (|| {
            self.advance()?;
            let next = self.token;
            let kind = if self.value() == "function" {
                1
            } else if self.value() == "(" && self.parenthesized_arrow_ahead()? {
                3
            } else if self.token.kind == 1 {
                self.advance()?;
                if self.value() == "=>" { 2 } else { 0 }
            } else {
                0
            };
            if kind != 0 {
                let begin = (token.text.start + token.text.len - self.base) as usize;
                let end = (next.text.start - self.base) as usize;
                if self.source[begin..end]
                    .chars()
                    .any(|c| matches!(c, '\n' | '\r' | '\u{2028}' | '\u{2029}'))
                {
                    return Err(Error::Unsupported);
                }
            }
            Ok(kind)
        })();
        self.at = at;
        self.token = token;
        result
    }

    pub(super) fn async_arrow(&mut self, minimum: u8, kind: u8) -> Result<u16, Error> {
        if minimum > 1 {
            return Err(Error::Syntax);
        }
        self.advance()?;
        let (first, defaults, end) = if kind == 3 {
            self.parameters()?
        } else {
            if self.identifier_keyword() || self.value() == "await" {
                return Err(Error::Syntax);
            }
            let text = self.token.text;
            self.advance()?;
            let first = self.add(Ast {
                kind: ID,
                text,
                ..Ast::EMPTY
            })?;
            (first, false, text)
        };
        self.arrow_body(first, defaults, end, true)
    }

    pub(super) fn async_function(&mut self) -> Result<u16, Error> {
        self.function_body(true)
    }
    pub(super) fn validate_async(
        &mut self,
        mut parameter: u16,
        mut id: u16,
        start: usize,
    ) -> Result<(), Error> {
        self.validate_parameters(parameter, id, false)?;
        let named_await = |span: Span| {
            let begin = (span.start - self.base) as usize;
            &self.source[begin..begin + span.len as usize] == "await"
        };
        while parameter != NONE {
            let n = self.ast[parameter as usize];
            if named_await(n.text) {
                return Err(Error::Syntax);
            }
            parameter = n.next;
        }
        while id != NONE {
            let n = self.ast[id as usize];
            if !matches!(n.kind, EXPR | RETURN | DECL)
                || n.kind == DECL && (n.d == DECL_ARRAY || named_await(n.text))
            {
                return Err(Error::Unsupported);
            }
            if n.a != NONE && self.ast[n.a as usize].kind == AWAIT {
                if n.kind == DECL && n.c != 1 {
                    return Err(Error::Unsupported);
                }
                self.ast[n.a as usize].c = 1;
            }
            id = n.next;
        }
        if self.ast[start..*self.count]
            .iter()
            .any(|n| n.kind == AWAIT && n.c != 1)
        {
            return Err(Error::Unsupported);
        }
        Ok(())
    }
}

impl Vm<'_> {
    #[inline(never)]
    pub(super) fn call_async(
        &mut self,
        e: &mut Engine<'_>,
        id: u16,
        env: u16,
        args: &[Value],
    ) -> Result<Value, Error> {
        let slot = self
            .activations
            .iter()
            .position(|a| !a.live())
            .ok_or(Error::Activations)?;
        let promise = self.new_promise()?;
        let Value::Promise(result, epoch) = promise else {
            return Err(Error::Type);
        };
        let previous = self.scope;
        self.activations[slot] = Activation {
            epoch,
            result,
            scopes: self.scope_count as u16,
            bindings: self.bound as u16,
            state: 1,
            ..Activation::EMPTY
        };
        let execution = (|| {
            self.scope = self.new_scope(env, true)?;
            self.activations[slot].env = self.scope;
            let n = self.ast[id as usize];
            let mut parameter = n.a;
            let mut index = 0;
            while parameter != NONE {
                self.tick()?;
                let p = self.ast[parameter as usize];
                self.bind(
                    e,
                    p.text,
                    args.get(index).copied().unwrap_or(Value::Undefined),
                    false,
                )?;
                parameter = p.next;
                index += 1;
            }
            self.prepare_body_vars(e, n.b, self.scope)?;
            self.prepare_lexicals(e, n.b)?;
            self.activations[slot].cursor = n.b;
            self.drive_async(e, slot)
        })();
        self.scope = previous;
        self.finish_async(e, slot, execution)?;
        Ok(promise)
    }

    #[inline(never)]
    fn drive_async(&mut self, e: &mut Engine<'_>, slot: usize) -> Result<Option<Value>, Error> {
        while self.activations[slot].cursor != NONE {
            self.tick()?;
            let id = self.activations[slot].cursor;
            let n = self.ast[id as usize];
            self.activations[slot].cursor = n.next;
            if n.a != NONE && self.ast[n.a as usize].kind == AWAIT {
                let value = self.eval(e, self.ast[n.a as usize].a)?;
                let normalized = self.call_promise(e, 67, 0, &[value])?;
                let Value::Promise(source, _) = normalized else {
                    return Err(Error::Type);
                };
                let target = if n.kind == DECL {
                    self.lookup(e, n.text)
                        .filter(|&i| self.bindings[i].scope == self.scope)
                        .ok_or(Error::Reference)? as u16
                } else {
                    NONE
                };
                let ticket = self.next_resume;
                self.next_resume = ticket.checked_add(1).ok_or(Error::Activations)?;
                let resume = Value::Resume(slot as u16, ticket);
                let a = &mut self.activations[slot];
                a.ticket = ticket;
                a.target = target;
                a.mode = if n.kind == RETURN {
                    2
                } else if n.kind == DECL {
                    1
                } else {
                    0
                };
                a.state = 2;
                let result = a.result;
                self.add_reaction(source, result, resume, resume, false)?;
                return Ok(None);
            }
            if let Some(value) = self.statement(e, id)? {
                return Ok(Some(value));
            }
        }
        Ok(Some(Value::Undefined))
    }

    fn retire_async(&mut self, e: &Engine<'_>, slot: usize) {
        let a = self.activations[slot];
        self.activations[slot] = Activation::EMPTY;
        self.reclaim_call(
            e,
            a.scopes as usize,
            a.bindings as usize,
            &Ok(Value::Undefined),
        );
    }

    fn finish_async(
        &mut self,
        e: &Engine<'_>,
        slot: usize,
        execution: Result<Option<Value>, Error>,
    ) -> Result<(), Error> {
        let a = self.activations[slot];
        let (value, reject) = match execution {
            Ok(None) => return Ok(()),
            Ok(Some(value)) => (value, false),
            Err(error) => (Value::Exception(error), true),
        };
        self.resolve_promise(e, a.result, a.epoch, value, reject)?;
        if execution == Err(Error::Operations) {
            self.promise_fault = Some(Error::Operations);
            return Err(Error::Operations);
        }
        self.retire_async(e, slot);
        Ok(())
    }

    #[inline(never)]
    pub(super) fn resume_async(
        &mut self,
        e: &mut Engine<'_>,
        slot: u16,
        ticket: u32,
        value: Value,
        reject: bool,
    ) -> Result<(), Error> {
        let slot = slot as usize;
        let a = *self.activations.get(slot).ok_or(Error::Stale)?;
        if a.epoch != self.generation || a.ticket != ticket || a.state != 2 {
            return Err(Error::Stale);
        }
        if reject {
            self.resolve_promise(e, a.result, a.epoch, value, true)?;
            self.retire_async(e, slot);
            return Ok(());
        }
        let previous = self.scope;
        self.scope = a.env;
        self.activations[slot].state = 1;
        let execution = (|| {
            if a.mode == 2 {
                return Ok(Some(value));
            }
            if a.mode == 1 {
                let binding = &mut self.bindings[a.target as usize];
                if binding.value != Value::Uninitialized {
                    return Err(Error::Reference);
                }
                binding.value = value;
            }
            self.drive_async(e, slot)
        })();
        self.scope = previous;
        self.finish_async(e, slot, execution)
    }
}
