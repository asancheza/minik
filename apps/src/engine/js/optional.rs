use super::*;

// Only a skipped chain propagates Short; an ordinary undefined value must still be accessed.
enum ChainValue {
    Short,
    Value(Value),
}

impl Vm<'_> {
    #[inline(never)]
    pub(super) fn evaluate_optional(
        &mut self,
        e: &mut Engine<'_>,
        id: u16,
    ) -> Result<Value, Error> {
        match self.chain_step(e, id)? {
            ChainValue::Short => Ok(Value::Undefined),
            ChainValue::Value(value) => Ok(value),
        }
    }

    fn chain_base(&mut self, e: &mut Engine<'_>, id: u16) -> Result<ChainValue, Error> {
        if self.ast[id as usize].c == 1
            && matches!(
                self.ast[id as usize].kind,
                MEMBER | INDEX | CALL_MEMBER | CALL_INDEX | CALL
            )
        {
            self.chain_step(e, id)
        } else {
            self.eval(e, id).map(ChainValue::Value)
        }
    }

    #[inline(never)]
    fn chain_step(&mut self, e: &mut Engine<'_>, id: u16) -> Result<ChainValue, Error> {
        self.tick()?;
        self.depth += 1;
        let result = if self.depth > 32 {
            Err(Error::Recursion)
        } else {
            self.chain_inner(e, id)
        };
        self.depth -= 1;
        result
    }

    #[inline(never)]
    fn chain_inner(&mut self, e: &mut Engine<'_>, id: u16) -> Result<ChainValue, Error> {
        let node = self.ast[id as usize];
        let base = match self.chain_base(e, node.a)? {
            ChainValue::Short => return Ok(ChainValue::Short),
            ChainValue::Value(value) => value,
        };
        if node.d == 1 && matches!(base, Value::Null | Value::Undefined) {
            return Ok(ChainValue::Short);
        }
        let value = match node.kind {
            MEMBER => self.member(e, base, node.text)?,
            CALL_MEMBER => self.call_member(e, base, node.text)?,
            INDEX | CALL_INDEX => {
                let key = self.eval(e, node.b)?;
                if node.kind == CALL_INDEX {
                    if let Value::String(name) = key {
                        self.call_member(e, base, name)?
                    } else {
                        self.index(e, base, key)?
                    }
                } else {
                    self.index(e, base, key)?
                }
            }
            CALL => self.call_arguments(e, base, node.b)?,
            _ => return Err(Error::Syntax),
        };
        Ok(ChainValue::Value(value))
    }
}
