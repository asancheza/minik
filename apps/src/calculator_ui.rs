//! Bounded fixed-point desktop calculator. The integer CLI evaluator is separate.
use crate::{desktop::Text, office_decimal::SCALE};
use core::fmt::Write;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    DivideByZero,
    Overflow,
    InputLimit,
}
impl Error {
    pub fn message(self) -> &'static str {
        match self {
            Self::DivideByZero => "Cannot divide by zero",
            Self::Overflow => "Number out of range",
            Self::InputLimit => "Input limit: 9 + 6 digits",
        }
    }
}

pub struct Calculator {
    input: Text<24>,
    value: i64,
    accumulator: i64,
    pending: Option<u8>,
    editing: bool,
    operand: bool,
    rounded: bool,
    pub error: Option<Error>,
}
impl Default for Calculator {
    fn default() -> Self {
        Self {
            input: Text::default(),
            value: 0,
            accumulator: 0,
            pending: None,
            editing: false,
            operand: true,
            rounded: false,
            error: None,
        }
    }
}
impl Calculator {
    pub fn display(&self) -> Text<40> {
        let mut text = Text::default();
        if self.error.is_some() {
            text.set("Error").expect("bounded");
        } else if self.editing {
            text.set(self.input.as_str()).expect("bounded");
        } else {
            if self.rounded {
                text.push(b'~');
            }
            format_value(&mut text, self.value);
        }
        text
    }
    pub fn status(&self) -> &'static str {
        if let Some(error) = self.error {
            error.message()
        } else if self.rounded {
            "~ Approximate: rounded to 6 places"
        } else {
            "Left to right / % divides by 100"
        }
    }
    pub fn pending(&self) -> &'static str {
        match self.pending {
            Some(b'+') => "+",
            Some(b'-') => "-",
            Some(b'*') => "*",
            Some(b'/') => "/",
            _ => "",
        }
    }
    pub fn press(&mut self, key: u8) -> bool {
        if matches!(key, b'c' | b'C' | 27) {
            *self = Self::default();
            return true;
        }
        if self.error.is_some() {
            return false;
        }
        if !matches!(
            key,
            b'0'..=b'9'
                | b'.'
                | b'+'
                | b'-'
                | b'*'
                | b'/'
                | b'='
                | b'\r'
                | b'\n'
                | b's'
                | b'S'
                | b'%'
                | 8
                | 127
        ) {
            return false;
        }
        let result = (|| match key {
            b'0'..=b'9' | b'.' => self.digit(key),
            b'+' | b'-' | b'*' | b'/' => {
                if self.pending.is_some() && self.operand {
                    self.calculate()?;
                }
                self.accumulator = self.value;
                self.pending = Some(key);
                self.editing = false;
                self.operand = false;
                Ok(())
            }
            b'=' | b'\r' | b'\n' => {
                if self.operand {
                    self.calculate()?;
                    self.pending = None;
                    self.editing = false;
                }
                Ok(())
            }
            b's' | b'S' => {
                if self.pending.is_some() && !self.operand {
                    self.input.set("-0").expect("bounded");
                    self.value = 0;
                    self.editing = true;
                    self.operand = true;
                } else if self.editing {
                    let mut next = Text::default();
                    if let Some(positive) = self.input.as_str().strip_prefix('-') {
                        next.set(positive).expect("bounded");
                    } else {
                        write!(next, "-{}", self.input.as_str()).expect("bounded");
                    }
                    self.input = next;
                    self.value = -self.value;
                } else {
                    self.value = -self.value;
                }
                Ok(())
            }
            b'%' => {
                let (value, rounded) = quotient(i128::from(self.value), 100)?;
                self.value = value;
                self.rounded |= rounded;
                self.editing = false;
                self.operand = true;
                Ok(())
            }
            8 | 127 => {
                if self.editing {
                    self.input.pop();
                    if matches!(self.input.as_str(), "" | "-") {
                        self.input.push(b'0');
                    }
                    self.value = parse(self.input.as_str());
                }
                Ok(())
            }
            _ => unreachable!(),
        })();
        if let Err(error) = result {
            self.error = Some(error);
        }
        true
    }
    fn digit(&mut self, digit: u8) -> Result<(), Error> {
        if !self.editing {
            self.input.set("0").expect("bounded");
            self.editing = true;
            if self.pending.is_none() {
                self.rounded = false;
            }
        }
        let input = self.input.as_str();
        if digit == b'.' && input.contains('.') {
            return Ok(());
        }
        let unsigned = input.strip_prefix('-').unwrap_or(input);
        if digit.is_ascii_digit() {
            if let Some((_, fraction)) = unsigned.split_once('.') {
                if fraction.len() == 6 {
                    return Err(Error::InputLimit);
                }
            } else if unsigned != "0" && unsigned.len() == 9 {
                return Err(Error::InputLimit);
            }
            if unsigned == "0" {
                self.input
                    .set(if input.starts_with('-') { "-" } else { "" })
                    .expect("bounded");
            }
        }
        if !self.input.push(digit) {
            return Err(Error::InputLimit);
        }
        self.value = parse(self.input.as_str());
        self.operand = true;
        Ok(())
    }
    fn calculate(&mut self) -> Result<(), Error> {
        let Some(operator) = self.pending else {
            return Ok(());
        };
        let left = i128::from(self.accumulator);
        let right = i128::from(self.value);
        let (value, rounded) = match operator {
            b'+' => bounded(left + right).map(|value| (value, false))?,
            b'-' => bounded(left - right).map(|value| (value, false))?,
            b'*' => quotient(left * right, i128::from(SCALE))?,
            _ => quotient(left * i128::from(SCALE), right)?,
        };
        self.value = value;
        self.rounded |= rounded;
        Ok(())
    }
}

