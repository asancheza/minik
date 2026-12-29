use super::*;

// Tagged owners keep Set entries separate from own enumerable properties in the same arena.
const ENTRY: u16 = 0x8000;

impl Vm<'_> {
    fn same_value_zero(e: &Engine<'_>, left: Value, right: Value) -> bool {
        match (left, right) {
            (Value::String(a), Value::String(b)) => e.text(a) == e.text(b),
            (Value::Number(a), Value::Decimal(b)) | (Value::Decimal(b), Value::Number(a)) => {
                a as f64 == b
            }
            (Value::Decimal(a), Value::Decimal(b)) => a == b || a.is_nan() && b.is_nan(),
            _ => left == right,
        }
    }

    fn set_find(&mut self, e: &Engine<'_>, id: u16, value: Value) -> Result<Option<usize>, Error> {
        if matches!(
            value,
            Value::Uninitialized | Value::Builtin(..) | Value::Event(..) | Value::MediaError(_)
        ) {
            return Err(Error::Unsupported);
        }
        for index in 0..PROPERTIES {
            if self.properties[index].owner == id | ENTRY {
                self.tick()?;
                if Self::same_value_zero(e, self.properties[index].value, value) {
                    return Ok(Some(index));
                }
            }
        }
        Ok(None)
    }

    fn set_add(&mut self, e: &Engine<'_>, id: u16, value: Value) -> Result<(), Error> {
        if self.set_find(e, id, value)?.is_some() {
            return Ok(());
        }
        let slot = self
            .properties
            .iter()
            .position(|p| p.owner == NONE)
            .ok_or(Error::Properties)?;
        let order = self.next_property;
        self.next_property = order.checked_add(1).ok_or(Error::Properties)?;
        self.properties[slot] = Property {
            owner: id | ENTRY,
            key: Value::Undefined,
            value: match value {
                Value::Decimal(n) if n == 0.0 => Value::Number(0),
                value => value,
            },
            order,
        };
        self.objects[id as usize].length += 1;
        Ok(())
    }

    fn set_next(&mut self, id: u16, after: u32) -> Result<Option<usize>, Error> {
        self.tick()?;
        Ok(self
            .properties
            .iter()
            .enumerate()
            .filter(|(_, p)| p.owner == id | ENTRY && p.order > after)
            .min_by_key(|(_, p)| p.order)
            .map(|(index, _)| index))
    }

    #[inline(never)]
    pub(super) fn construct_set(
        &mut self,
        e: &mut Engine<'_>,
        source: Value,
    ) -> Result<Value, Error> {
        match source {
            Value::Null | Value::Undefined => {}
            Value::Object(id)
                if self.objects[id as usize].array || self.objects[id as usize].set => {}
            Value::String(span) if e.text(span).is_ascii() => {}
            _ => return Err(Error::Unsupported),
        }
        if self.object_count == OBJECTS {
            return Err(Error::Objects);
        }
        let id = self.object_count as u16;
        self.objects[self.object_count] = Object {
            set: true,
            ..Object::EMPTY
        };
        self.object_count += 1;
        match source {
            Value::Object(source) if self.objects[source as usize].set => {
                let mut after = 0;
                while let Some(index) = self.set_next(source, after)? {
                    let entry = self.properties[index];
                    after = entry.order;
                    self.set_add(e, id, entry.value)?;
                }
            }
            Value::Object(source) => {
                for index in 0..self.objects[source as usize].length {
                    self.tick()?;
                    let value = self
                        .property(e, source, Value::Number(index as i32))
                        .map(|index| self.properties[index].value)
                        .unwrap_or(Value::Undefined);
                    self.set_add(e, id, value)?;
                }
            }
            Value::String(span) => {
                for index in 0..span.len {
                    self.tick()?;
                    self.set_add(
                        e,
                        id,
                        Value::String(Span {
                            start: span.start + index,
                            len: 1,
                        }),
                    )?;
                }
            }
            _ => {}
        }
        Ok(Value::Object(id))
    }

    #[inline(never)]
    pub(super) fn call_member(
        &mut self,
        e: &mut Engine<'_>,
        base: Value,
        name: Span,
    ) -> Result<Value, Error> {
        if let Value::Promise(id, generation) = base {
            self.promise_id(id, generation)?;
            return match e.text(name) {
                "then" => Ok(Value::Builtin(65, id)),
                "catch" => Ok(Value::Builtin(66, id)),
                _ => self.member(e, base, name),
            };
        }
        if let Value::Object(id) = base {
            if self.objects[id as usize].set && self.property(e, id, Value::String(name)).is_none()
            {
                let method = match e.text(name) {
                    "add" => 60,
                    "has" => 61,
                    "delete" => 62,
                    "clear" => 63,
                    "forEach" => 64,
                    _ => return self.member(e, base, name),
                };
                return Ok(Value::Builtin(method, id));
            }
        }
        self.member(e, base, name)
    }

    #[inline(never)]
    pub(super) fn call_set(
        &mut self,
        e: &mut Engine<'_>,
        method: u8,
        id: u16,
        args: &[Value],
    ) -> Result<Value, Error> {
        let value = args.first().copied().unwrap_or(Value::Undefined);
        match method {
            60 => {
                self.set_add(e, id, value)?;
                Ok(Value::Object(id))
            }
            61 | 62 => {
                let found = self.set_find(e, id, value)?;
                if method == 62 {
                    if let Some(index) = found {
                        self.properties[index] = Property::EMPTY;
                        self.objects[id as usize].length -= 1;
                    }
                }
                Ok(Value::Bool(found.is_some()))
            }
            63 => {
                for property in self.properties.iter_mut() {
                    if property.owner == id | ENTRY {
                        *property = Property::EMPTY;
                    }
                }
                self.objects[id as usize].length = 0;
                Ok(Value::Undefined)
            }
            64 => {
                if !matches!(value, Value::Function(..)) {
                    return Err(Error::Type);
                }
                if args.get(1).is_some_and(|v| *v != Value::Undefined) {
                    return Err(Error::Unsupported);
                }
                let mut after = 0;
                while let Some(index) = self.set_next(id, after)? {
                    let entry = self.properties[index];
                    after = entry.order;
                    let scopes = self.scope_count;
                    let bindings = self.bound;
                    self.call(e, value, &[entry.value, entry.value, Value::Object(id)])?;
                    // forEach discards returned closures; retain only externally stored captures.
                    self.reclaim_call(e, scopes, bindings, &Ok(Value::Undefined));
                }
                Ok(Value::Undefined)
            }
            _ => Err(Error::Unsupported),
        }
    }
}
