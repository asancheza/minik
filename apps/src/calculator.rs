#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Syntax,
    UnsupportedNumber,
    DivideByZero,
    Overflow,
    TooDeep,
}

pub fn evaluate(input: &str) -> Result<i64, Error> {
    let mut parser = Parser {
        input: input.as_bytes(),
        pos: 0,
    };
    let value = parser.expression(0, 0)?;
    parser.space();
    if parser.pos != parser.input.len() {
        return Err(if matches!(parser.input[parser.pos], b'.' | b'e' | b'E') {
            Error::UnsupportedNumber
        } else {
            Error::Syntax
        });
    }
    Ok(value)
}

struct Parser<'a> {
    input: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn space(&mut self) {
        while self
            .input
            .get(self.pos)
            .is_some_and(u8::is_ascii_whitespace)
        {
            self.pos += 1;
        }
    }

    fn expression(&mut self, minimum: u8, depth: u8) -> Result<i64, Error> {
        if depth > 32 {
            return Err(Error::TooDeep);
        }
        self.space();
        let mut left = match self.input.get(self.pos) {
            Some(b'+' | b'-') => {
                let negative = self.input[self.pos] == b'-';
                self.pos += 1;
                self.space();
                if negative && self.input.get(self.pos).is_some_and(u8::is_ascii_digit) {
                    let mut magnitude = 0u64;
                    while let Some(digit @ b'0'..=b'9') = self.input.get(self.pos) {
                        magnitude = magnitude
                            .checked_mul(10)
                            .and_then(|n| n.checked_add(u64::from(*digit - b'0')))
                            .ok_or(Error::Overflow)?;
                        self.pos += 1;
                    }
                    if magnitude == (1u64 << 63) {
                        i64::MIN
                    } else {
                        i64::try_from(magnitude)
                            .map_err(|_| Error::Overflow)?
                            .checked_neg()
                            .ok_or(Error::Overflow)?
                    }
                } else {
                    let value = self.expression(3, depth + 1)?;
                    if negative {
                        value.checked_neg().ok_or(Error::Overflow)?
                    } else {
                        value
                    }
                }
            }
            Some(b'(') => {
                self.pos += 1;
                let value = self.expression(0, depth + 1)?;
                self.space();
                if self.input.get(self.pos) != Some(&b')') {
                    return Err(Error::Syntax);
                }
                self.pos += 1;
                value
            }
            Some(b'0'..=b'9') => {
                let mut value = 0i64;
                while let Some(digit @ b'0'..=b'9') = self.input.get(self.pos) {
                    value = value
                        .checked_mul(10)
                        .and_then(|n| n.checked_add(i64::from(*digit - b'0')))
                        .ok_or(Error::Overflow)?;
                    self.pos += 1;
                }
                value
            }
            Some(b'.') => return Err(Error::UnsupportedNumber),
            _ => return Err(Error::Syntax),
        };
        loop {
            self.space();
            let Some(&operator) = self.input.get(self.pos) else {
                break;
            };
            let precedence = match operator {
                b'+' | b'-' => 1,
                b'*' | b'/' | b'%' => 2,
                _ => break,
            };
            if precedence < minimum {
                break;
            }
            self.pos += 1;
            let right = self.expression(precedence + 1, depth + 1)?;
            left = match operator {
                b'+' => left.checked_add(right),
                b'-' => left.checked_sub(right),
                b'*' => left.checked_mul(right),
                b'/' | b'%' if right == 0 => return Err(Error::DivideByZero),
                b'/' => left.checked_div(right),
                _ => left.checked_rem(right),
            }
            .ok_or(Error::Overflow)?;
        }
        Ok(left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn precedence_and_errors() {
        assert_eq!(evaluate("-(2+3)*4 + 19/3%4"), Ok(-18));
        assert_eq!(evaluate("10-3-2"), Ok(5));
        assert_eq!(evaluate("-9223372036854775808"), Ok(i64::MIN));
        assert_eq!(evaluate("--9223372036854775808"), Err(Error::Overflow));
        assert_eq!(
            evaluate("(-9223372036854775807-1)/-1"),
            Err(Error::Overflow)
        );
        assert_eq!(evaluate("7/(3-3)"), Err(Error::DivideByZero));
        assert_eq!(evaluate("9223372036854775807+1"), Err(Error::Overflow));
        for text in ["1 2", "(2+3", "2**4", "", "2x", "0x10"] {
            assert_eq!(evaluate(text), Err(Error::Syntax));
        }
        assert_eq!(evaluate("1.2"), Err(Error::UnsupportedNumber));
        assert_eq!(evaluate("2e3"), Err(Error::UnsupportedNumber));
    }
}
