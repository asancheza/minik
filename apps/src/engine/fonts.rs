//! Bounded CSS typography metadata. This is not a web-font decoder or rasterizer.

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub enum LineHeight {
    #[default]
    Normal,
    Pixels(u16),
    Ratio(u16),    // thousandths; inherited relative to the child's font size
    Relative(u16), // em/percentage; resolved before inheritance
}

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub enum LetterSpacing {
    #[default]
    Normal,
    Pixels(i32),
    Em(i32),
}
impl LetterSpacing {
    pub fn parse(value: &str) -> Option<Self> {
        if value == "normal" {
            return Some(Self::Normal);
        }
        let (sign, value) = value.strip_prefix('-').map_or((1, value), |v| (-1, v));
        let (value, em) = if let Some(value) = value.strip_suffix("px") {
            (value, false)
        } else if let Some(value) = value.strip_suffix("em") {
            (value, true)
        } else if value == "0" {
            return Some(Self::Pixels(0));
        } else {
            return None;
        };
        let number = Self::decimal_micro(value)?;
        if number > if em { 16_000_000 } else { 4_096_000_000 } {
            return None;
        }
        Some(if em {
            Self::Em(number as i32 * sign)
        } else {
            Self::Pixels(((number * 64 + 500_000) / 1_000_000) as i32 * sign)
        })
    }
    pub fn fixed(self, size: u16) -> i32 {
        self.fixed_size(size * 64)
    }
    pub fn fixed_size(self, size: u16) -> i32 {
        match self {
            Self::Normal => 0,
            Self::Pixels(value) => value,
            Self::Em(value) => {
                let value = i64::from(value) * i64::from(size);
                ((value + value.signum() * 500_000) / 1_000_000) as i32
            }
        }
    }
    fn decimal_micro(value: &str) -> Option<u64> {
        let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
        if whole.is_empty() && fraction.is_empty()
            || fraction.len() > 6
            || !whole
                .bytes()
                .chain(fraction.bytes())
                .all(|byte| byte.is_ascii_digit())
        {
            return None;
        }
        let whole = if whole.is_empty() {
            0
        } else {
            whole.parse::<u64>().ok()?
        };
        let fraction = if fraction.is_empty() {
            0
        } else {
            fraction.parse::<u64>().ok()? * 10u64.pow((6 - fraction.len()) as u32)
        };
        whole.checked_mul(1_000_000)?.checked_add(fraction)
    }
    pub fn computed(self, size: u16) -> Self {
        self.computed_fixed(size * 64)
    }
    pub fn computed_fixed(self, size: u16) -> Self {
        match self {
            Self::Em(_) => Self::Pixels(self.fixed_size(size)),
            other => other,
        }
    }
}
pub fn size_fixed(value: &str) -> Option<(i32, i16)> {
    let value = value.strip_suffix("px").unwrap_or(value);
    let micro = LetterSpacing::decimal_micro(value)?;
    if !(7_000_000..=256_000_000).contains(&micro) {
        return None;
    }
    let fixed = ((micro * 64 + 500_000) / 1_000_000) as i32;
    let integer = (fixed + 32) / 64;
    Some((integer, (fixed - integer * 64) as i16))
}
pub fn relative_size(value: &str, parent: u16, root: u16) -> Option<(i32, i16)> {
    let fixed = if let Some(number) = value.strip_suffix("rem") {
        LetterSpacing::decimal_micro(number)?
            .checked_mul(u64::from(root))?
            .checked_add(500_000)?
            / 1_000_000
    } else if let Some(number) = value.strip_suffix("em") {
        LetterSpacing::decimal_micro(number)?
            .checked_mul(u64::from(parent))?
            .checked_add(500_000)?
            / 1_000_000
    } else if let Some(number) = value.strip_suffix('%') {
        LetterSpacing::decimal_micro(number)?
            .checked_mul(u64::from(parent))?
            .checked_add(50_000_000)?
            / 100_000_000
    } else {
        return size_fixed(value);
    };
    if !(7 * 64..=256 * 64).contains(&fixed) {
        return None;
    }
    let fixed = i32::try_from(fixed).ok()?;
    let integer = (fixed + 32) / 64;
    Some((integer, (fixed - integer * 64) as i16))
}
fn decimal(value: &str) -> Option<u32> {
    let micro = LetterSpacing::decimal_micro(value)?;
    u32::try_from(micro.checked_add(500)? / 1000).ok()
}

impl LineHeight {
    pub fn parse(value: &str) -> Option<Self> {
        if value == "normal" {
            return Some(Self::Normal);
        }
        if let Some(px) = value.strip_suffix("px") {
            let px = decimal(px)?;
            return (px <= 4_096_000).then_some(Self::Pixels(((px + 500) / 1000) as u16));
        }
        let (number, relative, percent) = if let Some(em) = value.strip_suffix("em") {
            (em, true, false)
        } else if let Some(percent) = value.strip_suffix('%') {
            (percent, true, true)
        } else {
            (value, false, false)
        };
        let number = decimal(number)?;
        if number > if percent { 1_600_000 } else { 16_000 } {
            return None;
        }
        let ratio = if percent { (number + 50) / 100 } else { number };
        if ratio > 16_000 {
            return None;
        }
        Some(if relative {
            Self::Relative(ratio as u16)
        } else {
            Self::Ratio(ratio as u16)
        })
    }

    pub fn computed(self, size: u16) -> Self {
        self.computed_fixed(size * 64)
    }
    pub fn computed_fixed(self, size: u16) -> Self {
        match self {
            Self::Relative(ratio) => {
                Self::Pixels(((u32::from(size) * u32::from(ratio) + 32000) / 64000) as u16)
            }
            other => other,
        }
    }