fn parse(input: &str) -> i64 {
    let mut value = 0;
    let mut fraction = None;
    for byte in input.bytes() {
        if byte == b'.' {
            fraction = Some(0);
        } else if byte.is_ascii_digit() {
            value = value * 10 + i64::from(byte - b'0');
            if let Some(count) = &mut fraction {
                *count += 1;
            }
        }
    }
    for _ in fraction.unwrap_or(0)..6 {
        value *= 10;
    }
    if input.starts_with('-') {
        -value
    } else {
        value
    }
}
fn bounded(value: i128) -> Result<i64, Error> {
    crate::office_decimal::bounded(value).map_err(decimal_error)
}
fn quotient(numerator: i128, denominator: i128) -> Result<(i64, bool), Error> {
    crate::office_decimal::quotient(numerator, denominator).map_err(decimal_error)
}
fn decimal_error(error: crate::office_decimal::Error) -> Error {
    match error {
        crate::office_decimal::Error::DivideByZero => Error::DivideByZero,
        crate::office_decimal::Error::Overflow => Error::Overflow,
        _ => Error::InputLimit,
    }
}
fn format_value<const N: usize>(text: &mut Text<N>, value: i64) {
    let magnitude = value.abs();
    write!(
        text,
        "{}{}",
        if value < 0 { "-" } else { "" },
        magnitude / SCALE
    )
    .expect("bounded");
    let fraction = magnitude % SCALE;
    if fraction != 0 {
        write!(text, ".{:06}", fraction).expect("bounded");
        while text.as_str().ends_with('0') {
            text.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input(calc: &mut Calculator, keys: &[u8]) -> Text<40> {
        for &key in keys {
            calc.press(key);
        }
        calc.display()
    }
    #[test]
    fn exact_decimals_chain_and_operator_replacement() {
        let mut calc = Calculator::default();
        assert_eq!(input(&mut calc, b"0.1+0.2=").as_str(), "0.3");
        assert_eq!(input(&mut calc, b"c2+3*4=").as_str(), "20");
        assert_eq!(input(&mut calc, b"c9+*2==").as_str(), "18");
        assert_eq!(input(&mut calc, b"7").as_str(), "7");
    }
    #[test]
    fn percent_sign_and_backspace() {
        let mut calc = Calculator::default();
        assert_eq!(input(&mut calc, b"200+10%=").as_str(), "200.1");
        assert_eq!(input(&mut calc, b"c12.34\x08s").as_str(), "-12.3");
        assert_eq!(input(&mut calc, b"c2*s3=").as_str(), "-6");
        assert_eq!(input(&mut calc, b"c0.s\x08\x08").as_str(), "-0");
    }
    #[test]
    fn rounding_is_explicit_and_errors_require_clear() {
        let mut calc = Calculator::default();
        assert_eq!(input(&mut calc, b"1/3=").as_str(), "~0.333333");
        assert_eq!(input(&mut calc, b"c0.000001/2=").as_str(), "~0.000001");
        assert_eq!(input(&mut calc, b"c0.000001s/2=").as_str(), "~-0.000001");
        assert_eq!(input(&mut calc, b"c0.000001/3=").as_str(), "~0");
        assert_eq!(input(&mut calc, b"c1/0=9").as_str(), "Error");
        assert_eq!(calc.error, Some(Error::DivideByZero));
        assert_eq!(input(&mut calc, b"c0.1+0.2=").as_str(), "0.3");
        input(&mut calc, b"c999999999+1=");
        assert_eq!(calc.error, Some(Error::Overflow));
        input(&mut calc, b"c1234567890");
        assert_eq!(calc.error, Some(Error::InputLimit));
        input(&mut calc, b"c0.1234567");
        assert_eq!(calc.error, Some(Error::InputLimit));
    }
}
