//! Intrinsic promises share the object/property arenas; only the FIFO lives in Vm.
use super::*;

pub const PROMISES: usize = 16;
pub const REACTIONS: usize = 16;
pub const JOBS: usize = 8;
const DATA: u16 = 0x4000;
const REACTION: u16 = 0x2000;
const ADOPT: u16 = 0x1000;
const QUEUED: u16 = 0x4000;
const FULFILLED: u16 = 1;
const REJECTED: u16 = 2;
const LOCKED: u16 = 4;
const HANDLED: u16 = 8;
const REPORTED: u16 = 16;
const NOTIFIED: u16 = 32;
const LATE_NOTIFIED: u16 = 64;

fn reaction(owner: u16) -> bool {
    owner & 0xa000 == REACTION
}
pub(super) fn callable(value: Value) -> bool {
    matches!(value, Value::Function(..) | Value::Resolver(..))
        || matches!(value, Value::Builtin(n, _) if n != 50 && n != 51)
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::engine::tests::{script, with_engine};

    fn value(e: &Engine<'_>, vm: &Vm<'_>, name: &str) -> Value {
        vm.bindings[..vm.bound]
            .iter()
            .find(|b| e.text(b.name) == name)
            .unwrap()
            .value
    }

    #[test]
    fn executors_are_sync_and_reactions_fifo_without_inline_calls() {
        with_engine(|e, vm| {
            script(e, vm, b"let order='S';new Promise(r=>{order+='E';r(1);order+='R';}).then(v=>{order+=v;Promise.resolve().then(()=>order+='N');});Promise.resolve().then(()=>order+='B').then(()=>order+='C');order+='T';").unwrap();
            let Value::String(s) = value(e, vm, "order") else {
                panic!("string")
            };
            assert_eq!(e.text(s), "SERT1BNC");
            assert_eq!(vm.job_count, 0);
            assert!(!vm.properties.iter().any(|p| reaction(p.owner)));
        });
    }

    #[test]
    fn intrinsic_adoption_has_real_assimilation_jobs_and_one_shot_resolution() {
        with_engine(|e, vm| {
            script(e, vm, b"let log='';let ready=Promise.resolve(1);let adopted=Promise.resolve().then(()=>ready);Promise.resolve().then(()=>log+='A').then(()=>log+='B').then(()=>log+='C');adopted.then(()=>log+='D');").unwrap();
            let Value::String(s) = value(e, vm, "log") else {
                panic!("string")
            };
            assert_eq!(e.text(s), "ABCD");
        });
        with_engine(|e, vm| {
            script(e, vm, b"let ra;let rb;let reject;let got=0;let a=new Promise((r,j)=>{ra=r;reject=j;});let b=new Promise(r=>rb=r);a.then(v=>got=v);ra(b);reject(9);ra(10);rb(3);let same=Promise.resolve(a)===a;").unwrap();
            assert_eq!(value(e, vm, "got"), Value::Number(3));
            assert_eq!(value(e, vm, "same"), Value::Bool(true));
        });
    }

    #[test]
    fn pending_callbacks_results_and_resolvers_root_creator_environments() {
        with_engine(|e, vm| {
            script(e, vm, b"let got=0;function create(){let x=7;return new Promise(resolve=>setTimeout(()=>resolve(x),1));}create().then(x=>got=x);").unwrap();
            assert_eq!(value(e, vm, "got"), Value::Number(0));
            vm.pump(e, 1).unwrap();
            assert_eq!(value(e, vm, "got"), Value::Number(7));
        });
        for source in [
            &b"let got=0;function create(){let x=8;Promise.resolve().then(()=>got=x);}create();"[..],
            &b"let got=0;function create(){let x=8;return Promise.resolve(()=>x);}create().then(f=>got=f());"[..],
        ] {
            with_engine(|e, vm| {
                script(e, vm, source).unwrap();
                assert_eq!(value(e, vm, "got"), Value::Number(8));
            });
        }
    }

    #[test]
    fn jobs_drain_between_timers_and_new_timers_wait_for_the_next_turn() {
        with_engine(|e, vm| {
            script(e, vm, b"let order='';setTimeout(()=>{order+='A';Promise.resolve().then(()=>{order+='B';setTimeout(()=>order+='D',0);});},0);setTimeout(()=>order+='C',0);").unwrap();
            vm.pump(e, 0).unwrap();
            let Value::String(s) = value(e, vm, "order") else {
                panic!("string")
            };
            assert_eq!(e.text(s), "ABC");
            vm.pump(e, 0).unwrap();
            let Value::String(s) = value(e, vm, "order") else {
                panic!("string")
            };
            assert_eq!(e.text(s), "ABCD");
        });
    }

    #[test]
    fn rejection_forwarding_handler_errors_self_resolution_and_unsupported_thenables() {
        for (source, expected) in [
            (&b"let got='';Promise.reject('reason').then().catch(e=>got=e);"[..], "reason"),
            (&b"let got='';Promise.resolve().then(()=>missing()).catch(e=>got=e.name);"[..], "ReferenceError"),
            (&b"let got='';let resolve;let p=new Promise(r=>resolve=r);resolve(p);p.catch(e=>got=e.name);"[..], "TypeError"),
            (&b"let got='';let called=0;Promise.resolve({then:r=>{called++;r(1);}}).catch(e=>got=e.name);if(called!==0){missing();}"[..], "UnsupportedError"),
            (&b"let got='';new Promise(r=>{r('first');missing();}).then(v=>got=v);"[..], "first"),
        ] {
            with_engine(|e, vm| {
                script(e, vm, source).unwrap();
                let Value::String(s) = value(e, vm, "got") else { panic!("string") };
                assert_eq!(e.text(s), expected);
            });
        }
    }

    #[test]
    fn unhandled_and_late_handler_notices_are_observable_once() {
        with_engine(|e, vm| {
            assert_eq!(
                script(e, vm, b"let p=Promise.reject(7);"),
                Err(Error::Rejection)
            );
            assert_eq!(vm.take_promise_rejection(), Some((Value::Number(7), false)));
            assert_eq!(vm.take_promise_rejection(), None);
            script(e, vm, b"let got=0;p.catch(e=>got=e);").unwrap();
            assert_eq!(value(e, vm, "got"), Value::Number(7));
            assert_eq!(vm.take_promise_rejection(), Some((Value::Number(7), true)));
            assert_eq!(vm.take_promise_rejection(), None);
        });
        with_engine(|e, vm| {
            script(
                e,
                vm,
                b"let got=0;setTimeout(()=>Promise.reject(1),0);setTimeout(()=>got=2,0);",
            )
            .unwrap();
            assert_eq!(vm.pump(e, 0), Err(Error::Rejection));
            assert_eq!(value(e, vm, "got"), Value::Number(2));
        });
    }

    #[test]
    fn navigation_retires_capabilities_jobs_timers_and_errors() {
        with_engine(|e, vm| {
            script(
                e,
                vm,
                b"let resolver;let p=new Promise(r=>resolver=r);setTimeout(()=>resolver(1),1);",
            )
            .unwrap();
            let old = value(e, vm, "resolver");
            vm.reset();
            script(e, vm, b"let p=new Promise(r=>{});let got=0;").unwrap();
            assert_eq!(vm.call(e, old, &[Value::Number(9)]), Err(Error::Stale));
            vm.pump(e, 1).unwrap();
            let Value::Promise(id, _) = value(e, vm, "p") else {
                panic!("promise")
            };
            assert_eq!(vm.objects[id as usize].length & 3, 0);
            assert_eq!(vm.job_count, 0);
        });
    }

    #[test]
    fn capacity_and_operation_failures_are_not_success_or_replayed_jobs() {
        with_engine(|e, vm| {
            assert_eq!(
                script(
                    e,
                    vm,
                    b"let ps=[];for(let i=0;i<17;i++){ps.push(Promise.resolve(i));}"
                ),
                Err(Error::Promises)
            );
        });
        with_engine(|e, vm| {
            assert_eq!(script(e, vm, b"let resolve;let p=new Promise(r=>resolve=r);for(let i=0;i<9;i++){p.then(()=>{});}resolve(1);"), Err(Error::Jobs));
            let Value::Promise(id, _) = value(e, vm, "p") else {
                panic!("promise")
            };
            assert_eq!(vm.objects[id as usize].length & 3, 0);
            assert_eq!(
                vm.properties.iter().filter(|p| reaction(p.owner)).count(),
                9
            );
            assert_eq!(vm.checkpoint(e), Err(Error::Jobs));
            vm.reset();
            script(e, vm, b"let got=0;Promise.resolve(1).then(x=>got=x);").unwrap();
            assert_eq!(value(e, vm, "got"), Value::Number(1));
        });
        with_engine(|e, vm| {
            assert_eq!(script(e, vm, b"let resolve;let p=new Promise(r=>resolve=r);let ps=[];for(let i=0;i<15;i++){ps.push(p.then());}resolve(ps[0]);p.then();"), Err(Error::Reactions));
        });
        with_engine(|e, vm| {
            assert_eq!(script(e, vm, b"let got=0;let later=0;Promise.resolve().then(()=>{while(true){got++;}});Promise.resolve().then(()=>later=1);"), Err(Error::Operations));
            assert_eq!(value(e, vm, "later"), Value::Number(0));
            assert_eq!(vm.job_count, 1);
            let got = value(e, vm, "got");
            assert_eq!(vm.checkpoint(e), Err(Error::Operations));
            assert_eq!(value(e, vm, "got"), got);
        });
        with_engine(|e, vm| {
            e.parse(b"<button id='go'>Go</button>", false, |_| None)
                .unwrap();
            assert_eq!(script(e, vm, b"let p=Promise.resolve();let seen=0;document.getElementById('go').onclick=()=>seen=99;let failed=p.then(()=>{for(let i=0;i<9;i++){p.then(()=>seen++);}});"), Err(Error::Jobs));
            let Value::Promise(id, _) = value(e, vm, "failed") else {
                panic!("promise")
            };
            assert_eq!(vm.objects[id as usize].length & 3, REJECTED);
            assert_eq!(
                vm.properties[vm.promise_data(id).unwrap()].value,
                Value::Exception(Error::Jobs)
            );
            assert_eq!(vm.job_count, JOBS);
            assert_eq!(vm.checkpoint(e), Err(Error::Jobs));
            let node = e.find_id("go").unwrap();
            assert_eq!(
                vm.callback(e, e.nodes[node as usize].callback, node),
                Err(Error::Jobs)
            );
            assert_eq!(value(e, vm, "seen"), Value::Number(0));
        });
    }
    #[test]
    fn microtasks_do_not_inherit_a_native_media_gesture() {
        with_engine(|e, vm| {
            e.parse(
                b"<video src='https://example.org/a.mpg'></video>",
                false,
                |_| None,
            )
            .unwrap();
            let source = e.store_script(b"let message='';Promise.resolve().then(()=>document.querySelector('video').play()).catch(e=>message=e.message);").unwrap();
            vm.run_user_script(e, source).unwrap();
            let Value::String(message) = value(e, vm, "message") else {
                panic!("string")
            };
            assert_eq!(e.text(message), Error::Gesture.message());
            while let Some(action) = vm.take_media_action() {
                assert_ne!(action.kind, crate::engine::media::MediaActionKind::Play);
            }
        });
    }
}

