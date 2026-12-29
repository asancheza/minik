use super::*;

#[derive(Clone, Copy)]
pub(super) struct Dispatch {
    identity: u32,
    pub current: u16,
    pub flags: u8,
    active: bool,
    cancelable: bool,
}
impl Dispatch {
    pub const EMPTY: Self = Self {
        identity: 0,
        current: NONE,
        flags: 0,
        active: false,
        cancelable: false,
    };
}
impl Vm<'_> {
    pub(super) fn event_slot(&self, identity: u32) -> Result<usize, Error> {
        self.dispatches
            .iter()
            .position(|event| event.identity == identity)
            .ok_or(Error::Events)
    }
    fn event_rooted(&self, slot: usize) -> bool {
        let identity = self.dispatches[slot].identity;
        let roots = |value| {
            matches!(value, Value::Event(_, _, id) if id == identity)
                || matches!(value, Value::Builtin(52 | 53, id) if id as usize == slot)
        };
        self.bindings[..self.bound].iter().any(|b| roots(b.value))
            || self
                .properties
                .iter()
                .any(|p| p.owner != NONE && roots(p.value))
    }
    #[inline(never)]
    pub(super) fn dispatch(
        &mut self,
        e: &mut Engine<'_>,
        target: u16,
        name: Span,
        bubbles: bool,
        cancelable: bool,
        function: u16,
    ) -> Result<bool, Error> {
        let mut path = [NONE; 32];
        let mut length = 0;
        let mut node = target;
        while node != NONE {
            if length == path.len() {
                return Err(Error::Recursion);
            }
            path[length] = node;
            length += 1;
            if !bubbles {
                break;
            }
            node = e.nodes[node as usize].parent;
        }
        let slot = (0..EVENTS)
            .find(|&slot| !self.dispatches[slot].active && !self.event_rooted(slot))
            .ok_or(Error::Events)?;
        let identity = self.next_event;
        self.next_event = identity.checked_add(1).ok_or(Error::Events)?;
        self.dispatches[slot] = Dispatch {
            identity,
            active: true,
            cancelable,
            ..Dispatch::EMPTY
        };
        let value = Value::Event(target, name, identity);
        let generation = self.generation;
        let result = (|| {
            for (position, &node) in path[..length].iter().enumerate() {
                self.dispatches[slot].current = node;
                let cutoff = self.next_listener;
                let handler = if position == 0 {
                    function
                } else {
                    e.nodes[node as usize].callback
                };
                if handler != NONE && handler != NONE - 1 {
                    let callback = self.binding_value(handler as usize)?;
                    if self.call(e, callback, &[Value::Dom(target)])? == Value::Bool(false)
                        && cancelable
                    {
                        self.dispatches[slot].flags |= 1;
                    }
                }
                if generation != self.generation {
                    break;
                }
                let mut last = 0;
                loop {
                    let listener = self
                        .listeners
                        .iter()
                        .filter(|listener| {
                            listener.node == node
                                && e.text(listener.name) == e.text(name)
                                && listener.identity > last
                                && listener.identity < cutoff
                        })
                        .min_by_key(|listener| listener.identity)
                        .copied();
                    let Some(listener) = listener else {
                        break;
                    };
                    self.tick()?;
                    last = listener.identity;
                    self.call(e, listener.callback, &[value])?;
                    if generation != self.generation {
                        break;
                    }
                }
                if generation != self.generation || self.dispatches[slot].flags & 2 != 0 {
                    break;
                }
            }
            Ok(self.dispatches[slot].flags & 1 != 0)
        })();
        self.dispatches[slot].current = NONE;
        self.dispatches[slot].active = false;
        result
    }
    fn within(&self, e: &Engine<'_>, mut node: u16, root: u16) -> bool {
        for _ in 0..e.count {
            if node == root {
                return true;
            }
            if node == NONE {
                break;
            }
            node = e.nodes[node as usize].parent;
        }
        false
    }
    #[inline(never)]
    fn class_call(
        &mut self,
        e: &mut Engine<'_>,
        method: u8,
        node: u16,
        args: &[Value],
    ) -> Result<Value, Error> {
        if method == 51 && !(args.len() == 1 || args.len() == 2) {
            return Err(Error::Type);
        }
        if method == 48 && args.len() != 1 {
            return Err(Error::Type);
        }
        let tokens = if method == 51 { &args[..1] } else { args };
        for token in tokens {
            let Value::String(token) = token else {
                return Err(Error::Type);
            };
            if token.len == 0 || e.text(*token).bytes().any(|b| b.is_ascii_whitespace()) {
                return Err(Error::Dom);
            }
        }
        let old = e.text(e.nodes[node as usize].class);
        if old.len() > 1024 {
            return Err(Error::String);
        }
        let has = |token| old.split_ascii_whitespace().any(|word| word == token);
        if method == 48 {
            let Value::String(token) = args[0] else {
                return Err(Error::Type);
            };
            return Ok(Value::Bool(has(e.text(token))));
        }
        let toggle = if method == 51 {
            let Value::String(token) = args[0] else {
                return Err(Error::Type);
            };
            match args.get(1) {
                Some(Value::Bool(force)) => *force,
                Some(_) => return Err(Error::Type),
                None => !has(e.text(token)),
            }
        } else {
            method == 49
        };
        let mut bytes = [0u8; 1024];
        let mut length = 0;
        let mut append = |word: &str| -> Result<(), Error> {
            let separator = usize::from(length != 0);
            if length + separator + word.len() > bytes.len() {
                return Err(Error::String);
            }
            if separator != 0 {
                bytes[length] = b' ';
                length += 1;
            }
            bytes[length..length + word.len()].copy_from_slice(word.as_bytes());
            length += word.len();
            Ok(())
        };
        for (index, word) in old.split_ascii_whitespace().enumerate() {
            if old
                .split_ascii_whitespace()
                .take(index)
                .any(|previous| previous == word)
            {
                continue;
            }
            if !toggle
                && tokens
                    .iter()
                    .any(|token| matches!(token, Value::String(s) if e.text(*s) == word))
            {
                continue;
            }
            append(word)?;
        }
        if toggle {
            for (index, token) in tokens.iter().enumerate() {
                let Value::String(token) = token else {
                    return Err(Error::Type);
                };
                if !has(e.text(*token))
                    && !tokens[..index].iter().any(
                        |prior| matches!(prior, Value::String(s) if e.text(*s) == e.text(*token)),
                    )
                {
                    append(e.text(*token))?;
                }
            }
        }
        if old.as_bytes() != &bytes[..length] {
            let value = core::str::from_utf8(&bytes[..length]).map_err(|_| Error::String)?;
            e.set_attribute(node, "class", value)
                .map_err(|_| Error::Dom)?;
        }
        Ok(if method == 51 {
            Value::Bool(toggle)
        } else {
            Value::Undefined
        })
    }
    #[inline(never)]
    pub(super) fn dom_call(
        &mut self,
        e: &mut Engine<'_>,
        method: u8,
        node: u16,
        args: &[Value],
    ) -> Result<Value, Error> {
        match method {
            48..=51 => self.class_call(e, method, node, args),
            52 | 53 => {
                if !args.is_empty() {
                    return Err(Error::Type);
                }
                if method == 53 {
                    self.dispatches[node as usize].flags |= 2;
                } else if self.dispatches[node as usize].cancelable {
                    self.dispatches[node as usize].flags |= 1;
                }
                Ok(Value::Undefined)
            }
            54 => {
                let [callback] = args else {
                    return Err(Error::Type);
                };
                if !matches!(callback, Value::Function(..)) {
                    return Err(Error::Type);
                }
                let length = self.objects[node as usize].length;
                for index in 0..length {
                    let value = self
                        .property(e, node, Value::Number(index as i32))
                        .map(|i| self.properties[i].value)
                        .ok_or(Error::Objects)?;
                    self.call(
                        e,
                        *callback,
                        &[value, Value::Number(index as i32), Value::NodeList(node)],
                    )?;
                }
                Ok(Value::Undefined)
            }
            40 | 42 => {
                let [Value::String(name)] = args else {
                    return Err(Error::Type);
                };
                let value = e.attribute_span(node, e.text(*name));
                if method == 42 {
                    return Ok(Value::Bool(value.is_some()));
                }
                Ok(value.map(Value::String).unwrap_or(Value::Null))
            }
            41 | 47 => self.attribute_call(e, method, node, args),
            43 | 44 | 45 | 46 => {
                let [Value::String(selector)] = args else {
                    return Err(Error::Type);
                };
                if selector.len == 0 || selector.len > 1024 {
                    return Err(Error::Dom);
                }
                if !e.supported_selector_text(e.text(*selector)) {
                    return Err(Error::Unsupported);
                }
                if method == 43 {
                    return e
                        .dom_selector(node, e.text(*selector))
                        .map(Value::Bool)
                        .ok_or(Error::Operations);
                }
                if method == 44 {
                    let mut target = node;
                    for _ in 0..e.count {
                        if target == NONE {
                            break;
                        }
                        self.tick()?;
                        if e.dom_selector(target, e.text(*selector))
                            .ok_or(Error::Operations)?
                        {
                            return Ok(Value::Dom(target));
                        }
                        target = e.nodes[target as usize].parent;
                    }
                    return Ok(Value::Null);
                }
                if method == 45 && self.object_count == OBJECTS {
                    return Err(Error::Objects);
                }
                let object = self.object_count as u16;
                let mut count = 0;
                // Preflight a static result before admitting its shared object/properties.
                for target in 0..e.count {
                    self.tick()?;
                    if (node == 0 || target != node as usize)
                        && e.nodes[target].tag.len != 0
                        && e.connected(target as u16)
                        && self.within(e, target as u16, node)
                        && e.dom_selector(target as u16, e.text(*selector))
                            .ok_or(Error::Operations)?
                    {
                        if method == 46 {
                            return Ok(Value::Dom(target as u16));
                        }
                        count += 1;
                    }
                }
                if method == 46 {
                    return Ok(Value::Null);
                }
                if self.properties.iter().filter(|p| p.owner == NONE).count() < count {
                    return Err(Error::Properties);
                }
                self.objects[object as usize] = Object {
                    array: true,
                    length: 0,
                    ..Object::EMPTY
                };
                self.object_count += 1;
                let mut index = 0;
                for target in 0..e.count {
                    self.tick()?;
                    if (node == 0 || target != node as usize)
                        && e.nodes[target].tag.len != 0
                        && e.connected(target as u16)
                        && self.within(e, target as u16, node)
                        && e.dom_selector(target as u16, e.text(*selector))
                            .ok_or(Error::Operations)?
                    {
                        self.put(e, object, Value::Number(index), Value::Dom(target as u16))?;
                        index += 1;
                    }
                }
                Ok(Value::NodeList(object))
            }
            _ => Err(Error::Unsupported),
        }
    }
    #[inline(never)]
    fn attribute_call(
        &mut self,
        e: &mut Engine<'_>,
        method: u8,
        node: u16,
        args: &[Value],
    ) -> Result<Value, Error> {
        let (name, value) = match (method, args) {
            (41, [Value::String(name), Value::String(value)]) => (*name, Some(*value)),
            (47, [Value::String(name)]) => (*name, None),
            _ => return Err(Error::Type),
        };
        if name.len == 0 || name.len > 64 || value.is_some_and(|s| s.len > 1024) {
            return Err(Error::Dom);
        }
        let mut key = [0u8; 64];
        key[..name.len as usize].copy_from_slice(e.text(name).as_bytes());
        let key = core::str::from_utf8(&key[..name.len as usize]).map_err(|_| Error::Dom)?;
        if key
            .get(..2)
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case("on"))
        {
            return Err(Error::Unsupported);
        }
        let video_source =
            key.eq_ignore_ascii_case("src") && e.text(e.nodes[node as usize].tag) == "video";
        if video_source && value.is_none() {
            return Err(Error::Unsupported);
        }
        if video_source && value.is_some_and(|source| source.len == 0) {
            return Err(Error::Media);
        }
        if let Some(value) = value {
            if video_source {
                let source_name = e.store(b"src").map_err(|_| Error::String)?;
                self.assign(
                    e,
                    Reference::Member(Value::Dom(node), Value::String(source_name)),
                    Value::String(value),
                )?;
            } else {
                let mut bytes = [0u8; 1024];
                bytes[..value.len as usize].copy_from_slice(e.text(value).as_bytes());
                e.set_attribute(
                    node,
                    key,
                    core::str::from_utf8(&bytes[..value.len as usize]).map_err(|_| Error::Dom)?,
                )
                .map_err(|_| Error::Dom)?;
            }
        } else {
            e.remove_attribute(node, key).map_err(|_| Error::Dom)?;
        }
        Ok(Value::Undefined)
    }
}