    pub fn pixels(self, size: u16, normal: i32) -> i32 {
        self.pixels_fixed(size * 64, normal)
    }
    pub fn pixels_fixed(self, size: u16, normal: i32) -> i32 {
        match self {
            Self::Normal => normal,
            Self::Pixels(px) => i32::from(px),
            Self::Ratio(ratio) | Self::Relative(ratio) => {
                (i32::from(size) * i32::from(ratio) + 32000) / 64000
            }
        }
    }
}

pub fn weight(value: &str, inherited: u16) -> Option<u16> {
    match value {
        "normal" => Some(400),
        "bold" => Some(700),
        "bolder" => Some(if inherited < 350 {
            400
        } else if inherited < 550 {
            700
        } else {
            900
        }),
        "lighter" => Some(if inherited < 550 {
            100
        } else if inherited < 750 {
            400
        } else {
            700
        }),
        _ => value.parse::<u16>().ok().filter(|w| (1..=1000).contains(w)),
    }
}

/// Escapes and CSS-wide keywords are deliberately rejected rather than misnamed.
pub fn valid_families(value: &str) -> bool {
    if value.is_empty() || value.len() > 256 {
        return false;
    }
    let mut at = 0;
    let mut count = 0;
    let bytes = value.as_bytes();
    while at < bytes.len() {
        while bytes[at].is_ascii_whitespace() {
            at += 1;
            if at == bytes.len() {
                return false;
            }
        }
        let start = at;
        if bytes[at] == b'\'' || bytes[at] == b'"' {
            let quote = bytes[at];
            at += 1;
            let name = at;
            while at < bytes.len() && bytes[at] != quote {
                if bytes[at] == b'\\' || bytes[at].is_ascii_control() {
                    return false;
                }
                at += 1;
            }
            if at == name || at == bytes.len() {
                return false;
            }
            at += 1;
        } else {
            while at < bytes.len() && bytes[at] != b',' {
                if !(bytes[at].is_ascii_alphanumeric()
                    || bytes[at].is_ascii_whitespace()
                    || bytes[at] == b'-'
                    || bytes[at] == b'_'
                    || bytes[at] >= 128)
                {
                    return false;
                }
                at += 1;
            }
            let name = value[start..at].trim();
            if name.is_empty() || ["initial", "unset", "revert", "inherit"].contains(&name) {
                return false;
            }
        }
        while at < bytes.len() && bytes[at].is_ascii_whitespace() {
            at += 1;
        }
        count += 1;
        if count > 16 {
            return false;
        }
        if at == bytes.len() {
            return true;
        }
        if bytes[at] != b',' {
            return false;
        }
        at += 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fractional_typography_is_bounded_and_rounds_at_sixty_fourths() {
        assert_eq!(size_fixed("40.128px"), Some((40, 8)));
        assert_eq!(size_fixed("34.848px"), Some((35, -10)));
        assert_eq!(
            LetterSpacing::parse("-1.40448px"),
            Some(LetterSpacing::Pixels(-90))
        );
        assert_eq!(
            LetterSpacing::parse("-.69696px"),
            Some(LetterSpacing::Pixels(-45))
        );
        assert_eq!(
            LetterSpacing::parse(".007812px"),
            Some(LetterSpacing::Pixels(0))
        );
        assert_eq!(
            LetterSpacing::parse(".007813px"),
            Some(LetterSpacing::Pixels(1))
        );
        assert_eq!(
            LetterSpacing::parse("-.025em")
                .unwrap()
                .fixed_size(40 * 64 + 8),
            -64
        );
        for invalid in ["40.1234567px", "NaNpx", "1e20px", "-12px", "257px"] {
            assert_eq!(size_fixed(invalid), None);
        }
        assert_eq!(LineHeight::Ratio(1500).pixels_fixed(40 * 64 + 8, 60), 60);
    }

    #[test]
    fn line_height_distinguishes_inherited_numbers_and_lengths() {
        assert_eq!(LineHeight::parse("1.17648").unwrap().pixels(17, 0), 20);
        assert_eq!(LineHeight::parse("18446744073709.551615"), None);
        assert_eq!(
            LineHeight::parse("1.25")
                .unwrap()
                .computed(16)
                .pixels(24, 30),
            30
        );
        assert_eq!(
            LineHeight::parse("125%")
                .unwrap()
                .computed(16)
                .pixels(24, 30),
            20
        );
        assert_eq!(
            LineHeight::parse("1.25em")
                .unwrap()
                .computed(16)
                .pixels(24, 30),
            20
        );
        assert_eq!(LineHeight::parse("60px").unwrap().pixels(56, 70), 60);
        for invalid in [
            "-1",
            "NaN",
            "1.2345678",
            "17",
            "4097px",
            "999999999999999999%",
            "1rem",
        ] {
            assert_eq!(LineHeight::parse(invalid), None, "{invalid}");
        }
    }

    #[test]
    fn family_and_weight_metadata_does_not_alias_unavailable_faces() {
        assert!(valid_families(
            "\"SF Pro Display\", 'SF Pro Text', sans-serif"
        ));
        assert!(valid_families("'A,B', monospace"));
        for invalid in ["", "SF Pro,", "'missing", "a,,b", "a\\b", "inherit", "'a'b"] {
            assert!(!valid_families(invalid), "{invalid}");
        }
        assert_eq!(weight("600", 400), Some(600));
        assert_eq!(weight("bolder", 600), Some(900));
        assert_eq!(weight("1001", 400), None);
    }
}