impl Vm<'_> {
    fn promise_data(&self, id: u16) -> Result<usize, Error> {
        self.properties
            .iter()
            .position(|p| p.owner == DATA | id)
            .ok_or(Error::Stale)
    }
    pub(super) fn promise_id(&self, id: u16, generation: u32) -> Result<(), Error> {
        if generation != self.generation || id as usize >= self.object_count {
            return Err(Error::Stale);
        }
        self.promise_data(id).map(|_| ())
    }
    fn promise_record(&mut self, owner: u16, key: Value, value: Value) -> Result<usize, Error> {
        let index = self
            .properties
            .iter()
            .position(|p| p.owner == NONE)
            .ok_or(Error::Properties)?;
        let order = self.next_property;
        self.next_property = order.checked_add(1).ok_or(Error::Properties)?;
        self.properties[index] = Property {
            owner,
            key,
            value,
            order,
        };
        Ok(index)
    }
    pub(super) fn new_promise(&mut self) -> Result<Value, Error> {
        if self.promise_count == PROMISES {
            return Err(Error::Promises);
        }
        if self.object_count == OBJECTS {
            return Err(Error::Objects);
        }
        let id = self.object_count as u16;
        self.promise_record(DATA | id, Value::Undefined, Value::Undefined)?;
        self.objects[id as usize] = Object::EMPTY;
        self.object_count += 1;
        self.promise_count += 1;
        Ok(Value::Promise(id, self.generation))
    }
    fn enqueue_job(&mut self, index: usize) -> Result<(), Error> {
        if self.job_count == JOBS {
            self.promise_fault = Some(Error::Jobs);
            return Err(Error::Jobs);
        }
        self.jobs[(self.job_head + self.job_count) % JOBS] = index as u16;
        self.job_count += 1;
        self.properties[index].owner |= QUEUED;
        Ok(())
    }
    fn abort_job(&mut self, child: u16, error: Error) -> Result<(), Error> {
        let data = self.promise_data(child)?;
        self.properties[data].value = Value::Exception(error);
        self.objects[child as usize].length =
            (self.objects[child as usize].length & !3) | LOCKED | REJECTED;
        self.promise_fault = Some(error);
        Err(error)
    }
    pub(super) fn add_reaction(
        &mut self,
        source: u16,
        child: u16,
        yes: Value,
        no: Value,
        adopt: bool,
    ) -> Result<(), Error> {
        if self.properties.iter().filter(|p| reaction(p.owner)).count() == REACTIONS {
            return Err(Error::Reactions);
        }
        let settled = self.objects[source as usize].length & 3 != 0;
        if settled && self.job_count == JOBS {
            self.promise_fault = Some(Error::Jobs);
            return Err(Error::Jobs);
        }
        let owner = REACTION | source | (child << 6) | if adopt { ADOPT } else { 0 };
        let index = self.promise_record(owner, yes, no)?;
        self.objects[source as usize].length |= HANDLED;
        if settled {
            self.enqueue_job(index)?;
        }
        Ok(())
    }
    fn assimilate(&mut self, source: u16, child: u16) -> Result<(), Error> {
        if self.properties.iter().filter(|p| reaction(p.owner)).count() == REACTIONS {
            return Err(Error::Reactions);
        }
        if self.job_count == JOBS {
            self.promise_fault = Some(Error::Jobs);
            return Err(Error::Jobs);
        }
        let index = self.promise_record(
            REACTION | ADOPT | source | (child << 6),
            Value::Bool(false),
            Value::Undefined,
        )?;
        self.enqueue_job(index)
    }
    fn settle_promise(&mut self, id: u16, value: Value, reject: bool) -> Result<(), Error> {
        let needed = self
            .properties
            .iter()
            .filter(|p| reaction(p.owner) && p.owner & 63 == id && p.owner & QUEUED == 0)
            .count();
        if self.job_count + needed > JOBS {
            self.promise_fault = Some(Error::Jobs);
            return Err(Error::Jobs);
        }
        let data = self.promise_data(id)?;
        self.properties[data].value = value;
        self.objects[id as usize].length |= if reject { REJECTED } else { FULFILLED };
        let mut after = 0;
        while let Some(index) = self
            .properties
            .iter()
            .enumerate()
            .filter(|(_, p)| {
                reaction(p.owner) && p.owner & 63 == id && p.owner & QUEUED == 0 && p.order > after
            })
            .min_by_key(|(_, p)| p.order)
            .map(|(i, _)| i)
        {
            after = self.properties[index].order;
            self.enqueue_job(index)?;
        }
        Ok(())
    }
    #[inline(never)]
    fn promise_value(&self, e: &Engine<'_>, value: Value) -> Result<(), Error> {
        match value {
            Value::Object(id) => {
                if self.properties.iter().any(|p| {
                    p.owner == id
                        && matches!(p.key, Value::String(s) if e.text(s) == "then")
                        && callable(p.value)
                }) {
                    return Err(Error::Unsupported);
                }
                Ok(())
            }
            Value::Dom(_)
            | Value::Document
            | Value::Style(_)
            | Value::NodeList(_)
            | Value::ClassList(_)
            | Value::Event(..)
            | Value::Builtin(80 | 81, _) => Err(Error::Unsupported),
            _ => Ok(()),
        }
    }
    pub(super) fn resolve_promise(
        &mut self,
        e: &Engine<'_>,
        id: u16,
        generation: u32,
        value: Value,
        reject: bool,
    ) -> Result<(), Error> {
        self.promise_id(id, generation)?;
        if let Some(error) = self.promise_fault {
            return Err(error);
        }
        if self.objects[id as usize].length & LOCKED != 0 {
            return Ok(());
        }
        self.objects[id as usize].length |= LOCKED;
        if reject {
            return self.settle_promise(id, value, true);
        }
        if let Value::Promise(source, epoch) = value {
            if source == id && epoch == generation {
                return self.settle_promise(id, Value::Exception(Error::Type), true);
            }
            if let Err(error) = self.promise_id(source, epoch) {
                return self.settle_promise(id, Value::Exception(error), true);
            }
            if let Err(error) = self.assimilate(source, id) {
                self.promise_fault = Some(error);
                return Err(error);
            }
            return Ok(());
        }
        match self.promise_value(e, value) {
            Ok(()) => self.settle_promise(id, value, false),
            Err(error) => self.settle_promise(id, Value::Exception(error), true),
        }
    }
    #[inline(never)]
    pub(super) fn construct_promise(
        &mut self,
        e: &mut Engine<'_>,
        executor: Value,
    ) -> Result<Value, Error> {
        if !callable(executor) {
            return Err(Error::Type);
        }
        let promise = self.new_promise()?;
        let Value::Promise(id, generation) = promise else {
            return Err(Error::Type);
        };
        let result = self.call(
            e,
            executor,
            &[
                Value::Resolver(id, generation, false),
                Value::Resolver(id, generation, true),
            ],
        );
        if let Err(error) = result {
            self.resolve_promise(e, id, generation, Value::Exception(error), true)?;
        }
        Ok(promise)
    }
    #[inline(never)]
    pub(super) fn call_promise(
        &mut self,
        e: &mut Engine<'_>,
        method: u8,
        id: u16,
        args: &[Value],
    ) -> Result<Value, Error> {
        let first = args.first().copied().unwrap_or(Value::Undefined);
        if method == 67 {
            if let Value::Promise(source, epoch) = first {
                self.promise_id(source, epoch)?;
                return Ok(first);
            }
        }
        if method == 67 || method == 68 {
            let result = self.new_promise()?;
            let Value::Promise(child, epoch) = result else {
                return Err(Error::Type);
            };
            self.resolve_promise(e, child, epoch, first, method == 68)?;
            return Ok(result);
        }
        self.promise_id(id, self.generation)?;
        if self.properties.iter().filter(|p| reaction(p.owner)).count() == REACTIONS {
            return Err(Error::Reactions);
        }
        if self.objects[id as usize].length & 3 != 0 && self.job_count == JOBS {
            self.promise_fault = Some(Error::Jobs);
            return Err(Error::Jobs);
        }
        if self.properties.iter().filter(|p| p.owner == NONE).count() < 2 {
            return Err(Error::Properties);
        }
        let child = self.new_promise()?;
        let Value::Promise(target, _) = child else {
            return Err(Error::Type);
        };
        let (yes, no) = if method == 65 {
            (first, args.get(1).copied().unwrap_or(Value::Undefined))
        } else {
            (Value::Undefined, first)
        };
        self.add_reaction(id, target, yes, no, false)?;
        Ok(child)
    }
    #[inline(never)]
    pub(super) fn promise_member(
        &mut self,
        e: &mut Engine<'_>,
        base: Value,
        name: Span,
    ) -> Result<Value, Error> {
        if let Value::Promise(id, epoch) = base {
            self.promise_id(id, epoch)?;
            return Err(Error::Unsupported);
        }
        let Value::Exception(error) = base else {
            return Err(Error::Type);
        };
        let text = match e.text(name) {
            "message" => error.message(),
            "name" => match error {
                Error::Type => "TypeError",
                Error::Reference => "ReferenceError",
                Error::Unsupported => "UnsupportedError",
                Error::Stale => "StaleCapabilityError",
                _ => "RangeError",
            },
            _ => return Err(Error::Unsupported),
        };
        Ok(Value::String(
            e.store(text.as_bytes()).map_err(|_| Error::String)?,
        ))
    }
    /// Drain at an outer host boundary, without resetting the task's operation budget.
    pub fn checkpoint(&mut self, e: &mut Engine<'_>) -> Result<(), Error> {
        if let Some(error) = self.promise_fault {
            return Err(error);
        }
        while self.job_count != 0 {
            if let Err(error) = self.tick() {
                self.promise_fault = Some(error);
                return Err(error);
            }
            let index = self.jobs[self.job_head] as usize;
            self.jobs[self.job_head] = NONE;
            self.job_head = (self.job_head + 1) % JOBS;
            self.job_count -= 1;
            let record = self.properties[index];
            let source = record.owner & 63;
            let child = (record.owner >> 6) & 63;
            if record.owner & ADOPT != 0 && record.key == Value::Bool(false) {
                self.properties[index] = Property::EMPTY;
                self.add_reaction(source, child, Value::Bool(true), Value::Undefined, true)?;
                continue;
            }
            let reject = self.objects[source as usize].length & 3 == REJECTED;
            let value = self.properties[self.promise_data(source)?].value;
            let handler = if reject { record.value } else { record.key };
            if let Value::Resume(slot, ticket) = handler {
                self.properties[index] = Property::EMPTY;
                if let Err(error) = self.resume_async(e, slot, ticket, value, reject) {
                    return self.abort_job(child, error);
                }
                continue;
            }
            if record.owner & ADOPT != 0 {
                self.properties[index] = Property::EMPTY;
                self.settle_promise(child, value, reject)?;
                continue;
            }
            let result = if callable(handler) {
                self.call(e, handler, &[value])
            } else if reject {
                self.properties[index] = Property::EMPTY;
                self.resolve_promise(e, child, self.generation, value, true)?;
                continue;
            } else {
                Ok(value)
            };
            self.properties[index] = Property::EMPTY;
            match result {
                Ok(value) => {
                    if let Err(error) =
                        self.resolve_promise(e, child, self.generation, value, false)
                    {
                        return self.abort_job(child, error);
                    }
                }
                Err(error) => {
                    if error == Error::Operations || self.promise_fault.is_some() {
                        return self.abort_job(child, error);
                    }
                    self.resolve_promise(e, child, self.generation, Value::Exception(error), true)?;
                    if error == Error::Operations {
                        self.promise_fault = Some(error);
                        return Err(error);
                    }
                }
            }
        }
        let mut unhandled = false;
        for property in self.properties.iter() {
            if property.owner & 0xffc0 == DATA {
                let state = &mut self.objects[(property.owner & 63) as usize].length;
                if *state & 3 == REJECTED && *state & (HANDLED | REPORTED) == 0 {
                    *state |= REPORTED;
                    unhandled = true;
                }
            }
        }
        if unhandled {
            Err(Error::Rejection)
        } else {
            Ok(())
        }
    }
    pub(super) fn task_checkpoint(
        &mut self,
        e: &mut Engine<'_>,
        rejected: &mut bool,
    ) -> Result<(), Error> {
        match self.checkpoint(e) {
            Err(Error::Rejection) => {
                *rejected = true;
                Ok(())
            }
            result => result,
        }
    }
    /// Each rejection/late-handler notice is delivered once; reasons remain rooted.
    pub fn take_promise_rejection(&mut self) -> Option<(Value, bool)> {
        for property in self.properties.iter() {
            if property.owner & 0xffc0 != DATA {
                continue;
            }
            let state = &mut self.objects[(property.owner & 63) as usize].length;
            if *state & REPORTED != 0 && *state & NOTIFIED == 0 {
                *state |= NOTIFIED;
                return Some((property.value, false));
            }
            if *state & (REPORTED | HANDLED) == REPORTED | HANDLED && *state & LATE_NOTIFIED == 0 {
                *state |= LATE_NOTIFIED;
                return Some((property.value, true));
            }
        }
        None
    }
}
