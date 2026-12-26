//! Bounded CSS typography metadata. This is not a web-font decoder or rasterizer.

#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub enum LineHeight {
    #[default]
    Normal,
    Pixels(u16),
    Ratio(u16),    // thousandths; inherited relative to the child's font size
    Relative(u16), // em/percentage; resolved before inheritance
}

fn decimal(value: &str) -> Option<u32> {
    let (whole, fraction) = value.split_once('.').unwrap_or((value, ""));
    if whole.is_empty() && fraction.is_empty()
        || !whole.bytes().all(|b| b.is_ascii_digit())
        || !fraction.bytes().all(|b| b.is_ascii_digit())
        || fraction.len() > 3
    {
        return None;
    }
    let whole = if whole.is_empty() {
        0
    } else {
        whole.parse::<u32>().ok()?
    };
    let mut fraction_value = if fraction.is_empty() {
        0
    } else {
        fraction.parse::<u32>().ok()?
    };
    for _ in fraction.len()..3 {
        fraction_value *= 10;
    }
    whole.checked_mul(1000)?.checked_add(fraction_value)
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
        match self {
            Self::Relative(ratio) => {
                Self::Pixels(((u32::from(size) * u32::from(ratio) + 500) / 1000) as u16)
            }
            other => other,
        }
    }

    pub fn pixels(self, size: u16, normal: i32) -> i32 {
        match self {
            Self::Normal => normal,
            Self::Pixels(px) => i32::from(px),
            Self::Ratio(ratio) | Self::Relative(ratio) => {
                (i32::from(size) * i32::from(ratio) + 500) / 1000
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
    fn line_height_distinguishes_inherited_numbers_and_lengths() {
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
            "1.2345",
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
