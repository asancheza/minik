//! Checked six-place decimal arithmetic shared by Office models.
use core::fmt::{self, Write};

pub const SCALE: i64 = 1_000_000;
pub const LIMIT: i64 = 999_999_999_999_999;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    DivideByZero,
    Overflow,
    Precision,
    InvalidNumber,
    OutputLimit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Number {
    pub value: i64,
    pub rounded: bool,
}
pub type Decimal = Number;

pub fn bounded(value: i128) -> Result<i64, Error> {
    if !(-i128::from(LIMIT)..=i128::from(LIMIT)).contains(&value) {
        Err(Error::Overflow)
    } else {
        Ok(value as i64)
    }
}

/// Round ties away from zero; report every loss of precision, including to zero.
pub fn quotient(numerator: i128, denominator: i128) -> Result<(i64, bool), Error> {
    if denominator == 0 {
        return Err(Error::DivideByZero);
    }
    let mut value = numerator.checked_div(denominator).ok_or(Error::Overflow)?;
    let remainder = numerator.checked_rem(denominator).ok_or(Error::Overflow)?;
    let magnitude = denominator.unsigned_abs();
    if remainder.unsigned_abs() >= magnitude / 2 + magnitude % 2 {
        value = value
            .checked_add(if (numerator < 0) != (denominator < 0) {
                -1
            } else {
                1
            })
            .ok_or(Error::Overflow)?;
    }
    Ok((bounded(value)?, remainder != 0))
}

impl Number {
    pub const ZERO: Self = Self {
        value: 0,
        rounded: false,
    };

    pub fn parse(input: &str) -> Result<Self, Error> {
        let (negative, unsigned) = if let Some(s) = input.strip_prefix('-') {
            (true, s)
        } else {
            (false, input.strip_prefix('+').unwrap_or(input))
        };
        let mut value = 0i128;
        let mut digits = 0;
        let mut fraction = None;
        for b in unsigned.bytes() {
            if b == b'.' && fraction.is_none() {
                fraction = Some(0usize);
            } else if b.is_ascii_digit() {
                digits += 1;
                if let Some(n) = &mut fraction {
                    *n += 1;
                    if *n > 6 {
                        return Err(Error::Precision);
                    }
                }
                value = value
                    .checked_mul(10)
                    .and_then(|v| v.checked_add(i128::from(b - b'0')))
                    .ok_or(Error::Overflow)?;
            } else {
                return Err(Error::InvalidNumber);
            }
        }
        if digits == 0 {
            return Err(Error::InvalidNumber);
        }
        for _ in fraction.unwrap_or(0)..6 {
            value = value.checked_mul(10).ok_or(Error::Overflow)?;
        }
        Ok(Self {
            value: bounded(if negative { -value } else { value })?,
            rounded: false,
        })
    }

    pub fn binary(self, operator: u8, rhs: Self) -> Result<Self, Error> {
        let left = i128::from(self.value);
        let right = i128::from(rhs.value);
        let (value, rounded) = match operator {
            b'+' => (bounded(left + right)?, false),
            b'-' => (bounded(left - right)?, false),
            b'*' => quotient(left * right, i128::from(SCALE))?,
            b'/' => quotient(left * i128::from(SCALE), right)?,
            _ => return Err(Error::InvalidNumber),
        };
        Ok(Self {
            value,
            rounded: self.rounded || rhs.rounded || rounded,
        })
    }

    pub fn format_into(self, output: &mut [u8]) -> Result<usize, Error> {
        let mut writer = Buffer { output, len: 0 };
        if self.rounded {
            writer.write_str("~").map_err(|_| Error::OutputLimit)?;
        }
        let magnitude = self.value.unsigned_abs();
        write!(
            writer,
            "{}{}",
            if self.value < 0 { "-" } else { "" },
            magnitude / SCALE as u64
        )
        .map_err(|_| Error::OutputLimit)?;
        let fraction = magnitude % SCALE as u64;
        if fraction != 0 {
            // Format into a small local buffer so trailing zeroes never require extra output space.
            let mut digits = [0u8; 6];
            let mut n = fraction;
            for digit in digits.iter_mut().rev() {
                *digit = b'0' + (n % 10) as u8;
                n /= 10;
            }
            let end = digits.iter().rposition(|&b| b != b'0').unwrap() + 1;
            writer.write_str(".").map_err(|_| Error::OutputLimit)?;
            writer
                .write_str(core::str::from_utf8(&digits[..end]).unwrap())
                .map_err(|_| Error::OutputLimit)?;
        }
        Ok(writer.len)
    }
}

struct Buffer<'a> {
    output: &'a mut [u8],
    len: usize,
}
impl Write for Buffer<'_> {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        let end = self.len.checked_add(s.len()).ok_or(fmt::Error)?;
        let target = self.output.get_mut(self.len..end).ok_or(fmt::Error)?;
        target.copy_from_slice(s.as_bytes());
        self.len = end;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn calculator_compatible_rounding_and_bounds() {
        assert_eq!(quotient(1, 2), Ok((1, true)));
        assert_eq!(quotient(-1, 2), Ok((-1, true)));
        assert_eq!(quotient(1, -2), Ok((-1, true)));
        assert_eq!(quotient(-1, -2), Ok((1, true)));
        assert_eq!(quotient(1, 3), Ok((0, true)));
        assert_eq!(quotient(0, 0), Err(Error::DivideByZero));
        assert_eq!(bounded(i128::MIN), Err(Error::Overflow));
        assert_eq!(quotient(i128::MIN, -1), Err(Error::Overflow));
        assert_eq!(Number::parse("999999999.999999").unwrap().value, LIMIT);
        assert_eq!(Number::parse("1000000000"), Err(Error::Overflow));
        assert_eq!(Number::parse("0.0000001"), Err(Error::Precision));
        let mut text = [0; 32];
        let n = Number::parse("-0.000001")
            .unwrap()
            .binary(b'/', Number::parse("2").unwrap())
            .unwrap();
        let len = n.format_into(&mut text).unwrap();
        assert_eq!(&text[..len], b"~-0.000001");
        assert_eq!(
            Number::parse("0.1")
                .unwrap()
                .binary(b'+', Number::parse("0.2").unwrap())
                .unwrap()
                .value,
            300_000
        );
    }
}
